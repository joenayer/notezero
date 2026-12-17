#!/usr/bin/env bash
# Single source of truth version synchronizer for NoteZero.
# Usage:
#   bash scripts/bump_version.sh --check
#   bash scripts/bump_version.sh <X.Y.Z>
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

read_cargo_ver() {
  python3 -c '
import re, pathlib
text = pathlib.Path("Cargo.toml").read_text(encoding="utf-8")
m = re.search(r"^version\s*=\s*\"([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)\"", text, re.M)
if not m:
    raise SystemExit("ERROR: could not parse version from Cargo.toml")
print(m.group(1))
'
}

check_all() {
  local ver
  ver="$(read_cargo_ver)"
  python3 - "$ver" <<'PY'
import pathlib, re, sys

ver = sys.argv[1]
base_ver = ver.split("-", 1)[0]
parts = base_ver.split(".")
comma_ver = f"{parts[0]},{parts[1]},{parts[2]},0"
dot4_ver = f"{base_ver}.0"
errors = []

rc = pathlib.Path("assets/notezero.rc").read_text(encoding="utf-8")
for token in (f"FILEVERSION {comma_ver}", f"PRODUCTVERSION {comma_ver}", f'"FileVersion", "{dot4_ver}\\0"', f'"ProductVersion", "{dot4_ver}\\0"'):
    if token not in rc:
        errors.append(f"assets/notezero.rc missing {token!r}")

cff = pathlib.Path("CITATION.cff").read_text(encoding="utf-8")
if f'version: "{ver}"' not in cff:
    errors.append(f'CITATION.cff missing version: "{ver}"')

if errors:
    for e in errors:
        print(f"VERSION CHECK FAIL: {e}", file=sys.stderr)
    sys.exit(1)

print(f"VERSION CHECK PASS: Cargo.toml, assets/notezero.rc, and CITATION.cff all synced at {ver}")
PY
}

if [[ "${1:-}" == "--check" ]]; then
  check_all
  exit 0
fi

if [[ $# -ne 1 ]] || [[ ! "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "Usage: bash scripts/bump_version.sh [--check | X.Y.Z[-prerelease]]" >&2
  exit 2
fi

NEW_VER="$1"
python3 - "$NEW_VER" <<'PY'
import pathlib, re, sys

ver = sys.argv[1]
base_ver = ver.split("-", 1)[0]
parts = base_ver.split(".")
comma_ver = f"{parts[0]},{parts[1]},{parts[2]},0"
dot4_ver = f"{base_ver}.0"

cargo = pathlib.Path("Cargo.toml")
cargo.write_text(
    re.sub(r'^(version\s*=\s*")([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)(")', rf'\g<1>{ver}\g<3>', cargo.read_text(encoding="utf-8"), count=1, flags=re.M),
    encoding="utf-8",
)

rc_path = pathlib.Path("assets/notezero.rc")
rc = rc_path.read_text(encoding="utf-8")
rc = re.sub(r"FILEVERSION\s+[0-9]+,[0-9]+,[0-9]+,0", f"FILEVERSION {comma_ver}", rc)
rc = re.sub(r"PRODUCTVERSION\s+[0-9]+,[0-9]+,[0-9]+,0", f"PRODUCTVERSION {comma_ver}", rc)
rc = re.sub(r'"FileVersion",\s*"[0-9]+\.[0-9]+\.[0-9]+\.0\\0"', f'"FileVersion", "{dot4_ver}\\\\0"', rc)
rc = re.sub(r'"ProductVersion",\s*"[0-9]+\.[0-9]+\.[0-9]+\.0\\0"', f'"ProductVersion", "{dot4_ver}\\\\0"', rc)
rc_path.write_text(rc, encoding="utf-8")

cff_path = pathlib.Path("CITATION.cff")
cff = re.sub(r'^version:\s*"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?"', f'version: "{ver}"', cff_path.read_text(encoding="utf-8"), count=1, flags=re.M)
cff_path.write_text(cff, encoding="utf-8")
PY

check_all
