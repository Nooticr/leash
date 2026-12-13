"""Plays one published workflow once, as it is published, and prints what
it gave as one JSON line.

    python3 compare/harness/run_original.py compare/.work/orig route

The code cells are executed unchanged; `util` is the stand-in beside this
file. Where a notebook cell ends by running its example in a loop
(`route`) or drops the result (`loop`), the same call is made here so that
its result, or the exception it raised, can be written down.
"""
import contextlib
import io
import json
import os
import sys
import time
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import util  # noqa: E402


def cells(work: str, name: str) -> list[str]:
    with open(os.path.join(work, name + ".cells.json")) as f:
        return json.load(f)


def until(cell: str, marker: str) -> str:
    """The cell up to the line that begins with `marker`."""
    lines = cell.split("\n")
    for i, line in enumerate(lines):
        if line.startswith(marker):
            return "\n".join(lines[:i])
    raise SystemExit(f"the published cell no longer has a line beginning with {marker!r}")


def play(work: str, which: str) -> dict:
    ns: dict = {}
    out = {"workflow": which, "ok": True}
    said = io.StringIO()
    began = time.time()
    try:
        with contextlib.redirect_stdout(said):
            if which in ("chain", "parallel", "route"):
                c = cells(work, "basic_workflows")
                exec(c[0], ns)
                exec(c[1], ns)
                if which == "chain":
                    exec(c[2], ns)
                    out["result"] = ns["formatted_result"]
                elif which == "parallel":
                    exec(c[3], ns)
                    out["result"] = ns["impact_results"]
                else:
                    exec(until(c[4], 'print("Processing support tickets'), ns)
                    out["tickets"] = []
                    for ticket in ns["tickets"]:
                        one = {}
                        mark = len(said.getvalue())
                        try:
                            one["reply"] = ns["route"](ticket, ns["support_routes"])
                        except Exception as e:  # what the notebook's loop would have died on
                            one["error"] = f"{type(e).__name__}: {e}"
                        printed = said.getvalue()[mark:]
                        if "Selected route:" in printed:
                            one["route"] = printed.split("Selected route:")[1].split("\n")[0].strip()
                        out["tickets"].append(one)
            elif which == "evaluator":
                c = cells(work, "evaluator_optimizer")
                exec(c[0], ns)
                exec(until(c[1], "loop(task"), ns)
                result, thoughts = ns["loop"](ns["task"], ns["evaluator_prompt"], ns["generator_prompt"])
                out["result"] = result
                out["rounds"] = len(thoughts)
            elif which == "orchestrator":
                c = cells(work, "orchestrator_workers")
                exec(c[0], ns)
                exec(c[1], ns)
                out["result"] = ns["results"]
            else:
                raise SystemExit(f"no workflow named {which}")
    except Exception as e:
        out["ok"] = False
        out["error"] = f"{type(e).__name__}: {e}"
        out["trace"] = traceback.format_exc().strip().split("\n")[-3:]
    out["calls"] = min(util.calls, util.BUDGET)
    out["answers"] = util.answers
    out["tokens_in"], out["tokens_out"] = util.tokens["in"], util.tokens["out"]
    out["seconds"] = round(time.time() - began, 1)
    out["printed"] = said.getvalue()[-4000:]
    return out


if __name__ == "__main__":
    print(json.dumps(play(sys.argv[1], sys.argv[2])))
