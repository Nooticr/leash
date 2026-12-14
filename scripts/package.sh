#!/bin/sh
# package.sh TARGET BINARY OUTDIR
#
# Packs a built leash binary the way a release ships it:
#   OUTDIR/leash-TARGET.tar.gz   (OUTDIR/leash-TARGET.zip for windows)
# holding leash-TARGET/ with the binary, LICENSE-APACHE, LICENSE-MIT, README.md.
# The release workflow and scripts/test-install.sh both use it.
set -eu

[ $# -eq 3 ] || { echo "usage: package.sh TARGET BINARY OUTDIR" >&2; exit 2; }
target="$1"
binary="$2"
out="$3"
root="$(cd "$(dirname "$0")/.." && pwd)"

name="leash-$target"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name" "$out"
case "$target" in
    *windows*) exe=leash.exe ;;
    *) exe=leash ;;
esac
cp "$binary" "$stage/$name/$exe"
chmod 755 "$stage/$name/$exe"
cp "$root/LICENSE-APACHE" "$root/LICENSE-MIT" "$root/README.md" "$stage/$name/"

out="$(cd "$out" && pwd)"
case "$target" in
    *windows*)
        if command -v zip >/dev/null 2>&1; then
            (cd "$stage" && zip -qr "$out/$name.zip" "$name")
        else
            (cd "$stage" && 7z a -tzip -bso0 "$out/$name.zip" "$name")
        fi
        echo "$out/$name.zip"
        ;;
    *)
        (cd "$stage" && tar -czf "$out/$name.tar.gz" "$name")
        echo "$out/$name.tar.gz"
        ;;
esac
