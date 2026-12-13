"""Plays the brief of examples/brief for real, whole or killed on the way.

    python3 compare/harness/brief.py <spina binary> plain  10 out.jsonl
    python3 compare/harness/brief.py <spina binary> killed 10 out.jsonl

`plain`: the run is played to its end. `killed`: its process is killed
(SIGKILL) once a number of tasks are done, a number that changes from one
trial to the next, and the same line is run again on the same journal.
Each line written says how the run ended, what it cost, and what was
checked of the result here, by this script and no model: a title, three
or four sections, and no number that the notes do not give.
"""
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
BRIEF = os.path.join(ROOT, "examples", "brief")
NOTES = os.path.join(BRIEF, "notes", "q3.md")


def numbers(text: str) -> set[str]:
    return set(re.findall(r"\d[\d,.]*\d|\d", text))


def events(journal: str) -> list[dict]:
    if not os.path.exists(journal):
        return []
    out = []
    for line in open(journal):
        try:
            out.append(json.loads(line))
        except ValueError:
            pass  # a line cut by the kill
    return out


def line(spina: str, journal: str) -> list[str]:
    return [spina, "run", BRIEF, "topic=the third quarter", "notes=@" + NOTES, "--journal", journal, "--quiet", "yes"]


def marks(result: str) -> dict:
    notes = open(NOTES).read()
    heads = [l for l in result.split("\n") if l.startswith("#")]
    return {
        "a title": len(heads) >= 1 and heads[0].startswith("# "),
        "three or four sections": 3 <= sum(1 for h in heads if h.startswith("## ")) <= 4,
        "no number the notes do not give": numbers(result) <= numbers(notes),
    }


def told(evs: list[dict], begin: float) -> dict:
    turns = [e for e in evs if e["kind"] == "agent.turn"]
    done = [e for e in evs if e["kind"] == "run.done"]
    out = {
        "seconds": round(time.time() - begin, 1),
        "turns": len(turns),
        "refused": sum(1 for e in evs if e["kind"] == "task.attempt_failed"),
        "tokens_in": sum(e["data"].get("input_tokens", 0) for e in turns),
        "tokens_out": sum(e["data"].get("output_tokens", 0) for e in turns),
        "ok": bool(done),
    }
    if done:
        out["marks"] = marks(done[-1]["data"].get("output") or "")
        out["unchecked"] = [u["task"] for u in done[-1]["data"].get("unchecked", [])]
    else:
        failed = [e for e in evs if e["kind"] == "run.failed"]
        out["error"] = failed[-1]["data"].get("reason") if failed else "the run did not end"
    return out


def plain(spina: str) -> dict:
    journal = tempfile.mktemp(suffix=".jsonl")
    begin = time.time()
    subprocess.run(line(spina, journal), capture_output=True, text=True, timeout=1800)
    return told(events(journal), begin)


def killed(spina: str, after: int) -> dict:
    journal = tempfile.mktemp(suffix=".jsonl")
    begin = time.time()
    p = subprocess.Popen(line(spina, journal), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    while p.poll() is None:
        if sum(1 for e in events(journal) if e["kind"] == "task.done") >= after:
            p.send_signal(signal.SIGKILL)
            break
        time.sleep(0.05)
    p.wait()
    before = events(journal)
    done_before = {e["addr"] for e in before if e["kind"] == "task.done"}
    ended_before = any(e["kind"] == "run.done" for e in before)
    subprocess.run(line(spina, journal), capture_output=True, text=True, timeout=1800)
    evs = events(journal)
    later = evs[len(before):]
    out = told(evs, begin)
    out.update(
        killed_after=len(done_before),
        ended_before_the_kill=ended_before,
        turns_before=sum(1 for e in before if e["kind"] == "agent.turn"),
        # A task done before the kill that was started again after it.
        asked_again=sorted({e["addr"] for e in later if e["kind"] == "task.started"} & done_before),
    )
    audit = subprocess.run([spina, "audit", BRIEF, journal], capture_output=True, text=True)
    out["audit"] = (audit.stdout.strip().split("\n") or [""])[-1]
    return out


if __name__ == "__main__":
    spina, mode, n, path = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
    for i in range(n):
        r = plain(spina) if mode == "plain" else killed(spina, 1 + i % 6)
        r.update(mode=mode, run=i + 1)
        with open(path, "a") as f:
            f.write(json.dumps(r) + "\n")
        print(mode, i + 1, json.dumps({k: v for k, v in r.items() if k not in ("mode", "run")}), flush=True)
