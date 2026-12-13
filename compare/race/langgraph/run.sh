#!/bin/sh
cd "$(dirname "$0")" || exit 1
exec /tmp/claude-0/s/205669307589/scratchpad/lg/bin/python supplier.py "$@"
