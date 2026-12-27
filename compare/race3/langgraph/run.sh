#!/usr/bin/env bash
# Plays the support run, or goes on with the run already in this folder.
cd "$(dirname "$0")"
PY=/tmp/claude-0/s/205669307589/scratchpad/lg/bin/python
[ -x "$PY" ] || PY=python3
exec "$PY" app.py "$@"
