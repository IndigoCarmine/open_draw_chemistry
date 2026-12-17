#!/usr/bin/env bash
# Write THIRD-PARTY-LICENSES.txt: the licenses of the crates built into the app, with their
# copyright notices, from cargo-about (configured by about.toml) and laid out by
# scripts/third-party-licenses.py, which makes the file the same on every OS. The licenses of most of them (MIT, BSD, Apache-2.0...)
# require these notices to go with every binary; the installers ship the file and the About
# window shows it.
#
#   scripts/third-party-licenses.sh            # rewrite the file
#   scripts/third-party-licenses.sh --check    # fail if it lists other crates than are built in (CI)
#
# Run it after changing dependencies (Cargo.lock). Needs Python 3 and cargo-about 0.9.3 (`cargo
# install cargo-about --locked --features cli --version 0.9.3`); another version may find the
# license files differently.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$root/THIRD-PARTY-LICENSES.txt"
cd "$root"

# `python3` where there is one that runs (Windows may have only a Store stub by that name).
python=""
for candidate in python3 python; do
  if "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 9))' 2> /dev/null; then
    python="$candidate"
    break
  fi
done
[ -n "$python" ] || { echo "error: Python 3.9 or later is needed" >&2; exit 1; }

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cargo about generate --locked --format json -o "$tmp/about.json"

if [ "${1:-}" = "--check" ]; then
  # The crates and their licenses, not the bytes: see scripts/third-party-licenses.py.
  if ! "$python" scripts/third-party-licenses.py check "$tmp/about.json" "$out"; then
    echo "error: THIRD-PARTY-LICENSES.txt is out of date; run scripts/third-party-licenses.sh" >&2
    exit 1
  fi
  echo "THIRD-PARTY-LICENSES.txt is up to date"
else
  "$python" scripts/third-party-licenses.py render "$tmp/about.json" "$out"
  echo "Wrote $out"
fi
