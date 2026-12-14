"""Plays one of the Leash programs once, for real, and prints what it gave
as one JSON line.

    python3 compare/harness/run_leash.py <leash binary> <copy of compare/leash> route
    python3 compare/harness/run_leash.py <leash binary> <copy of compare/leash-short> route short

The program is played in a copy of its folder: the evaluator writes the
code it tests under `out/`. With `short`, the folder is a copy of
compare/leash-short, where the first notebook's three workflows are one
program (`basic`) and the router says the team it chose on a line of its own.
"""
import json
import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def once(leash: str, folder: str, inputs: list[str], workflow: list[str] = []) -> dict:
    journal = tempfile.mktemp(suffix=".jsonl")
    began = time.time()
    subprocess.run(
        [leash, "run", folder, *workflow, *inputs, "--journal", journal, "--quiet", "yes"],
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
        "said": [e["data"].get("text", "") for e in events if e["kind"] == "said"],
        "tokens_in": sum(e["data"].get("input_tokens", 0) for e in events if e["kind"] == "agent.turn"),
        "tokens_out": sum(e["data"].get("output_tokens", 0) for e in events if e["kind"] == "agent.turn"),
    }
    done = [e for e in events if e["kind"] == "run.done"]
    failed = [e for e in events if e["kind"] == "run.failed"]
    if done:
        out["ok"] = True
        out["result"] = done[-1]["data"].get("output")
        # What the run said it took with no check of its task reading it.
        out["unchecked"] = [
            u["task"] + " " + ", ".join(u["texts"]) for u in done[-1]["data"].get("unchecked", [])
        ]
    else:
        out["ok"] = False
        out["error"] = (failed[-1]["data"].get("reason") if failed else "the run did not end")
    if os.path.exists(journal):
        os.remove(journal)
    return out


def play(leash: str, root: str, which: str, short: bool = False) -> dict:
    folder = os.path.join(root, which)
    workflow: list[str] = []
    if short and which in ("chain", "parallel", "route"):
        folder, workflow = os.path.join(root, "basic"), [which]
    if which == "route":
        with open(os.path.join(HERE, "inputs.json")) as f:
            tickets = json.load(f)["tickets"]
        out = {"workflow": which, "tickets": []}
        for t in tickets:
            one = once(leash, folder, ["ticket=" + t["text"]], workflow)
            if one["ok"] and short:
                one["reply"] = one.pop("result")
                chosen = [line for line in one["said"] if line.startswith("Selected route:")]
                one["route"] = chosen[-1].split(":", 1)[1].strip() if chosen else ""
            elif one["ok"]:
                team, _, reply = one.pop("result").partition("\n")
                one["route"], one["reply"] = team, reply
            out["tickets"].append(one)
        # A ticket that failed and said so is a run that said it failed.
        out["ok"] = all(t["ok"] for t in out["tickets"])
        if not out["ok"]:
            out["error"] = "; ".join(str(t.get("error")) for t in out["tickets"] if not t["ok"])
        out["seconds"] = round(sum(t["seconds"] for t in out["tickets"]), 1)
        for k in ("turns", "attempts_refused", "tokens_in", "tokens_out"):
            out[k] = sum(t[k] for t in out["tickets"])
        return out
    return {"workflow": which, **once(leash, folder, [], workflow)}


if __name__ == "__main__":
    print(json.dumps(play(sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:] == ["short"])))
