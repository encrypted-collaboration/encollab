//! Best-effort, content-addressed cache of encrypted file chunks on local disk.
//! Only ciphertext is persisted; every cache read is checked against its hash.
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use encollab_crypto::{Hash32, TeamId, UserId};
use encollab_proto::SpaceId;

pub(crate) type ChunkKey = (SpaceId, Hash32);
pub(crate) const FILE_CHUNK_CACHE_DIR: &str = "file-chunk-cache";
const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 4096;

struct Entry {
    key: ChunkKey,
    len: u64,
}

/// The index is in memory; the front is the least recently used entry.
/// File modification times preserve approximate LRU order across restarts.
pub(crate) struct FileChunkCache {
    root: PathBuf,
    entries: VecDeque<Entry>,
    bytes: u64,
    max_bytes: u64,
    max_entries: usize,
    max_chunk_bytes: usize,
    generation: u64,
    invalidated: HashSet<SpaceId>,
}

impl FileChunkCache {
    pub(crate) fn open(data_dir: &Path, max_chunk_bytes: usize) -> Self {
        Self::new(
            data_dir.join(FILE_CHUNK_CACHE_DIR),
            MAX_CACHE_BYTES,
            MAX_CACHE_ENTRIES,
            max_chunk_bytes,
        )
    }

    fn new(root: PathBuf, max_bytes: u64, max_entries: usize, max_chunk_bytes: usize) -> Self {
        let mut cache = Self {
            root,
            entries: VecDeque::new(),
            bytes: 0,
            max_bytes,
            max_entries,
            max_chunk_bytes,
            generation: 0,
            invalidated: HashSet::new(),
        };
        // Rebuild the index rather than depending on a second persistent database.
        let mut found = Vec::new();
        if let Ok(spaces) = fs::read_dir(&cache.root) {
            for dir in spaces.flatten() {
                if !dir.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let name = dir.file_name();
                let Some(name) = name.to_str() else { continue };
                let space = if let Ok(team) = TeamId::decode(name) {
                    SpaceId::Team(team)
                } else if let Ok(user) = UserId::decode(name) {
                    SpaceId::Personal(user)
                } else {
                    continue;
                };
                if let Ok(files) = fs::read_dir(dir.path()) {
                    for file in files.flatten() {
                        if !file.file_type().map(|t| t.is_file()).unwrap_or(false) {
                            continue;
                        }
                        let name = file.file_name();
                        let Some(name) = name.to_str() else { continue };
                        let Ok(metadata) = file.metadata() else { continue };
                        let Ok(hash) = Hash32::from_hex(name) else {
                            // Ignore active writers in other processes; remove abandoned
                            // temporary files on a later startup.
                            if name.starts_with(".tmp-")
                                && metadata.modified().ok().and_then(|t| t.elapsed().ok())
                                    .map(|age| age.as_secs() > 3600).unwrap_or(false)
                            {
                                let _ = fs::remove_file(file.path());
                            }
                            continue;
                        };
                        if metadata.len() > max_chunk_bytes as u64 {
                            let _ = fs::remove_file(file.path());
                            continue;
                        }
                        found.push((
                            metadata.modified().unwrap_or(UNIX_EPOCH),
                            Entry { key: (space, hash), len: metadata.len() },
                        ));
                    }
                }
            }
        }
        found.sort_by_key(|(time, _)| *time);
        for (_, entry) in found {
            cache.bytes += entry.len;
            cache.entries.push_back(entry);
        }
        cache.trim();
        cache
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    fn path(&self, key: ChunkKey) -> PathBuf {
        self.root.join(key.0.as_str_id()).join(key.1.to_hex())
    }

    fn forget(&mut self, key: ChunkKey) {
        if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
            if let Some(entry) = self.entries.remove(index) {
                self.bytes -= entry.len;
            }
        }
    }

    fn touch(&mut self, key: ChunkKey, len: u64) {
        self.forget(key);
        self.entries.push_back(Entry { key, len });
        self.bytes += len;
        self.trim();
    }

    fn trim(&mut self) {
        while self.bytes > self.max_bytes || self.entries.len() > self.max_entries {
            let Some(entry) = self.entries.pop_front() else { break };
            self.bytes -= entry.len;
            if let Err(err) = fs::remove_file(self.path(entry.key)) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    tracing::debug!("could not evict cached chunk: {err}");
                }
            }
        }
    }

    /// A corrupted, missing or inaccessible cache file is a cache miss. Limit
    /// reads even if a stale or corrupt local file claims an enormous length.
    pub(crate) fn get(&mut self, key: ChunkKey) -> Option<Vec<u8>> {
        if self.invalidated.contains(&key.0) {
            return None;
        }
        let path = self.path(key);
        let mut data = Vec::new();
        let result = (|| -> std::io::Result<()> {
            fs::File::open(&path)?
                .take(self.max_chunk_bytes as u64 + 1)
                .read_to_end(&mut data)?;
            Ok(())
        })();
        if result.is_err()
            || data.len() > self.max_chunk_bytes
            || Hash32(*blake3::hash(&data).as_bytes()) != key.1
        {
            self.forget(key);
            if result.is_ok() {
                let _ = fs::remove_file(&path);
            }
            return None;
        }
        // Updating mtime is best effort; it does not change ciphertext.
        if let Ok(file) = fs::File::open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        self.touch(key, data.len() as u64);
        Some(data)
    }

    /// Cache writes never fail a successful upload/download. Use atomic rename
    /// to ensure other readers see a full immutable chunk or a cache miss.
    /// Ignore fills begun before a revocation invalidated the cache.
    pub(crate) fn insert(&mut self, generation: u64, key: ChunkKey, data: &[u8]) {
        if generation != self.generation
            || self.invalidated.contains(&key.0)
            || data.len() as u64 > self.max_bytes
            || data.len() > self.max_chunk_bytes
            || self.max_entries == 0
        {
            return;
        }
        let path = self.path(key);
        let Some(dir) = path.parent() else { return };
        let temp = dir.join(format!(".tmp-{}", uuid::Uuid::new_v4()));
        let result = (|| -> std::io::Result<()> {
            let mut dirs = fs::DirBuilder::new();
            dirs.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                dirs.mode(0o700);
            }
            dirs.create(dir)?;
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temp)?;
            file.write_all(data)?;
            drop(file);
            fs::rename(&temp, &path)?;
            Ok(())
        })();
        if let Err(err) = result {
            let _ = fs::remove_file(&temp);
            tracing::debug!("could not write encrypted chunk cache: {err}");
            return;
        }
        self.touch(key, data.len() as u64);
    }

    pub(crate) fn invalidate_space(&mut self, space: SpaceId) {
        self.generation = self.generation.wrapping_add(1);
        self.invalidated.insert(space);
        self.entries.retain(|entry| entry.key.0 != space);
        self.bytes = self.entries.iter().map(|entry| entry.len).sum();
        if let Err(err) = fs::remove_dir_all(self.root.join(space.as_str_id())) {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::debug!("could not evict cached space: {err}");
            }
        }
    }

    pub(crate) fn retain_teams(&mut self, active: &HashSet<TeamId>) {
        // A fresh membership response can re-enable caching after re-addition.
        self.invalidated.retain(|space| match space {
            SpaceId::Team(team) => !active.contains(team),
            SpaceId::Personal(_) => true,
        });
        let removed: HashSet<_> = self.entries.iter().filter_map(|entry| {
            match entry.key.0 {
                SpaceId::Team(team) if !active.contains(&team) => Some(team),
                _ => None,
            }
        }).collect();
        for team in removed {
            self.invalidate_space(SpaceId::Team(team));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("encollab-cache-test-{}", uuid::Uuid::new_v4())))
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn key(space: SpaceId, data: &[u8]) -> ChunkKey {
        (space, Hash32(*blake3::hash(data).as_bytes()))
    }

    #[test]
    fn cache_limits_bytes_and_entries_and_promotes_hits() {
        let dir = TempDir::new();
        let mut cache = FileChunkCache::new(dir.0.clone(), 5, 2, 10);
        let space = SpaceId::Personal(UserId::from_bytes([1; 32]));
        for data in [b"11", b"22"] {
            cache.insert(0, key(space, data), data);
        }
        assert_eq!(cache.get(key(space, b"11")).unwrap(), b"11");
        cache.insert(0, key(space, b"33"), b"33");
        assert!(cache.get(key(space, b"22")).is_none());
        assert_eq!(cache.bytes, 4);
        cache.insert(0, key(space, b"44444"), b"44444");
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.bytes, 5);
        cache.insert(0, key(space, b"555555"), b"555555");
        assert!(cache.get(key(space, b"555555")).is_none());
        assert!(cache.get(key(space, b"44444")).is_some());
        cache.insert(0, key(space, b""), b"");
        cache.insert(0, key(space, b"6"), b"6");
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.bytes, 1);
    }

    #[test]
    fn cache_persists_and_rejects_tampered_data() {
        let dir = TempDir::new();
        let space = SpaceId::Personal(UserId::from_bytes([1; 32]));
        let data = b"ciphertext";
        let key = key(space, data);
        {
            let mut cache = FileChunkCache::new(dir.0.clone(), 100, 10, 32);
            cache.insert(0, key, data);
        }
        let mut reopened = FileChunkCache::new(dir.0.clone(), 100, 10, 32);
        assert_eq!(reopened.get(key).unwrap(), data);
        fs::write(reopened.path(key), b"tampered").unwrap();
        assert!(reopened.get(key).is_none());
        assert!(!reopened.path(key).exists());
    }

    #[test]
    fn invalidation_is_space_scoped_and_rejects_late_fills() {
        let dir = TempDir::new();
        let mut cache = FileChunkCache::new(dir.0.clone(), 10, 10, 10);
        let a = SpaceId::Personal(UserId::from_bytes([1; 32]));
        let b = SpaceId::Personal(UserId::from_bytes([2; 32]));
        let generation = cache.generation();
        cache.insert(generation, key(a, b"1"), b"1");
        cache.insert(generation, key(b, b"1"), b"1");
        cache.invalidate_space(a);
        assert!(cache.get(key(a, b"1")).is_none());
        assert!(cache.get(key(b, b"1")).is_some());
        cache.insert(generation, key(a, b"1"), b"1");
        assert!(cache.get(key(a, b"1")).is_none());
        cache.insert(cache.generation(), key(a, b"1"), b"1");
        assert!(cache.get(key(a, b"1")).is_none());
    }
}
