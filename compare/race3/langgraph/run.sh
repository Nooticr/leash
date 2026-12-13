#!/usr/bin/env bash
# Plays the support run, or goes on with the run already in this folder.
cd "$(dirname "$0")"
exec /tmp/claude-0/s/205669307589/scratchpad/lg/bin/python app.py "$@"
