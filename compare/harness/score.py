"""Marks what a workflow gave, the same way whoever played it.

    python3 compare/harness/score.py results.jsonl

Each line of the file is what `run_original.py` or `run_leash.py` printed,
with a `side` added. Every mark is a computation on the result: nothing
here is a matter of taste, and no model is asked.
"""
import json
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "inputs.json")) as f:
    INPUTS = json.load(f)
CHECK_STACK = os.path.join(HERE, "..", "leash", "evaluator", "check_stack.py")


def words(text) -> int:
    return len(str(text or "").split())


def chain(r: dict) -> dict:
    text = r.get("result") or ""
    rows = [l for l in text.split("\n") if l.strip().startswith("|") and not set(l) <= set("|:- ")]
    data = rows[1:] if rows else []
    right = 0
    for name, value in INPUTS["metrics"]:
        keys = name.split(" ")
        for row in data:
            if all(k in row.lower() for k in keys) and re.search(rf"(?<![\d.]){value}(?!\d)", row):
                right += 1
                break
    shown = []
    for row in data:
        cells = [c.strip() for c in row.strip().strip("|").split("|")]
        nums = re.findall(r"\d+(?:\.\d+)?", cells[-1]) if cells else []
        if nums:
            shown.append(float(nums[0]))
    return {
        "a table": len(data) >= 2,
        "the eight metrics, each with its value": right == 8,
        "largest first": len(shown) >= 2 and all(a >= b for a, b in zip(shown, shown[1:])),
        "_metrics_right": right,
    }


def route(r: dict) -> dict:
    tickets = r.get("tickets") or []
    answered = sorted_ = opened = 0
    for t, want in zip(tickets, INPUTS["tickets"]):
        reply = (t.get("reply") or "").strip()
        if not reply:
            continue
        answered += 1
        team = (t.get("route") or "").strip().lower()
        if team in want["expect"]:
            sorted_ += 1
        opening = INPUTS["openings"].get(team)
        if opening and reply.startswith(opening):
            opened += 1
    n = len(INPUTS["tickets"])
    return {
        "every ticket answered": answered == n,
        "every ticket to a team that fits": sorted_ == n,
        "every reply opens as its team's rules say": opened == n,
        "_answered": answered, "_fit": sorted_, "_opened": opened,
    }


def parallel(r: dict) -> dict:
    res = r.get("result") or []
    res = res if isinstance(res, list) else []
    full = sum(1 for x in res if words(x) >= 60)
    named = sum(1 for x, g in zip(res, INPUTS["groups"]) if g.lower() in str(x).lower())
    return {
        "four analyses": len(res) == 4,
        "each of sixty words or more": len(res) == 4 and full == 4,
        "each names its group": len(res) == 4 and named == 4,
    }


def evaluator(r: dict) -> dict:
    code = r.get("result") or ""
    if not isinstance(code, str):
        code = ""
    # A fence around the code is taken off: the code is what is marked.
    fenced = re.search(r"```(?:python)?\n(.*?)```", code, re.DOTALL)
    if fenced:
        code = fenced.group(1)
    verdict = "FAILED: nothing was handed in"
    if code.strip():
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "stack.py")
            with open(path, "w") as f:
                f.write(code)
            p = subprocess.run([sys.executable, "-I", CHECK_STACK, path], capture_output=True, text=True, timeout=60)
            verdict = p.stdout.strip() or "FAILED: the check said nothing"
    return {"code was handed in": bool(code.strip()), "the code works, in constant time": verdict == "OK", "_check": verdict}


def orchestrator(r: dict) -> dict:
    res = r.get("result") or []
    if isinstance(res, dict):  # as the cookbook returns it
        pieces = [w.get("result", "") for w in res.get("worker_results", [])]
    else:
        pieces = [p.get("text") or p.get("result") or "" for p in res if isinstance(p, dict)]
    whole = [p for p in pieces if words(p) >= 40 and not p.startswith("[Error")]
    featured = [p for p in pieces if all(f in p.lower() for f in INPUTS["features"])]
    return {
        "two or three pieces": 2 <= len(pieces) <= 3,
        "each a description (forty words or more)": 2 <= len(pieces) <= 3 and len(whole) == len(pieces),
        "each names the three features it was given": 2 <= len(pieces) <= 3 and len(featured) == len(pieces),
        "_pieces": len(pieces),
    }


MARK = {"chain": chain, "route": route, "parallel": parallel, "evaluator": evaluator, "orchestrator": orchestrator}


def main(path: str) -> None:
    runs = [json.loads(l) for l in open(path) if l.strip()]
    table: dict = {}
    for r in runs:
        marks = MARK[r["workflow"]](r)
        key = (r["workflow"], r["side"], r.get("model", ""))
        t = table.setdefault(key, {"runs": 0, "ended": 0, "said_failed": 0, "seconds": 0.0, "marks": {}})
        t["runs"] += 1
        t["ended"] += bool(r.get("ok"))
        t["said_failed"] += not r.get("ok")
        t["seconds"] += r.get("seconds", 0)
        for k, v in marks.items():
            if not k.startswith("_"):
                t["marks"][k] = t["marks"].get(k, 0) + bool(v)
        # Wrong and not said: it ended as if all was well, and a mark is missing.
        wrong = not all(v for k, v in marks.items() if not k.startswith("_"))
        t["silent"] = t.get("silent", 0) + (bool(r.get("ok")) and wrong)
    for (wf, side, model), t in sorted(table.items()):
        print(f"{wf:13} {side:9} {model:10} runs {t['runs']}  ended {t['ended']}  said it failed {t['said_failed']}  "
              f"ended wrong without saying {t['silent']}  ({t['seconds'] / t['runs']:.0f} s a run)")
        for k, v in t["marks"].items():
            print(f"    {v}/{t['runs']}  {k}")


if __name__ == "__main__":
    main(sys.argv[1])
