"""Judges one agent's program: ten runs to the end and ten killed, one at
a time (the kill counts calls on the relay port), each line appended to OUT.

    python3 batch.py <side> <program folder> <relay port> <relay log> <out> [--n 10]
"""
import argparse
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
KILLS = [3, 7, 11, 15, 19, 23, 27, 31, 35, 40]

ap = argparse.ArgumentParser()
for a in ["side", "folder", "port", "log", "out"]:
    ap.add_argument(a)
ap.add_argument("--n", type=int, default=10)
a = ap.parse_args()
with open(a.out, "a") as f:
    for kill in [None] * a.n + KILLS[: a.n]:
        cmd = [sys.executable, os.path.join(HERE, "judge.py"), a.folder, a.port, "--log", a.log, "--side", a.side]
        if kill is not None:
            cmd += ["--kill-at", str(kill)]
        r = subprocess.run(cmd, capture_output=True, text=True)
        line = r.stdout.strip() or json.dumps(
            {"side": a.side, "kill_at": kill, "ok": False, "state": "judge failed", "error": r.stderr[-500:]})
        f.write(line + "\n")
        f.flush()
