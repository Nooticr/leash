"""Judges one agent's program: ten runs to the end and ten killed, one at
a time (the kill counts calls on the relay port), each line appended to OUT.

    python3 batch.py <side> <program folder> <relay port> <relay log> <out> [--n 10] [--key-file PATH]

With `--key-file`, the batch keeps the relay up itself: before each run it
asks the relay on the port, and starts one (`relay.py`, named and logged as
the relay log says, the key read from the file by the relay alone) when none
answers; it stops the relay it started at the end. However it is kept, a run
the relay was not there for (`"state": "relay down"`) is the harness's
failure, not the program's: it is played again, three times at most.
"""
import argparse
import json
import os
import subprocess
import sys
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
KILLS = [3, 7, 11, 15, 19, 23, 27, 31, 35, 40]


def answering(port):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/count", timeout=5):
            return True
    except OSError:
        return False


def keep_up(a, mine):
    """The relay on the port, started if none answers. Gives the process
    this batch started, if it started one."""
    if answering(a.port):
        return mine
    if not a.key_file:
        return mine
    if mine is not None:
        mine.kill()
        mine.wait()
    name = os.path.basename(a.log).removesuffix(".jsonl")
    env = {k: v for k, v in os.environ.items() if k != "ANTHROPIC_API_KEY"}
    env["RELAY_KEY_FILE"] = a.key_file
    mine = subprocess.Popen(
        [sys.executable, os.path.join(HERE, "relay.py"), os.path.dirname(os.path.abspath(a.log)),
         f"{name}:{a.port}:{a.budget}"],
        env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(50):
        if answering(a.port):
            return mine
        time.sleep(0.2)
    sys.exit(f"the relay on port {a.port} would not start")


ap = argparse.ArgumentParser()
for x in ["side", "folder", "port", "log", "out"]:
    ap.add_argument(x)
ap.add_argument("--n", type=int, default=10)
ap.add_argument("--key-file", help="start the relay when none answers, with the key in this file")
ap.add_argument("--budget", type=float, default=4.0)
ap.add_argument("--kills", help="only these kill points, comma between (none: a run to the end)")
a = ap.parse_args()
plan = [None] * a.n + KILLS[: a.n]
if a.kills is not None:
    plan = [None if k == "none" else int(k) for k in a.kills.split(",")]
mine = None
try:
    with open(a.out, "a") as f:
        for kill in plan:
            for _ in range(4):
                mine = keep_up(a, mine)
                cmd = [sys.executable, os.path.join(HERE, "judge.py"), a.folder, a.port, "--log", a.log,
                       "--side", a.side]
                if kill is not None:
                    cmd += ["--kill-at", str(kill)]
                r = subprocess.run(cmd, capture_output=True, text=True)
                line = r.stdout.strip() or json.dumps(
                    {"side": a.side, "kill_at": kill, "ok": False, "state": "judge failed", "error": r.stderr[-500:]})
                if json.loads(line).get("state") != "relay down":
                    break
                print(f"kill_at={kill}: the relay was down, played again", file=sys.stderr, flush=True)
            f.write(line + "\n")
            f.flush()
finally:
    if mine is not None:
        mine.kill()
        mine.wait()
