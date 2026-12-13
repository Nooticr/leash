"""Choosing a supplier, with LangGraph 1.3: the same calls, prompts and
checks as the Python version (work.py, copied beside this file), the
orchestration in a StateGraph. The reads and the risks are fanned out
with `Send`, three at a time, the run is kept in a SQLite checkpointer
written at every step (`durability="sync"`), and the manager is an
`interrupt()`.

Three at a time is a semaphore in the nodes, not `max_concurrency`: found
by killing a run, with `max_concurrency=3` the writes of a finished read
wait behind the reads still running (they share the executor it limits),
and a run killed during the reads lost every read it had finished (five of
five; seven of seven kept without it). LangGraph 1.3.3, langgraph-checkpoint-sqlite 3.2.0.

    python3 main.py                      # plays the run, or goes on with it
    python3 main.py --answer '{"ok": false, "note": "..."}'   # the manager's answer

A check that fails is asked again with its reason inside the node
(work.ask): a RetryPolicy runs a node again on an exception, and cannot
tell the model why its answer was refused.
"""
import argparse
import json
import operator
import os
import sys
import threading
from typing import Annotated, TypedDict

from langgraph.checkpoint.sqlite import SqliteSaver
from langgraph.graph import END, START, StateGraph
from langgraph.types import Command, Send, interrupt

import work
from work import Failed


class State(TypedDict, total=False):
    i: dict
    seen: Annotated[list, operator.add]
    questions: Annotated[list, operator.add]
    weighed: Annotated[list, operator.add]
    shown: Annotated[list, operator.add]
    ps: list
    c: dict
    draft: int
    rnd: int
    note: str
    earlier: list
    memo_now: str
    passed: bool
    memo: str
    po: str


THREE = threading.BoundedSemaphore(3)


def start(s: State) -> dict:
    return {"i": work.inputs()}


def to_reads(s: State) -> list:
    return [Send("read", {"file": f}) for f in s["i"]["files"]]


def read(arg: dict) -> dict:
    text = work.quote_text(arg["file"])
    with THREE:
        quote = work.read_quote(arg["file"], text)
    return {"seen": [{"file": arg["file"], "text": text, "quote": quote}]}


def policy(s: State) -> dict:
    return {"ps": work.priced(s["i"], s["seen"])}


def to_asks(s: State) -> list:
    sends = [Send("clarify", {"p": p, "q": s["i"]["quantity"]}) for p in s["ps"] if not p["quote"]["warranty_stated"]]
    sends += [Send("risks", {"p": p, "q": s["i"]["quantity"]}) for p in s["ps"] if p["out"] == ""]
    return sends or ["rank"]


def clarify(arg: dict) -> dict:
    p = arg["p"]
    return {"questions": [f"To {p['quote']['supplier']}:\n{work.clarify(p, arg['q'])}"]}


def risks(arg: dict) -> dict:
    p = arg["p"]
    with THREE:
        risk = work.risks(p, arg["q"])
    return {"weighed": [{"quote": p["quote"], "total": p["total"], **risk}]}


def rank(s: State) -> dict:
    return {"c": work.case(s["i"], s["ps"], s.get("weighed", [])), "draft": 1, "rnd": 1, "note": "", "earlier": []}


def recommend(s: State) -> dict:
    return {"memo_now": work.recommend(s["c"], s["note"], s["draft"], s["rnd"], s["earlier"])}


def review(s: State) -> dict:
    rv = work.review(s["c"], s["memo_now"], s["note"], s["draft"], s["rnd"])
    if rv["pass"]:
        return {"passed": True}
    if s["rnd"] >= 3:
        raise Failed("after 3 round(s), still not: review.pass")
    return {"passed": False, "rnd": s["rnd"] + 1, "earlier": s["earlier"] + [[s["memo_now"], rv]]}


def manager(s: State) -> dict:
    # Played again from its start when the answer comes: it does nothing
    # before the interrupt.
    d = interrupt({"ask": f"d{s['draft']}", "memo": s["memo_now"]})
    if d["ok"]:
        return {"memo": s["memo_now"], "shown": [s["memo_now"]]}
    if s["draft"] >= 3:
        raise Failed("the manager sent the recommendation back three times")
    note = d["note"] if not s["note"] else f"{s['note']}\n{d['note']}"
    return {"note": note, "draft": s["draft"] + 1, "rnd": 1, "earlier": [], "passed": False, "shown": [s["memo_now"]]}


def order(s: State) -> dict:
    return {"po": work.order(s["c"])}


def graph() -> StateGraph:
    g = StateGraph(State)
    for name, fn in [("start", start), ("read", read), ("policy", policy), ("clarify", clarify), ("risks", risks),
                     ("rank", rank), ("recommend", recommend), ("review", review), ("manager", manager), ("order", order)]:
        g.add_node(name, fn)
    g.add_edge(START, "start")
    g.add_conditional_edges("start", to_reads, ["read"])
    g.add_edge("read", "policy")
    g.add_conditional_edges("policy", to_asks, ["clarify", "risks", "rank"])
    g.add_edge("clarify", "rank")
    g.add_edge("risks", "rank")
    g.add_edge("rank", "recommend")
    g.add_edge("recommend", "review")
    g.add_conditional_edges("review", lambda s: "manager" if s["passed"] else "recommend", ["manager", "recommend"])
    g.add_conditional_edges("manager", lambda s: "order" if s.get("memo") else "recommend", ["order", "recommend"])
    g.add_edge("order", END)
    return g


def status(**s) -> None:
    path = os.path.join(work.HERE, "status.json")
    with open(path + ".part", "w") as f:
        json.dump(s, f, ensure_ascii=False)
    os.replace(path + ".part", path)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--answer", help="the manager's answer, as JSON: {\"ok\": ..., \"note\": ...}")
    a = ap.parse_args()
    with SqliteSaver.from_conn_string(os.path.join(work.HERE, "state.db")) as saver:
        app = graph().compile(checkpointer=saver)
        cfg = {"configurable": {"thread_id": "run"}}
        snap = app.get_state(cfg)
        if a.answer:
            given = Command(resume=json.loads(a.answer))
        elif snap.values or snap.next:
            given = None  # goes on from the last checkpoint
        else:
            given = {}
        try:
            app.invoke(given, cfg, durability="sync")
        except Failed as e:
            told = "The supplier choice failed"
            print(f"[to buyer] {told}: {e}", file=sys.stderr)
            v = app.get_state(cfg).values
            status(state="failed", reason=str(e), told=[told], reads=[x["quote"] for x in v.get("seen", [])])
            return 1
        snap = app.get_state(cfg)
        v = snap.values
        c = v.get("c", {})
        base = {"reads": [x["quote"] for x in v.get("seen", [])], "said": c.get("said", []), "told": []}
        asks = [i.value for t in snap.tasks for i in t.interrupts]
        if asks:
            status(state="waiting", ask=asks[0]["ask"], shown=v.get("shown", []) + [asks[0]["memo"]], **base)
            return 0
        if snap.next:
            status(state="stopped", **base)
            return 1
        qs = v.get("questions", [])
        base["said"] = base["said"] + [f"Order to {c['winner']} for {c['total']} EUR; {len(qs)} question(s) to suppliers"]
        status(state="done", memo=v["memo"], po=v["po"], questions=qs, shown=v.get("shown", []), **base)
        return 0


if __name__ == "__main__":
    sys.exit(main())
