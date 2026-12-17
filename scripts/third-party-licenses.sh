#!/usr/bin/env bash
# Write THIRD-PARTY-LICENSES.txt: the licenses of the crates built into the app, with their
# copyright notices, from cargo-about (configured by about.toml, laid out by
# scripts/third-party-licenses.hbs). The licenses of most of them (MIT, BSD, Apache-2.0...)
# require these notices to go with every binary; the installers ship the file and the About
# window shows it.
#
#   scripts/third-party-licenses.sh            # rewrite the file
#   scripts/third-party-licenses.sh --check    # fail if it is out of date (CI)
#
# Run it after changing dependencies (Cargo.lock). Needs cargo-about 0.9.3 (`cargo install
# cargo-about --locked --features cli --version 0.9.3`); another version may lay the file out
# differently.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$root/THIRD-PARTY-LICENSES.txt"
cd "$root"

tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
cargo about generate --locked scripts/third-party-licenses.hbs -o "$tmp"
# LF only, whatever the license files in the crates use, so the file is the same on every OS.
tr -d '\r' < "$tmp" > "$tmp.lf"
mv "$tmp.lf" "$tmp"

if [ "${1:-}" = "--check" ]; then
  if ! diff -q "$out" "$tmp" > /dev/null; then
    diff -u "$out" "$tmp" | head -n 40 >&2 || true
    echo "error: THIRD-PARTY-LICENSES.txt is out of date; run scripts/third-party-licenses.sh" >&2
    exit 1
  fi
  echo "THIRD-PARTY-LICENSES.txt is up to date"
else
  cp "$tmp" "$out"
  echo "Wrote $out"
fi
