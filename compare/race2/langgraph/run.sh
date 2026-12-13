#!/bin/sh
# Plays the supplier payment run (or goes on with the one in this folder).
cd "$(dirname "$0")" || exit 1
PY="${PAYRUN_PYTHON:-/tmp/claude-0/s/205669307589/scratchpad/lg/bin/python}"
exec "$PY" app.py "$@"
