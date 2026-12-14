#!/bin/sh
# sums.sh DIR: writes DIR/SHA256SUMS for the leash-* archives in DIR.
set -eu
[ $# -eq 1 ] || { echo "usage: sums.sh DIR" >&2; exit 2; }
cd "$1"
rm -f SHA256SUMS
: >SHA256SUMS
for f in leash-*.tar.gz leash-*.zip; do
    [ -f "$f" ] || continue
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$f" >>SHA256SUMS
    else
        shasum -a 256 "$f" >>SHA256SUMS
    fi
done
[ -s SHA256SUMS ] || { echo "sums.sh: no archives in $1" >&2; exit 1; }
cat SHA256SUMS
