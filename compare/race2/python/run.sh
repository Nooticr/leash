#!/bin/sh
# Plays the supplier payment run, or goes on with the run already in this folder.
cd "$(dirname "$0")" || exit 1
PY="${PAYRUN_PYTHON:-/tmp/claude-0/s/205669307589/scratchpad/lg/bin/python}"
[ -x "$PY" ] || PY=python3
exec "$PY" payrun.py "$@"
