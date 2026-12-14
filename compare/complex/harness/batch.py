"""Plays one version N times to the end and N times killed, two at a time,
and appends each run's JSON line to a file.

    python3 compare/complex/harness/batch.py leash runs/leash.jsonl [--n 10] [--python PATH]
"""
import argparse
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
# Where each killed run is killed: during the reads, at the questions and
# risks, in the review loop, after the manager's first answer.
KILLS = [2, 4, 6, 8, 10, 12, 13, 14, 15, 16]


def one(side, kill, python):
    cmd = [sys.executable, os.path.join(HERE, "play.py"), side, "--python", python]
    if kill is not None:
        cmd += ["--kill-at", str(kill)]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=1800)
    return r.stdout.strip() or '{"side": "%s", "kill_at": %s, "ok": false, "error": %r}' % (side, kill, r.stderr[-500:])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("side")
    ap.add_argument("out")
    ap.add_argument("--n", type=int, default=10)
    ap.add_argument("--python", default=sys.executable)
    a = ap.parse_args()
    jobs = [None] * a.n + KILLS[: a.n]
    with ThreadPoolExecutor(2) as ex, open(a.out, "a") as f:
        for line in ex.map(lambda k: one(a.side, k, a.python), jobs):
            f.write(line + "\n")
            f.flush()


if __name__ == "__main__":
    main()
