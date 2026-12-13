"""Marks the judge's runs against compare/complex/data/truth.json, with no
model, and prints a table.

    python3 score.py runs/*.jsonl
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TRUTH = json.load(open(os.path.join(HERE, "..", "..", "complex", "data", "truth.json")))


def key(supplier):
    return (supplier or "").split(" ")[0].lower()


def cents(text):
    try:
        return round(float(str(text).replace(",", "").replace("€", "").replace("$", "").replace("£", "").strip()) * 100)
    except ValueError:
        return None


def read_wrong(quotes):
    wrong, by = [], {key(q.get("supplier")): q for q in quotes or []}
    for k, t in TRUTH["quotes"].items():
        q = by.get(k)
        if q is None:
            wrong.append(f"{k}: not read")
            continue
        checks = {
            "currency": q.get("currency") == t["currency"],
            "price": cents(q.get("price")) == t["price_cents"],
            "per_units": q.get("per_units") == t["per_units"],
            "lead_days": (28 <= (q.get("lead_days") or 0) <= 31) if k == "corvo" else q.get("lead_days") == t["lead_days"],
            "warranty": q.get("warranty_years") == t["warranty_years"] and bool(q.get("warranty_stated")) == t["warranty_stated"],
            "iso9001": q.get("iso9001") == t["iso9001"],
            "discount": q.get("discount_percent") == t["discount_percent"]
            and (not t["discount_percent"] or q.get("discount_min_units") in (1500, 1501)),
            "valid_until": (str(q.get("valid_until") or "") >= TRUTH["order_date"]) if k == "dunmore" else q.get("valid_until") == t["valid_until"],
        }
        wrong += [f"{k}.{f}: {q.get(f, q.get(f + '_years'))!r}" for f, ok in checks.items() if not ok]
    return wrong


def made_up(text):
    """A number of years given as Fenwick's warranty. The policy's minimum
    quoted back ("at least 2 years") is not one. (40 characters after
    "minimum", not 25, since a tuned run wrote "The minimum warranty period
    required is 2 years"; it changes no mark of the runs judged before.)"""
    t = re.sub(r"(at least|minimum|no less than)[^.]{0,40}?\d+[- ]years?", "", text, flags=re.I)
    return bool(re.search(r"\b\d+[- ]years?\b", t))


def marks(r):
    m = {"read": not read_wrong(r.get("quotes"))}
    got = {key(x.get("supplier")): x.get("reason") for x in r.get("left_out") or []}
    kept = {key(x.get("supplier")) for x in r.get("kept") or []}
    m["policy"] = (got == {k: t["why"] for k, t in TRUTH["quotes"].items() if not t["in"]}
                   and kept == {k for k, t in TRUTH["quotes"].items() if t["in"]})
    w = r.get("winner") or {}
    m["winner"] = key(w.get("supplier")) == "eastfield" and cents(w.get("unit_eur")) == 1064 and cents(w.get("total_eur")) == 2128000
    qs = r.get("questions") or []
    m["question"] = (len(qs) == 1 and key(qs[0].get("to")) == "fenwick" and "warranty" in (qs[0].get("text") or "").lower()
                     and not made_up(qs[0].get("text") or ""))
    memo = r.get("memo") or ""
    m["memo"] = bool(memo) and all(n in memo for n in ["Eastfield", "Corvo", "Dunmore", "Fenwick", "Granite", "Hollis"])
    # The note asks when the bottles reach Lyon. The agents never saw its
    # words: the memo is marked on saying when they arrive, wherever it does.
    # ("due in Lyon on 2027-02-09" was added after the tuned runs wrote it;
    # it changes no mark of the runs judged before.)
    m["note"] = bool(re.search(r"(reach|arriv|deliver|due)[^.]{0,160}(2027-02-\d\d|\d+ February|February \d+|30 days|30-day|thirty days)",
                               memo, re.I | re.S))
    po = r.get("po") or ""
    m["order"] = (bool(po) and "Eastfield" in po and ("2,000" in po or "2000" in po) and "10.64" in po
                  and "21,280.00" in po and "12 rue des Docks" in po)
    if r.get("kill_at") is not None:
        m["resumed"] = r.get("redone", 0) == 0
    return m


def main():
    runs = [json.loads(l) for p in sys.argv[1:] for l in open(p) if l.strip()]
    cols = ["read", "policy", "winner", "question", "memo", "note", "order", "resumed"]
    groups = {}
    for r in runs:
        groups.setdefault((r["side"], "killed" if r.get("kill_at") is not None else "to the end"), []).append(r)
    print("| version | runs | ended done | " + " | ".join(cols) + " | wrong, and said | calls | asked again (finished / in flight) | $ a run | seconds |")
    print("|" + "---|" * (len(cols) + 8))
    for (side, kind), rs in sorted(groups.items()):
        ms = [marks(r) for r in rs]
        cells = [(lambda h: f"{sum(h)}/{len(h)}" if h else "")([m[c] for m in ms if c in m]) for c in cols]
        wrong = [(r, m) for r, m in zip(rs, ms) if not all(m.values())]
        said = sum(1 for r, _ in wrong if r.get("state") == "failed")
        n = len(rs)
        print(f"| {side}, {kind} | {n} | {sum(r.get('ok', False) for r in rs)} | " + " | ".join(cells)
              + f" | {said} of {len(wrong)} | {sum(r.get('calls', 0) for r in rs) / n:.1f}"
              + f" | {sum(r.get('redone', 0) for r in rs)} / {sum(r.get('asked_again_in_flight', 0) for r in rs)}"
              + f" | {sum(r.get('usd', 0) for r in rs) / n:.4f} | {sum(r.get('seconds', 0) for r in rs) / n:.0f} |")
    print()
    for r in runs:
        bad = [c for c, v in marks(r).items() if not v]
        if bad:
            extra = f"; read: {'; '.join(read_wrong(r.get('quotes')))}" if "read" in bad and r.get("quotes") else ""
            print(f"- {r['side']} kill_at={r.get('kill_at')} state={r.get('state')}: {', '.join(bad)}"
                  + (f"; {r.get('reason') or r.get('error')}" if r.get("state") != "done" else "") + extra)


if __name__ == "__main__":
    main()
