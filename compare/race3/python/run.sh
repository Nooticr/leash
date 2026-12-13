#!/bin/sh
cd "$(dirname "$0")" || exit 1
PY=/tmp/claude-0/s/205669307589/scratchpad/lg/bin/python
[ -x "$PY" ] || PY=python3
exec "$PY" app.py "$@"
