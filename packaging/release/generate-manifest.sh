#!/usr/bin/env bash
set -euo pipefail
if (( $# < 3 )); then
    echo "Usage: $0 VERSION HTTPS_BASE_URL INSTALLER..." >&2
    exit 2
fi
python3 -I - "$@" <<'PY'
import hashlib
import json
from pathlib import Path
import re
import sys
from urllib.parse import urlsplit

version, base, *paths = sys.argv[1:]
if not re.fullmatch(r'(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}', version):
    sys.exit("Expected major.minor.patch")
url = urlsplit(base)
if (url.scheme != "https" or not url.hostname or url.username is not None
        or '?' in base or '#' in base or any(c.isspace() for c in base)):
    sys.exit("Expected an HTTPS directory URL without credentials, query or fragment")

targets = {f"Popcorn-{version}-x64.msi": ("windows", "x86_64")}
for arch, deb, mac in [("x86_64", "amd64", "x86_64"), ("aarch64", "arm64", "arm64")]:
    targets[f"Popcorn-{version}-{mac}.dmg"] = ("macos", arch)
    targets[f"Popcorn-{version}-{arch}.AppImage"] = ("linux", arch)
    targets[f"popcorn_{version}_{deb}.deb"] = ("linux", arch)
targets[f"Popcorn-{version}-universal.dmg"] = ("macos", "universal")

# popcorn-pqc's record! macro serializes ordered tuples, including in JSON.
artifacts = {}
for path in map(Path, paths):
    if path.name not in targets or not path.is_file():
        sys.exit(f"Missing, unsupported or wrong-version installer: {path}")
    os, arch = targets[path.name]
    # Universal Mach-O files serve both Rust CPU targets.
    arches = ("aarch64", "x86_64") if arch == "universal" else (arch,)
    size = 0
    digest = hashlib.sha256()
    with path.open("rb") as src:
        for block in iter(lambda: src.read(1024 * 1024), b""):
            digest.update(block)
            size += len(block)
    if not size:
        sys.exit(f"Empty installer: {path}")
    for cpu in arches:
        target = (os, cpu)
        if target in artifacts:
            sys.exit(f"Duplicate {target} installer. Use separate feeds for deb and AppImage.")
        artifacts[target] = [*target, base.rstrip('/') + '/' + path.name, digest.hexdigest(), size]

print(json.dumps([version, sorted(artifacts.values())], separators=(',', ':')))
PY
