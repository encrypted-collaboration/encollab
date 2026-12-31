"""Package desktop binaries without inheriting filesystem metadata."""
import gzip
import io
from pathlib import Path
import re
import sys
import tarfile
import zipfile


def package(source, target, tag, destination):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._+-]*", tag):
        raise ValueError("invalid release label")
    windows = target == "windows"
    for product in ("client", "server"):
        binary = f"encollab-{product}" + (".exe" if windows else "")
        files = {binary: (source / binary, 0o755),
                 "LICENSE": (Path("LICENSE"), 0o644),
                 "README.md": (Path("README.md"), 0o644)}
        if target == "linux":
            for name, mode in [("install-server.sh", 0o755), ("encollab-server.service", 0o644)]:
                if product == "server":
                    files[name] = (Path("deploy") / name, mode)
        suffix = {"linux": "x86_64-linux-musl.tar.gz", "windows": "x86_64-windows.zip",
                  "macos": "aarch64-apple-darwin.tar.gz"}[target]
        folder = destination / f"dist-{product}"
        folder.mkdir(parents=True, exist_ok=True)
        output = folder / f"encollab-{product}-{tag}-{suffix}"
        if windows:
            with zipfile.ZipFile(output, "w") as archive:
                for name, (path, mode) in sorted(files.items()):
                    entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
                    entry.create_system = 3
                    entry.external_attr = (0o100000 | mode) << 16
                    archive.writestr(entry, path.read_bytes(), zipfile.ZIP_DEFLATED, 9)
        else:
            with output.open("wb") as raw, gzip.GzipFile(
                filename="", fileobj=raw, mode="wb", mtime=0, compresslevel=9
            ) as stream, tarfile.open(fileobj=stream, mode="w|", format=tarfile.USTAR_FORMAT) as archive:
                for name, (path, mode) in sorted(files.items()):
                    data = path.read_bytes()
                    entry = tarfile.TarInfo(name)
                    entry.size, entry.mode = len(data), mode
                    entry.mtime = entry.uid = entry.gid = 0
                    archive.addfile(entry, io.BytesIO(data))


if __name__ == "__main__":
    package(Path(sys.argv[1]), sys.argv[2], sys.argv[3], Path(sys.argv[4]))
