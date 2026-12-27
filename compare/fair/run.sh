#!/usr/bin/env bash
# Builds this checkout's leash and the published 2.8.0, sets up a Python with
# LangGraph, and plays the support and loan days again under the same
# settings (see rerun.py). Asks for an Anthropic API key, or reads it from
# LEASH_RACE_KEY or ANT_KEY; stops at $2.
#
#   compare/fair/run.sh [--rounds 5] [--budget 2] [--thinking off|default]
set -euo pipefail
cd "$(dirname "$0")/../.."
for tool in cargo git python3 jq pgrep; do
  command -v "$tool" >/dev/null || { echo "this needs $tool" >&2; exit 1; }
done
W="$PWD/target/fair"
mkdir -p "$W"
if [ ! -x "$W/lg/bin/python" ]; then
  python3 -m venv "$W/lg"
  "$W/lg/bin/pip" -q install --disable-pip-version-check anthropic langgraph langgraph-checkpoint-sqlite httpx requests
fi
# The key is not in the environment of anything that is built.
key="${LEASH_RACE_KEY:-${ANT_KEY:-}}"
unset LEASH_RACE_KEY ANT_KEY
cargo build --release
cp target/release/leash "$W/leash"
if [ ! -x "$W/leash-2.8.0" ]; then
  # A shallow clone has no tags.
  git rev-parse -q --verify v2.8.0^{commit} >/dev/null || git fetch --depth 1 origin tag v2.8.0
  [ -d "$W/src-2.8.0" ] || git worktree add --detach "$W/src-2.8.0" v2.8.0
  CARGO_TARGET_DIR="$W/build-2.8.0" cargo build --release --manifest-path "$W/src-2.8.0/Cargo.toml"
  cp "$W/build-2.8.0/release/leash" "$W/leash-2.8.0"
  git worktree remove --force "$W/src-2.8.0"
fi
if [ -n "$key" ]; then export LEASH_RACE_KEY="$key"; fi
exec "$W/lg/bin/python" compare/fair/rerun.py --leash "$W/leash" --before "$W/leash-2.8.0" "$@"
