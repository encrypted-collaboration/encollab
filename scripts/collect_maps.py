"""Validate Cargo's embedded JS outputs and collect one map per script."""
import json
from pathlib import Path
import sys

RELEASES = "https://github.com/encrypted-collaboration/encollab/releases/download"


def collect(target, tag, dest, binary=None):
    # Each invocation receives a clean target directory. Android builds one
    # copy per ABI. Require identical maps before sharing a release URL.
    directories = [p.parent for p in target.rglob("out/web/app.js.map")]
    if not directories:
        raise SystemExit(f"No release JavaScript found under {target}")
    dest.mkdir(parents=True, exist_ok=True)
    client = binary.read_bytes() if binary else None
    for name in ("app.js", "sheet.js", "csp.js", "onboarding.js"):
        original = (Path("web") / name).read_text(encoding="utf-8")
        url = f"//# sourceMappingURL={RELEASES}/{tag}/{name}.map\n".encode()
        for directory in directories:
            js = (directory / name).read_bytes()
            if not js.endswith(url) or len(js) >= len(original.encode()):
                raise SystemExit(f"Invalid minified script or release URL in {name}")
            if client is not None and js not in client:
                raise SystemExit(f"{name} missing from {binary}")
            raw = (directory / f"{name}.map").read_bytes()
            data = json.loads(raw)
            if (data["version"] != 3 or data["file"] != name or not data["mappings"]
                    or data["sources"] != [name] or data["sourcesContent"] != [original]):
                raise SystemExit(f"Invalid source map for {name}")
            path = dest / f"{name}.map"
            if path.exists() and path.read_bytes() != raw:
                raise SystemExit(f"Inconsistent source maps for {name}")
            path.write_bytes(raw)


if __name__ == "__main__":
    collect(Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]),
            Path(sys.argv[4]) if len(sys.argv) > 4 else None)
