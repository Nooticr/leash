"""Plays again the runs of OUT the judge could not play (the relay was
down), at the same kill points, and keeps every other line.

    python3 rerun.py <side> <program folder> <relay port> <relay log> <out>
"""
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
side, folder, port, log, out = sys.argv[1:6]
lines = [json.loads(l) for l in open(out) if l.strip()]
keep = [r for r in lines if r.get("state") != "judge failed"]
again = [r.get("kill_at") for r in lines if r.get("state") == "judge failed"]
for kill in again:
    cmd = [sys.executable, os.path.join(HERE, "judge.py"), folder, port, "--log", log, "--side", side]
    if kill is not None:
        cmd += ["--kill-at", str(kill)]
    r = subprocess.run(cmd, capture_output=True, text=True)
    keep.append(json.loads(r.stdout) if r.stdout.strip() else
                {"side": side, "kill_at": kill, "ok": False, "state": "judge failed", "error": r.stderr[-500:]})
    with open(out, "w") as f:
        f.writelines(json.dumps(x, ensure_ascii=False) + "\n" for x in keep)
