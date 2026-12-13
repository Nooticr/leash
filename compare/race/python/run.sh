#!/bin/sh
# Plays the supplier-choice run, or goes on with the run already in this folder.
#   ./run.sh                                   start or resume
#   ./run.sh --answer '{"ok": true, "note": ""}'  give the manager's answer and go on
#   ./run.sh --show                            show what the run did, step by step
cd "$(dirname "$0")" || exit 1
PY=/tmp/claude-0/s/205669307589/scratchpad/lg/bin/python
[ -x "$PY" ] || PY=python3
exec "$PY" flow.py "$@"
