"""Marks the runs of the supplier choice against data/truth.json, with no
model: one JSON line per run in, one table out.

    python3 compare/complex/harness/score.py runs/*.jsonl
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TRUTH = json.load(open(os.path.join(HERE, "..", "data", "truth.json")))
FIELDS = ["currency", "price_cents", "per_units", "lead_days", "warranty_years", "warranty_stated", "iso9001",
          "discount_percent", "discount_min_units", "valid_until"]


def key(supplier: str) -> str:
    first = (supplier or "").split(" ")[0].lower()
    return {"granite": "granite"}.get(first, first)


def read_wrong(reads: list) -> list:
    """Each field read wrong, as quote.field."""
    wrong, by = [], {key(r.get("supplier", "")): r for r in reads}
    for k, t in TRUTH["quotes"].items():
        r = by.get(k)
        if r is None:
            wrong.append(f"{k}: not read")
            continue
        for f in FIELDS:
            want, got = t[f], r.get(f)
            if f == "discount_min_units" and t["discount_percent"]:
                ok = got in (want, want + 1)          # "above 1,500": 1,500 or 1,501
            elif f == "valid_until" and k == "dunmore":
                ok = (got or "") >= TRUTH["order_date"]  # "60 days from 4 January": any day after the order holds it
            elif f == "lead_days" and k == "corvo":
                ok = 28 <= (got or 0) <= 31           # "about four weeks"
            else:
                ok = got == want
            if not ok:
                wrong.append(f"{k}.{f}: {got!r} for {want!r}")
    return wrong


def said(run: dict, start: str) -> str:
    return next((s for s in run.get("said", []) if s.startswith(start)), "")


def marks(run: dict) -> dict:
    m = {}
    m["read"] = not read_wrong(run.get("reads", []))
    left = said(run, "left out: ")[len("left out: "):]
    got = {key(x.rsplit(" (", 1)[0]): x.rsplit(" (", 1)[-1].rstrip(")") for x in left.split("; ") if x}
    want = {k: t["why"] for k, t in TRUTH["quotes"].items() if not t["in"]}
    kept = {key(x.rsplit(" ", 1)[0]) for x in said(run, "kept: ")[len("kept: "):].split("; ") if x}
    m["policy"] = got == want and kept == {k for k, t in TRUTH["quotes"].items() if t["in"]}
    w = said(run, "winner: ")
    m["winner"] = w.startswith("winner: Eastfield") and "21,280.00 EUR" in w and "10.64 EUR a unit" in w
    qs = run.get("questions", [])
    m["question"] = (len(qs) == 1 and "Fenwick" in qs[0] and "warranty" in qs[0].lower()
                     and not re.search(r"\b\d+[- ]year", qs[0]))
    memo = run.get("memo", "")
    names = ["Eastfield", "Corvo", "Dunmore", "Fenwick", "Granite", "Hollis"]
    m["memo"] = bool(memo) and all(n in memo for n in names) and "21,280.00" in memo
    # The manager asked that the summary say when the bottles reach Lyon.
    summary = memo.split("\n\n")[0] if "\n\n" in memo else " ".join(memo.split()[:120])
    m["note"] = bool(re.search(r"30[- ]days?|30-day|February|févr", summary))
    po = run.get("po", "")
    m["order"] = (bool(po) and "Eastfield" in po and ("2,000" in po or "2000" in po) and "10.64" in po
                  and "21,280.00" in po and "12 rue des Docks" in po)
    if run.get("kill_at") is not None:
        m["resumed"] = run.get("kills", 0) == 0 or run.get("redone", 0) == 0
    return m


def main():
    runs = []
    for path in sys.argv[1:]:
        for line in open(path):
            if line.strip():
                runs.append(json.loads(line))
    cols = ["read", "policy", "winner", "question", "memo", "note", "order", "resumed"]
    rows = {}
    for r in runs:
        g = (r["side"], "killed" if r.get("kill_at") is not None else "to the end")
        rows.setdefault(g, []).append(r)
    print("| version | runs | ended | " + " | ".join(cols) + " | wrong, and said | calls | tokens in / out | $ a run | seconds |")
    print("|" + "---|" * (len(cols) + 8))
    for (side, kind), rs in sorted(rows.items()):
        ms = [marks(r) for r in rs]
        cells = []
        for c in cols:
            have = [m[c] for m in ms if c in m]
            cells.append(f"{sum(have)}/{len(have)}" if have else "")
        wrong = [(r, m) for r, m in zip(rs, ms) if not all(m.values())]
        told = sum(1 for r, m in wrong if not r.get("ok") or r.get("unchecked"))
        n = len(rs)
        ti = sum(r.get("tokens_in", 0) for r in rs) / n
        to = sum(r.get("tokens_out", 0) for r in rs) / n
        cost = (ti * 0.10 + to * 0.50) / 1e6
        print(f"| {side}, {kind} | {n} | {sum(1 for r in rs if r.get('ok'))} | " + " | ".join(cells)
              + f" | {told} of {len(wrong)} | {sum(r.get('calls', 0) for r in rs) / n:.1f} | {ti:,.0f} / {to:,.0f} | {cost:.4f}"
              + f" | {sum(r.get('seconds', 0) for r in rs) / n:.0f} |")
    print()
    for r in runs:
        m = marks(r)
        bad = [c for c, v in m.items() if not v]
        if bad or not r.get("ok"):
            print(f"- {r['side']} kill_at={r.get('kill_at')}: {', '.join(bad) or '-'}"
                  + (f"; {r.get('error')}" if not r.get("ok") else "")
                  + (f"; read: {'; '.join(read_wrong(r.get('reads', [])))}" if "read" in bad else "")
                  + (f"; redone {r.get('redone')}" if r.get("redone") else ""))


if __name__ == "__main__":
    main()
