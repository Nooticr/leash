#!/bin/sh
# release-linux.sh OUTDIR
#
# Builds the Linux archives of a release on this machine, without the release
# workflow: x86_64 with the musl target, aarch64 with cargo-zigbuild (Zig as
# the cross linker, from `pip install ziglang`, and `cargo install
# cargo-zigbuild`). Writes OUTDIR/leash-<target>.tar.gz for both and
# OUTDIR/SHA256SUMS, ready to attach to a GitHub release. When
# qemu-aarch64-static is installed, the aarch64 binary is run once to check it.
set -eu

[ $# -eq 1 ] || { echo "usage: release-linux.sh OUTDIR" >&2; exit 2; }
out="$1"
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"

need() { command -v "$1" >/dev/null 2>&1 || { echo "release-linux: needs $1 ($2)" >&2; exit 1; }; }
need cargo "https://rustup.rs"
need cargo-zigbuild "cargo install cargo-zigbuild"
need zig "pip install ziglang, then put its zig on the PATH"

LEASH_GIT_COMMIT="${LEASH_GIT_COMMIT:-$(git rev-parse --short=9 HEAD)}"
LEASH_BUILD_DATE="${LEASH_BUILD_DATE:-$(date -u +%Y-%m-%d)}"
export LEASH_GIT_COMMIT LEASH_BUILD_DATE

rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl >/dev/null
cargo build --release --locked --target x86_64-unknown-linux-musl
# ARM machines have memory pages of 4, 16 (a Raspberry Pi 5) or 64 KiB: the
# allocator is built for the largest, and does with those smaller.
JEMALLOC_SYS_WITH_LG_PAGE=16 cargo zigbuild --release --locked --target aarch64-unknown-linux-musl

mkdir -p "$out"
for t in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
    scripts/package.sh "$t" "target/$t/release/leash" "$out" >/dev/null
done
scripts/sums.sh "$out" >/dev/null

"target/x86_64-unknown-linux-musl/release/leash" --version
if command -v qemu-aarch64-static >/dev/null 2>&1; then
    for page in 4096 16384 65536; do
        qemu-aarch64-static -p "$page" "target/aarch64-unknown-linux-musl/release/leash" --version
    done
fi
cat "$out/SHA256SUMS"
