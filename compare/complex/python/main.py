"""Choosing a supplier, in plain Python: the Anthropic SDK, the standard
library, and what a careful developer writes to meet the requirements of
compare/complex/DESIGN.md (checks and retries are in work.py, shared with
the LangGraph version; the store of finished steps, the wait for the
manager and the failures said are here).

    python3 main.py                      # plays the run, or goes on with it
    python3 main.py --answer '{"ok": false, "note": "..."}'   # the manager's answer

The run is the folder it is played in: steps.jsonl holds every model call
and every finished step (a step found there is not asked again), and
status.json says where the run stands.
"""
import argparse
import json
import os
import sys
from concurrent.futures import ThreadPoolExecutor

import work
from work import Failed


def load() -> tuple[dict, list]:
    store, answers = {}, []
    path = os.path.join(work.HERE, "steps.jsonl")
    if os.path.exists(path):
        for line in open(path):
            try:
                s = json.loads(line)
            except json.JSONDecodeError:
                continue  # a line cut short by a crash: that step is asked again
            if s.get("done"):
                store[s["key"]] = s["value"]
            elif "answered" in s:
                answers.append(s["value"])
    return store, answers


def status(**s) -> None:
    path = os.path.join(work.HERE, "status.json")
    with open(path + ".part", "w") as f:
        json.dump(s, f, ensure_ascii=False)
        f.flush()
        os.fsync(f.fileno())
    os.replace(path + ".part", path)


def run(store: dict, answers: list) -> dict:
    i = work.inputs()
    q = i["quantity"]

    # 1. Each quote read, three at a time.
    def read(f):
        text = work.quote_text(f)
        return {"file": f, "text": text, "quote": work.read_quote(f, text, store)}

    with ThreadPoolExecutor(3) as ex:
        seen = list(ex.map(read, i["files"]))

    # 2 and 3. Priced and held to the policy.
    ps = work.priced(i, seen)
    kept = [p for p in ps if p["out"] == ""]

    # 4. What a quote leaves out is asked of its supplier.
    questions = [f"To {p['quote']['supplier']}:\n{work.clarify(p, q, store)}" for p in ps if not p["quote"]["warranty_stated"]]
    if not kept:
        raise Failed("no quote meets the policy")

    # 5. The risks of each supplier still in, three at a time.
    with ThreadPoolExecutor(3) as ex:
        weighed = list(ex.map(lambda p: {"quote": p["quote"], "total": p["total"], **work.risks(p, q, store)}, kept))

    # 6. Ranked, and what the memo is written from.
    c = work.case(i, ps, weighed)
    base = {"reads": [s["quote"] for s in seen], "said": c["said"]}

    # 7, 8 and 9. Written and reviewed until the review passes; decided by
    # the manager, who may send it back with a note: three times at most.
    note, shown, memo = "", [], None
    for draft in range(1, 4):
        earlier = []
        for rnd in range(1, 4):
            m = work.recommend(c, note, draft, rnd, earlier, store)
            rv = work.review(c, m, note, draft, rnd, store)
            if rv["pass"]:
                break
            earlier.append((m, rv))
        else:
            raise Failed("after 3 round(s), still not: review.pass")
        shown.append(m)
        if len(answers) < draft:
            return {"state": "waiting", "ask": f"d{draft}", "shown": shown, **base}
        d = answers[draft - 1]
        if d["ok"]:
            memo = m
            break
        note = d["note"] if not note else f"{note}\n{d['note']}"
    else:
        raise Failed("the manager sent the recommendation back three times")

    # 10. The purchase order.
    po = work.order(c, store)

    # 11. The buyer is told.
    said = c["said"] + [f"Order to {c['winner']} for {c['total']} EUR; {len(questions)} question(s) to suppliers"]
    return {"state": "done", "memo": memo, "po": po, "questions": questions, "shown": shown, **base, "said": said}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--answer", help="the manager's answer, as JSON: {\"ok\": ..., \"note\": ...}")
    a = ap.parse_args()
    store, answers = load()
    if a.answer:
        value = json.loads(a.answer)
        work.log({"answered": len(answers) + 1, "value": value})
        answers.append(value)
    try:
        s = run(store, answers)
    except Failed as e:
        told = "The supplier choice failed"
        print(f"[to buyer] {told}: {e}", file=sys.stderr)
        status(state="failed", reason=str(e), told=[told])
        return 1
    status(**s, told=[])
    return 0


if __name__ == "__main__":
    sys.exit(main())
