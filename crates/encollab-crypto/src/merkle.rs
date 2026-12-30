use serde::{Deserialize, Serialize};

use crate::error::{CryptoError, Result};
use crate::ids::Hash32;

/// RFC 6962-style append-only Merkle transparency log using domain-separated BLAKE3 hashing.
/// Allows clients to cryptographically verify that the server never modified or rolled back
/// previously observed SigChain links.
#[derive(Clone, Debug, Default)]
pub struct MerkleLog {
    leaves: Vec<Hash32>,
    // Complete aligned subtrees are immutable in an append-only log.
    // Level zero stores hashes of pairs, level one groups of four, etc.
    levels: Vec<Vec<Hash32>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerkleRoot {
    pub tree_size: u64,
    pub root_hash: Hash32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InclusionProof {
    pub leaf_index: u64,
    pub tree_size: u64,
    pub audit_path: Vec<Hash32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsistencyProof {
    pub first_size: u64,
    pub second_size: u64,
    pub proof_hashes: Vec<Hash32>,
}

pub fn hash_leaf(data: &[u8]) -> Hash32 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[0x00]);
    hasher.update(data);
    Hash32(*hasher.finalize().as_bytes())
}

pub fn hash_children(left: &Hash32, right: &Hash32) -> Hash32 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[0x01]);
    hasher.update(left.as_bytes());
    hasher.update(right.as_bytes());
    Hash32(*hasher.finalize().as_bytes())
}

fn empty_hash() -> Hash32 {
    Hash32(*blake3::hash(b"encollab-v1-merkle-empty").as_bytes())
}

/// Largest power of 2 strictly less than `n` (for n >= 2).
fn largest_power_of_two_less_than(n: usize) -> usize {
    debug_assert!(n >= 2);
    1usize << (usize::BITS - 1 - (n - 1).leading_zeros())
}

impl MerkleLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_leaf_hashes(leaves: Vec<Hash32>) -> Self {
        let mut log = Self::default();
        for leaf in leaves { log.push_leaf(leaf); }
        log
    }

    fn push_leaf(&mut self, leaf: Hash32) {
        self.leaves.push(leaf);
        let mut level = 0;
        loop {
            let nodes = if level == 0 { &self.leaves } else { &self.levels[level-1] };
            let n = nodes.len();
            if n % 2 != 0 { break; }
            let parent = hash_children(&nodes[n-2], &nodes[n-1]);
            if level == self.levels.len() { self.levels.push(Vec::new()); }
            self.levels[level].push(parent);
            level += 1;
        }
    }

    pub fn len(&self) -> u64 {
        self.leaves.len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    /// Append a raw leaf entry (e.g. a SigChain link hash) and return its 0-based leaf index.
    pub fn append(&mut self, entry_bytes: &[u8]) -> u64 {
        let idx = self.leaves.len() as u64;
        self.push_leaf(hash_leaf(entry_bytes));
        idx
    }

    pub fn root(&self) -> MerkleRoot {
        MerkleRoot {
            tree_size: self.leaves.len() as u64,
            root_hash: self.subtree_hash(0, self.leaves.len()),
        }
    }

    pub fn root_at(&self, tree_size: u64) -> Result<MerkleRoot> {
        let n = tree_size as usize;
        if n > self.leaves.len() {
            return Err(CryptoError::Merkle(
                "requested tree_size exceeds log".into(),
            ));
        }
        Ok(MerkleRoot {
            tree_size,
            root_hash: self.subtree_hash(0, n),
        })
    }

    fn subtree_hash(&self, start: usize, end: usize) -> Hash32 {
        let len = end - start;
        if len > 1 && len.is_power_of_two() && start % len == 0 {
            return self.levels[len.trailing_zeros() as usize - 1][start / len];
        }
        match len {
            0 => empty_hash(),
            1 => self.leaves[start],
            _ => {
                let k = largest_power_of_two_less_than(len);
                let left = self.subtree_hash(start, start + k);
                let right = self.subtree_hash(start + k, end);
                hash_children(&left, &right)
            }
        }
    }

    pub fn inclusion_proof(&self, leaf_index: u64, tree_size: u64) -> Result<InclusionProof> {
        let m = leaf_index as usize;
        let n = tree_size as usize;
        if n == 0 || n > self.leaves.len() || m >= n {
            return Err(CryptoError::Merkle("invalid inclusion proof range".into()));
        }
        let mut path = Vec::new();
        self.build_inclusion_path(m, 0, n, &mut path);
        Ok(InclusionProof {
            leaf_index,
            tree_size,
            audit_path: path,
        })
    }

    fn build_inclusion_path(&self, index: usize, start: usize, end: usize, path: &mut Vec<Hash32>) {
        let len = end - start;
        if len <= 1 {
            return;
        }
        let k = largest_power_of_two_less_than(len);
        if index < start + k {
            self.build_inclusion_path(index, start, start + k, path);
            path.push(self.subtree_hash(start + k, end));
        } else {
            self.build_inclusion_path(index, start + k, end, path);
            path.push(self.subtree_hash(start, start + k));
        }
    }

    pub fn consistency_proof(&self, first_size: u64, second_size: u64) -> Result<ConsistencyProof> {
        let m = first_size as usize;
        let n = second_size as usize;
        if m == 0 || m > n || n > self.leaves.len() {
            return Err(CryptoError::Merkle(
                "invalid consistency proof range".into(),
            ));
        }
        let mut hashes = Vec::new();
        if m < n {
            self.build_consistency(m, 0, n, true, &mut hashes);
        }
        Ok(ConsistencyProof {
            first_size,
            second_size,
            proof_hashes: hashes,
        })
    }

    fn build_consistency(
        &self,
        m: usize,
        start: usize,
        end: usize,
        is_complete_first: bool,
        out: &mut Vec<Hash32>,
    ) {
        let n = end - start;
        if m == n {
            if !is_complete_first {
                out.push(self.subtree_hash(start, end));
            }
            return;
        }
        let k = largest_power_of_two_less_than(n);
        if m <= k {
            self.build_consistency(m, start, start + k, is_complete_first, out);
            out.push(self.subtree_hash(start + k, end));
        } else {
            self.build_consistency(m - k, start + k, end, false, out);
            out.push(self.subtree_hash(start, start + k));
        }
    }
}

/// Verify an RFC 6962 inclusion proof against an expected root hash.
pub fn verify_inclusion(
    entry_bytes: &[u8],
    proof: &InclusionProof,
    expected_root: &Hash32,
) -> Result<()> {
    if proof.tree_size == 0 || proof.leaf_index >= proof.tree_size {
        return Err(CryptoError::Merkle("invalid leaf_index/tree_size".into()));
    }
    let mut fn_idx = proof.leaf_index;
    let mut sn_idx = proof.tree_size - 1;
    let mut r = hash_leaf(entry_bytes);

    for p in &proof.audit_path {
        if sn_idx == 0 {
            return Err(CryptoError::Merkle("audit path too long".into()));
        }
        if (fn_idx & 1) == 1 || fn_idx == sn_idx {
            r = hash_children(p, &r);
            while (fn_idx & 1) == 0 && fn_idx != 0 {
                fn_idx >>= 1;
                sn_idx >>= 1;
            }
        } else {
            r = hash_children(&r, p);
        }
        fn_idx >>= 1;
        sn_idx >>= 1;
    }

    if sn_idx != 0 || &r != expected_root {
        return Err(CryptoError::Merkle("inclusion proof root mismatch".into()));
    }
    Ok(())
}

/// Verify an RFC 6962 consistency proof proving `first_root` is an append-only prefix of `second_root`.
pub fn verify_consistency(
    first_root: &MerkleRoot,
    second_root: &MerkleRoot,
    proof: &ConsistencyProof,
) -> Result<()> {
    if first_root.tree_size != proof.first_size || second_root.tree_size != proof.second_size {
        return Err(CryptoError::Merkle("tree size mismatch".into()));
    }
    if first_root.tree_size == 0 || first_root.tree_size > second_root.tree_size {
        return Err(CryptoError::Merkle("invalid tree sizes".into()));
    }
    if first_root.tree_size == second_root.tree_size {
        if proof.proof_hashes.is_empty() && first_root.root_hash == second_root.root_hash {
            return Ok(());
        }
        return Err(CryptoError::Merkle("same-size root mismatch".into()));
    }
    if proof.proof_hashes.is_empty() {
        return Err(CryptoError::Merkle("empty consistency proof".into()));
    }

    let mut fn_idx = first_root.tree_size - 1;
    let mut sn_idx = second_root.tree_size - 1;

    let mut hashes = proof.proof_hashes.iter();
    let (mut fr, mut sr) = if first_root.tree_size.is_power_of_two() {
        (first_root.root_hash, first_root.root_hash)
    } else {
        let first_h = *hashes
            .next()
            .ok_or_else(|| CryptoError::Merkle("missing starting hash".into()))?;
        (first_h, first_h)
    };

    while (fn_idx & 1) == 1 {
        fn_idx >>= 1;
        sn_idx >>= 1;
    }

    for c in hashes {
        if sn_idx == 0 {
            return Err(CryptoError::Merkle("consistency proof too long".into()));
        }
        if (fn_idx & 1) == 1 || fn_idx == sn_idx {
            fr = hash_children(c, &fr);
            sr = hash_children(c, &sr);
            while (fn_idx & 1) == 0 && fn_idx != 0 {
                fn_idx >>= 1;
                sn_idx >>= 1;
            }
        } else {
            sr = hash_children(&sr, c);
        }
        fn_idx >>= 1;
        sn_idx >>= 1;
    }

    if sn_idx != 0 || fr != first_root.root_hash || sr != second_root.root_hash {
        return Err(CryptoError::Merkle(
            "consistency proof failed (possible server rollback/equivocation)".into(),
        ));
    }
    Ok(())
}

#[test]
fn cached_roots_match_recursive_tree_at_every_prefix() {
    fn reference(leaves: &[Hash32]) -> Hash32 {
        match leaves {
            [] => empty_hash(),
            [only] => *only,
            _ => {
                let (a,b) = leaves.split_at(largest_power_of_two_less_than(leaves.len()));
                hash_children(&reference(a), &reference(b))
            }
        }
    }
    let mut log = MerkleLog::new();
    let mut leaves = Vec::new();
    for i in 0..65u8 {
        log.append(&[i]);
        leaves.push(hash_leaf(&[i]));
        assert_eq!(log.root().root_hash, reference(&leaves));
    }
    let rebuilt = MerkleLog::from_leaf_hashes(leaves.clone());
    for n in 0..=leaves.len() {
        assert_eq!(rebuilt.root_at(n as u64).unwrap().root_hash, reference(&leaves[..n]));
    }
}
