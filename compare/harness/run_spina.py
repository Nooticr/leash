"""Plays one of the Spina programs once, for real, and prints what it gave
as one JSON line.

    python3 compare/harness/run_spina.py <spina binary> <copy of compare/spina> route

The program is played in a copy of its folder: the evaluator writes the
code it tests under `out/`.
"""
import json
import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def once(spina: str, folder: str, inputs: list[str]) -> dict:
    journal = tempfile.mktemp(suffix=".jsonl")
    began = time.time()
    subprocess.run(
        [spina, "run", folder, *inputs, "--journal", journal, "--quiet", "yes"],
        capture_output=True, text=True, timeout=3600,
    )
    events = [json.loads(line) for line in open(journal)] if os.path.exists(journal) else []
    kinds = [e["kind"] for e in events]
    out = {
        "seconds": round(time.time() - began, 1),
        "turns": kinds.count("agent.turn"),
        "attempts_refused": kinds.count("task.attempt_failed"),
        "refusals": [
            e["data"].get("reason") or e["data"].get("ensure") or ""
            for e in events if e["kind"] in ("ensure.failed", "output.rejected")
        ],
        "told": kinds.count("notify.sent"),
    }
    done = [e for e in events if e["kind"] == "run.done"]
    failed = [e for e in events if e["kind"] == "run.failed"]
    if done:
        out["ok"] = True
        out["result"] = done[-1]["data"].get("output")
    else:
        out["ok"] = False
        out["error"] = (failed[-1]["data"].get("reason") if failed else "the run did not end")
    if os.path.exists(journal):
        os.remove(journal)
    return out


def play(spina: str, root: str, which: str) -> dict:
    folder = os.path.join(root, which)
    if which == "route":
        with open(os.path.join(HERE, "inputs.json")) as f:
            tickets = json.load(f)["tickets"]
        out = {"workflow": which, "tickets": []}
        for t in tickets:
            one = once(spina, folder, ["ticket=" + t["text"]])
            if one["ok"]:
                team, _, reply = one.pop("result").partition("\n")
                one["route"], one["reply"] = team, reply
            out["tickets"].append(one)
        out["ok"] = True
        out["seconds"] = round(sum(t["seconds"] for t in out["tickets"]), 1)
        return out
    return {"workflow": which, **once(spina, folder, [])}


if __name__ == "__main__":
    print(json.dumps(play(sys.argv[1], sys.argv[2], sys.argv[3])))
