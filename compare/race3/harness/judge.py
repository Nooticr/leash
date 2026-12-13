"""Plays one agent's program through the contract of TASK.md, to its end,
answering as the supervisor, and prints one JSON line.

    python3 judge.py <program folder> <relay port> [--kill-at N] [--log LOGFILE]

The folder is copied, with the data, into a fresh one first. `--kill-at N`
kills `./run.sh` and every process it started (`kill -9`) once N calls have been answered
on the relay since the run began, and starts `./run.sh` again. The relay's
log (with a hash of each request) says how many calls the run made, what
they cost, and how many were a request already answered.
"""
import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DATA = os.path.join(ROOT, "data")
TRUTH = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "truth.json")))


def answer(status):
    """The supervisor: denies the refunds of truth.json's `deny`, approves
    the rest of what is put to them."""
    files = [os.path.basename(str(a.get("file") or "")) for a in status.get("approvals") or []]
    deny = [f for f in files if f in TRUTH["deny"]]
    return {"approve": [f for f in files if f not in deny], "deny": deny,
            "note": "The Whitfield mixer refund is denied: offer store credit instead." if deny else ""}


def tree(pid):
    """The process and every process it started, detached ones included
    (`setsid` leaves the group, not the parent): what a crash takes down."""
    kids = {}
    for d in os.listdir("/proc"):
        if d.isdigit():
            try:
                ppid = int(open(f"/proc/{d}/stat").read().rsplit(")", 1)[1].split()[1])
            except (OSError, IndexError, ValueError):
                continue
            kids.setdefault(ppid, []).append(int(d))
    out, todo = [], [pid]
    while todo:
        x = todo.pop()
        out.append(x)
        todo += kids.get(x, [])
    return out


def crash(p):
    for x in tree(p.pid):
        try:
            os.kill(x, signal.SIGKILL)
        except ProcessLookupError:
            pass
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    p.wait()


def count(port):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/count") as r:
        return json.load(r)["ok"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folder")
    ap.add_argument("port", type=int)
    ap.add_argument("--kill-at", type=int)
    ap.add_argument("--log", required=True)
    ap.add_argument("--side", default="")
    ap.add_argument("--keep", help="copy the run folder here before removing it")
    a = ap.parse_args()
    work = tempfile.mkdtemp(prefix="race3-")
    shutil.copytree(a.folder, work, dirs_exist_ok=True)
    d = os.path.join(work, "data")
    if os.path.islink(d):
        os.unlink(d)
    shutil.rmtree(d, ignore_errors=True)
    shutil.copytree(DATA, os.path.join(work, "data"))
    env = {**os.environ, "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{a.port}", "ANTHROPIC_API_KEY": "dummy"}
    began, base = time.time(), count(a.port)
    kills = answered = starts = 0
    killed_at = None
    pending = None
    out = {"side": a.side, "kill_at": a.kill_at}
    while starts < 25:
        starts += 1
        cmd = ["./run.sh"] + (["--answer", json.dumps(pending)] if pending else [])
        pending = None
        p = subprocess.Popen(cmd, cwd=work, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                             text=True, start_new_session=True)
        killed = False
        while p.poll() is None:
            if a.kill_at is not None and kills == 0 and count(a.port) - base >= a.kill_at:
                time.sleep(1.0)  # an answer just received has had a moment to be kept
                killed_at = time.time()
                crash(p)
                kills, killed = 1, True
                break
            if time.time() - began > 1500:
                crash(p)
                out["error"] = "no end after 25 minutes"
                break
            time.sleep(0.2)
        err = p.stderr.read() if p.stderr else ""
        if killed:
            continue
        if "error" in out:
            break
        try:
            st = json.load(open(os.path.join(work, "status.json")))
        except (OSError, json.JSONDecodeError) as e:
            out.update(state="no status", error=f"{e}; {err[-800:]}")
            break
        if st.get("state") == "waiting":
            if answered >= 3:
                out.update(state="still waiting", error="waiting after three answers")
                break
            out.setdefault("asked", []).append(st.get("approvals"))
            pending = answer(st)
            answered += 1
            continue
        out.update(st)
        break
    ended = time.time()
    calls = []
    for line in open(a.log):
        x = json.loads(line)
        if began - 1 <= x["at"] <= ended and x.get("status") == 200 and "input_tokens" in x:
            calls.append(x)
    # A request answered more than two seconds before the kill and sent again
    # is a finished call paid twice; one answered as the process died was in
    # flight, and any program may ask it again.
    seen, again, in_flight = {}, 0, 0
    for c in calls:
        if c["hash"] in seen:
            if killed_at and seen[c["hash"]] < killed_at - 2:
                again += 1
            else:
                in_flight += 1
        seen.setdefault(c["hash"], c["at"] + c["seconds"])
    out.update(ok=out.get("state") == "done", seconds=round(ended - began, 1), kills=kills, answered=answered,
               starts=starts, calls=len(calls), redone=again, asked_again_in_flight=in_flight,
               tokens_in=sum(c["input_tokens"] for c in calls), tokens_out=sum(c["output_tokens"] for c in calls),
               usd=round(sum(c["usd"] for c in calls), 5))
    print(json.dumps(out, ensure_ascii=False))
    if a.keep:
        shutil.copytree(work, a.keep, symlinks=True)
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
