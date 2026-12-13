"""Plays one of the held Python workflows (compare/python-held) once, for
real, and prints what it gave as one JSON line.

    python3 compare/harness/run_held.py route
"""
import contextlib
import io
import json
import os
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "python-held"))
import util  # noqa: E402
import held  # noqa: E402


def play(which: str) -> dict:
    module = __import__(which)
    out = {"workflow": which, "ok": True}
    told = io.StringIO()
    began = time.time()
    with contextlib.redirect_stderr(told):
        if which == "route":
            with open(os.path.join(HERE, "inputs.json")) as f:
                tickets = json.load(f)["tickets"]
            out["tickets"] = []
            for t in tickets:
                try:
                    team, reply = module.main(t["text"])
                    out["tickets"].append({"ok": True, "route": team, "reply": reply})
                except held.Failed as e:
                    out["tickets"].append({"ok": False, "error": str(e)})
            out["ok"] = all(t["ok"] for t in out["tickets"])
            if not out["ok"]:
                out["error"] = "; ".join(t["error"] for t in out["tickets"] if not t["ok"])
        else:
            more = {"folder": tempfile.mkdtemp()} if which == "evaluator" else {}
            try:
                out["result"] = module.main(**more)
            except held.Failed as e:
                out["ok"] = False
                out["error"] = str(e)
    out["calls"] = util.calls
    out["refusals"] = held.refusals
    out["told"] = told.getvalue().count("[to owner]")
    out["tokens_in"], out["tokens_out"] = util.tokens["in"], util.tokens["out"]
    out["seconds"] = round(time.time() - began, 1)
    return out


if __name__ == "__main__":
    print(json.dumps(play(sys.argv[1])))
