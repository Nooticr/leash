#!/bin/sh
cd "$(dirname "$0")" || exit 1
PY="${LOANRUN_PYTHON:-/tmp/claude-0/s/205669307589/scratchpad/lg/bin/python}"
[ -x "$PY" ] || PY=python3
exec "$PY" loanrun.py "$@"
