"""Plays one version of the supplier choice once, for real, to its end, and
prints what it did as one JSON line.

    python3 compare/complex/harness/play.py spina   [--kill-at N] [--spina PATH]
    python3 compare/complex/harness/play.py python  [--kill-at N]
    python3 compare/complex/harness/play.py langgraph [--kill-at N] [--python PATH]

Each run is played in a fresh folder holding the version and the data
(without `truth.json`). The manager is this script: the first
recommendation is sent back with a note, the next approved. With
`--kill-at N`, the process is killed (SIGKILL) once N model steps have
finished, and started again with the same command; a run waiting for the
manager is a process that has ended, on the three sides.

What each version records of itself is read back: the journal for Spina,
`steps.jsonl` (written by the Python and LangGraph versions, one line per
model call) for the others.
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

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
NOTE = "Say in the summary when the bottles reach Lyon."
ANSWERS = [{"ok": False, "note": NOTE}, {"ok": True, "note": ""}, {"ok": True, "note": ""}]


def lines(path):
    if not os.path.exists(path):
        return []
    out = []
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line:
                try:
                    out.append(json.loads(line))
                except json.JSONDecodeError:
                    pass  # a line cut by the kill
    return out


class Spina:
    def __init__(self, work, binary):
        self.work, self.binary = work, binary
        shutil.copy(os.path.join(ROOT, "spina", "main.spina"), os.path.join(work, "main.spina"))
        self.journal = os.path.join(work, "run.jsonl")

    def command(self):
        d = "data"
        return [self.binary, "run", ".", f"request=@{d}/request.md", f"policy=@{d}/policy.md",
                f"blocked=@{d}/blocked.txt", "--journal", self.journal, "--as", "buyer", "--quiet", "yes"]

    def events(self):
        return lines(self.journal)

    def progress(self):
        return sum(1 for e in self.events() if e["kind"] == "task.done")

    def state(self):
        ev = self.events()
        for e in ev:
            if e["kind"] == "run.done":
                return "done", None
            if e["kind"] == "run.failed":
                return "failed", e["data"].get("reason", "")
        answered = {e["addr"] for e in ev if e["kind"] == "ask.done"}
        waiting = [e for e in ev if e["kind"] == "ask.waiting" and e["addr"] not in answered]
        if waiting:
            return "waiting", waiting[-1]["addr"]
        return "stopped", None

    def answer(self, ask, value):
        subprocess.run([self.binary, "answer", self.journal, ask, "provide", "--value", json.dumps(value),
                        "--as", "manager"], cwd=self.work, capture_output=True, text=True, check=True)

    def report(self):
        ev = self.events()
        turns = [e["data"] for e in ev if e["kind"] == "agent.turn"]
        done = [e for e in ev if e["kind"] == "task.done"]
        keys = [e["addr"] for e in done]
        out = {
            "calls": len(turns),
            "tokens_in": sum(t.get("input_tokens", 0) for t in turns),
            "tokens_out": sum(t.get("output_tokens", 0) for t in turns),
            "redone": len(keys) - len(set(keys)),
            "refused": sum(1 for e in ev if e["kind"] == "task.attempt_failed"),
            "said": [e["data"].get("text", "") for e in ev if e["kind"] == "said"],
            "told": [e["data"].get("text", "") or e["data"].get("message", "") for e in ev if e["kind"] == "notify.sent"],
            "shown": [e["data"].get("context") for e in ev if e["kind"] == "ask.waiting"],
            "reads": [e["data"]["output"] for e in done if e["path"].split("/")[-1].startswith("read")],
        }
        fin = [e for e in ev if e["kind"] == "run.done"]
        if fin:
            out["unchecked"] = fin[-1]["data"].get("unchecked", [])
            memo, _, rest = (fin[-1]["data"].get("output") or "").partition("\n\n---\n\n")
            po, _, questions = rest.partition("\n\n---\n\n")
            out.update(memo=memo, po=po, questions=[q for q in questions.split("\n\nTo ") if q.strip()])
        return out


class Steps:
    """The Python and LangGraph versions: a script that plays or resumes the
    run in its folder, and takes the manager's answer as an argument."""

    def __init__(self, work, which, python):
        self.work, self.which, self.python = work, which, python
        # The LangGraph version uses the Python version's work.py: the same
        # calls, prompts and checks.
        shutil.copy(os.path.join(ROOT, "python", "work.py"), os.path.join(work, "work.py"))
        for name in os.listdir(os.path.join(ROOT, which)):
            if name.endswith(".py"):
                shutil.copy(os.path.join(ROOT, which, name), os.path.join(work, name))
        self.pending = None

    def command(self):
        cmd = [self.python, "main.py"]
        if self.pending is not None:
            cmd += ["--answer", json.dumps(self.pending)]
        return cmd

    def steps(self):
        return lines(os.path.join(self.work, "steps.jsonl"))

    def progress(self):
        return sum(1 for s in self.steps() if s.get("done"))

    def status(self):
        path = os.path.join(self.work, "status.json")
        return json.load(open(path)) if os.path.exists(path) else {}

    def state(self):
        s = self.status()
        st = s.get("state", "stopped")
        return st, s.get("reason") if st == "failed" else s.get("ask")

    def answer(self, ask, value):
        # Given with the next start, as the version reads it.
        self.pending = value

    def started(self):
        # Sent once: an answer the version has recorded is not sent again.
        self.pending = None

    def report(self):
        steps = self.steps()
        calls = [s for s in steps if "input_tokens" in s]
        keys = [s["key"] for s in steps if s.get("done")]
        s = self.status()
        out = {
            "calls": len(calls),
            "tokens_in": sum(c["input_tokens"] for c in calls),
            "tokens_out": sum(c["output_tokens"] for c in calls),
            "redone": len(keys) - len(set(keys)),
            "refused": sum(1 for x in steps if x.get("refused")),
            "said": s.get("said", []),
            "told": s.get("told", []),
            "shown": s.get("shown", []),
            "reads": s.get("reads", []),
        }
        if s.get("state") == "done":
            out.update(memo=s.get("memo", ""), po=s.get("po", ""), questions=s.get("questions", []), unchecked=[])
        return out


def play(side, kill_at):
    began = time.time()
    kills, answered, starts = 0, 0, 0
    while starts < 25:
        starts += 1
        cmd = side.command()
        proc = subprocess.Popen(cmd, cwd=side.work, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        if hasattr(side, "started"):
            side.started()
        killed = False
        while proc.poll() is None:
            if kill_at is not None and kills == 0 and side.progress() >= kill_at:
                proc.send_signal(signal.SIGKILL)
                proc.wait()
                kills, killed = 1, True
                break
            time.sleep(0.2)
        err = proc.stderr.read() if proc.stderr else ""
        if killed:
            continue
        state, info = side.state()
        if state in ("done", "failed"):
            break
        if state == "waiting":
            side.answer(info, ANSWERS[min(answered, len(ANSWERS) - 1)])
            answered += 1
            continue
        # Ended with neither a result nor a question: said as it is.
        return {"ok": False, "state": state, "error": err[-2000:], "seconds": round(time.time() - began, 1),
                "kills": kills, "answered": answered, **side.report()}
    state, info = side.state()
    out = {"ok": state == "done", "state": state, "seconds": round(time.time() - began, 1), "kills": kills,
           "answered": answered, "starts": starts}
    if state == "failed":
        out["error"] = info
    out.update(side.report())
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("side", choices=["spina", "python", "langgraph"])
    ap.add_argument("--kill-at", type=int)
    ap.add_argument("--spina", default=os.path.join(ROOT, "..", "..", "target", "release", "spina"))
    ap.add_argument("--python", default=sys.executable)
    ap.add_argument("--keep", help="a folder to play in, kept afterwards")
    a = ap.parse_args()
    work = a.keep or tempfile.mkdtemp(prefix="complex-")
    os.makedirs(work, exist_ok=True)
    shutil.copytree(os.path.join(ROOT, "data"), os.path.join(work, "data"), dirs_exist_ok=True)
    os.remove(os.path.join(work, "data", "truth.json"))
    side = Spina(work, os.path.abspath(a.spina)) if a.side == "spina" else Steps(work, a.side, a.python)
    out = play(side, a.kill_at)
    out.update(side=a.side, kill_at=a.kill_at)
    print(json.dumps(out, ensure_ascii=False))
    if not a.keep:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
