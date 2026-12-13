"""Plays one agent's program through the contract of TASK.md, to its end,
answering as the applicants and the underwriter, with a fresh credit bureau
of its own, and prints one JSON line.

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


LATE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "late")


def answer(status, work):
    """The applicants reply as truth.json says (a late file is put in their
    folder first); one asked for nothing they lack says so. The underwriter
    declines the cases of truth.json's `underwriter_declines`."""
    if status.get("for") == "applicants":
        replies = []
        for r in status.get("requests") or []:
            app = str(r.get("application") or "")
            given = TRUTH["replies"].get(app)
            if given is None:
                replies.append({"application": app, "files": [],
                                "text": "We sent everything with our application; please look again."})
                continue
            for f in given["files"]:
                shutil.copy(os.path.join(LATE, app, f), os.path.join(work, "data", "applications", app, f))
            replies.append({"application": app, **given})
        return replies and {"replies": replies}
    cases = [str(c.get("application") or "") for c in status.get("cases") or []]
    no = [c for c in cases if c in TRUTH["underwriter_declines"]]
    return {"approve": [c for c in cases if c not in no], "decline": no,
            "note": " ".join(f"{c}: {TRUTH['underwriter_declines'][c]}" for c in no)}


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


def free_port():
    import socket
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def relay(port):
    """What the relay says of itself, or None when it does not answer."""
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/count", timeout=5) as r:
            return json.load(r)
    except (OSError, ValueError):
        return None


class RelayDown(Exception):
    pass


def count(port):
    r = relay(port)
    if r is None:
        raise RelayDown()
    return r["ok"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folder")
    ap.add_argument("port", type=int)
    ap.add_argument("--kill-at", type=int)
    ap.add_argument("--log", required=True)
    ap.add_argument("--side", default="")
    ap.add_argument("--keep", help="copy the run folder here before removing it")
    a = ap.parse_args()
    work = tempfile.mkdtemp(prefix="race4-")
    shutil.copytree(a.folder, work, dirs_exist_ok=True)
    d = os.path.join(work, "data")
    if os.path.islink(d):
        os.unlink(d)
    shutil.rmtree(d, ignore_errors=True)
    shutil.copytree(DATA, os.path.join(work, "data"))
    bport = free_port()
    blog = os.path.join(tempfile.mkdtemp(prefix="race4-bureau-"), "bureau.jsonl")
    open(blog, "w").close()
    bureau = subprocess.Popen([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), "bureau.py"),
                               str(bport), blog], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)
    env = {**os.environ, "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{a.port}", "ANTHROPIC_API_KEY": "dummy",
           "BUREAU_URL": f"http://127.0.0.1:{bport}"}
    first = relay(a.port)
    if first is None:
        print(json.dumps({"side": a.side, "kill_at": a.kill_at, "ok": False, "state": "relay down",
                          "error": "the relay did not answer before the run"}))
        bureau.kill()
        shutil.rmtree(work, ignore_errors=True)
        return
    began, base = time.time(), first["ok"]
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
        lost = False
        while p.poll() is None:
            try:
                answered_now = count(a.port) if a.kill_at is not None and kills == 0 else None
            except RelayDown:
                crash(p)
                lost = True
                break
            if answered_now is not None and answered_now - base >= a.kill_at:
                time.sleep(1.0)  # an answer just received has had a moment to be kept
                killed_at = time.time()
                crash(p)
                kills, killed = 1, True
                break
            if time.time() - began > 1800:
                crash(p)
                out["error"] = "no end after 30 minutes"
                break
            time.sleep(0.2)
        err = p.stderr.read() if p.stderr else ""
        if lost:
            out["error"] = "the relay stopped answering during the run"
            break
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
            if answered >= 4:
                out.update(state="still waiting", error="waiting after four answers")
                break
            out.setdefault("asked", []).append({k: v for k, v in st.items() if k != "state"})
            pending = answer(st, work)
            answered += 1
            if not pending:
                out.update(state="waiting on nothing", error="a wait with nothing to answer")
                break
            continue
        out.update(st)
        break
    ended = time.time()
    # A relay that died, or was started again, during the run: the run is
    # the harness's failure, not the program's, and is played again.
    last = relay(a.port)
    if last is None or last.get("since") != first.get("since") or "relay stopped" in str(out.get("error")):
        out.update(state="relay down", error=out.get("error") or "the relay was started again during the run")
    bureau.kill()
    bureau.wait()
    blines = [json.loads(l) for l in open(blog)]
    billed = [b["company"] for b in blines if b.get("billed")]
    out.update(bureau_billed=billed, bureau_requests=len(blines),
               bureau_429=sum(1 for b in blines if b["status"] == 429),
               bureau_503=sum(1 for b in blines if b["status"] == 503))
    calls, injected = [], 0
    for line in (open(a.log) if os.path.exists(a.log) else []):
        x = json.loads(line)
        if began - 1 <= x["at"] <= ended and x.get("status") == 200 and "input_tokens" in x:
            calls.append(x)
        elif began - 1 <= x["at"] <= ended and x.get("injected"):
            injected += 1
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
               starts=starts, calls=len(calls), injected_errors=injected, redone=again, asked_again_in_flight=in_flight,
               tokens_in=sum(c["input_tokens"] for c in calls), tokens_out=sum(c["output_tokens"] for c in calls),
               usd=round(sum(c["usd"] for c in calls), 5))
    print(json.dumps(out, ensure_ascii=False))
    if a.keep:
        shutil.copytree(work, a.keep, symlinks=True)
    shutil.rmtree(work, ignore_errors=True)
    shutil.rmtree(os.path.dirname(blog), ignore_errors=True)


if __name__ == "__main__":
    main()
