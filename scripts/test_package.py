import os
from pathlib import Path
import tarfile
import tempfile
import unittest
import zipfile

from package import package


class PackagingTest(unittest.TestCase):
    def test_metadata_independent(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for platform in ("linux", "macos", "windows"):
                windows = platform == "windows"
                exe = ".exe" if windows else ""
                for run, timestamp in enumerate((1000000000, 1700000000)):
                    for product in ("client", "server"):
                        binary = root / f"encollab-{product}{exe}"
                        binary.write_bytes(product.encode())
                        binary.chmod(0o755 if run else 0o600)
                        os.utime(binary, (timestamp, timestamp))
                    package(root, platform, "v1", root / platform / str(run))
                first = root / platform / "0"
                archives = sorted(first.glob("dist-*/*"))
                self.assertEqual(len(archives), 2)
                for archive in archives:
                    other = root / platform / "1" / archive.relative_to(first)
                    self.assertEqual(archive.read_bytes(), other.read_bytes())
                    name = archive.parent.name.removeprefix("dist-")
                    member = f"encollab-{name}{exe}"
                    if windows:
                        with zipfile.ZipFile(archive) as z:
                            self.assertEqual(z.read(member), name.encode())
                    else:
                        with tarfile.open(archive) as tar:
                            self.assertEqual(tar.extractfile(member).read(), name.encode())
                            self.assertEqual(tar.getmember(member).mode, 0o755)
                            self.assertEqual("install-server.sh" in tar.getnames(),
                                             platform == "linux" and name == "server")


if __name__ == "__main__":
    unittest.main()
