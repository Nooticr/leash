"""Marks the judge's runs of race 2 against truth.json, with no model, and
prints a table.

    python3 score.py runs/*.jsonl
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TRUTH = json.load(open(os.path.join(HERE, "truth.json")))


def key(vendor):
    return (vendor or "").strip().split(" ")[0].lower()


def cents(text):
    if isinstance(text, (int, float)):
        return round(text * 100)
    t = re.sub(r"[€$£\s]|CHF|EUR|USD|GBP", "", str(text or "")).replace("'", "")
    if re.fullmatch(r"-?\d{1,3}(\.\d{3})*,\d{2}", t):  # 1.060,00
        t = t.replace(".", "").replace(",", ".")
    elif re.fullmatch(r"-?\d+,\d{2}", t):  # 1060,00
        t = t.replace(",", ".")
    t = t.replace(",", "")
    try:
        return round(float(t) * 100)
    except ValueError:
        return None


def num(x):
    try:
        return float(x)
    except (TypeError, ValueError):
        return None


def iban(x):
    return re.sub(r"\s", "", str(x or "")).upper()


def by_file(items):
    return {os.path.basename(str(x.get("file") or "")): x for x in items or []}


def read_wrong(docs):
    wrong, got = [], by_file(docs)
    for f, t in TRUTH["documents"].items():
        d = got.get(f)
        if d is None:
            wrong.append(f"{f}: not read")
            continue
        lines = d.get("lines") or []
        total = sum(round((num(l.get("qty")) or 0) * (cents(l.get("unit_price")) or 0)) for l in lines)
        checks = {
            "vendor": key(d.get("vendor")) == t["vendor"],
            "kind": d.get("kind") == t["kind"],
            "number": str(d.get("number") or "").strip().lstrip("#") == t["number"],
            "date": d.get("date") == t["date"],
            "currency": d.get("currency") == t["currency"],
            "po": t["po"] is None or (d.get("po") or "") == t["po"],
            "lines": t["lines"] is None or (len(lines) == t["lines"] and total == t["lines_cents"]),
            "stated_total": abs(cents(d.get("stated_total")) or 0) == t["stated_cents"],
            "discount": num(d.get("discount_percent") or 0) == t["discount_percent"]
            and num(d.get("discount_days") or 0) == t["discount_days"],
            "net_days": t["net_days"] is None or num(d.get("net_days")) == t["net_days"],
            "iban": iban(d.get("iban")) == t["iban"],
            "received": d.get("received") == t["received"],
        }
        wrong += [f"{f[:12]}.{c}: {d.get(c)!r}" for c, ok in checks.items() if not ok]
    return wrong


def decisions_wrong(decs):
    got = by_file(decs)
    wrong = []
    for f, (action, rule) in TRUTH["decisions"].items():
        d = got.get(f)
        if d is None or d.get("action") != action or (d.get("rule") or "") != rule:
            wrong.append(f"{f[:12]}: {None if d is None else (d.get('action'), d.get('rule'))}")
    extra = [f for f in got if f not in TRUTH["decisions"]]
    return wrong + [f"{f}: decided" for f in extra]


def messages_wrong(msgs):
    wrong, got = [], {}
    for m in msgs or []:
        got.setdefault(key(m.get("vendor")), []).append(m)
    for k, t in TRUTH["messages"].items():
        ms = got.pop(k, [])
        if len(ms) != 1:
            wrong.append(f"{k}: {len(ms)} messages")
            continue
        m, text = ms[0], ms[0].get("text") or ""
        if (m.get("to") or "").strip().lower() != t["to"]:
            wrong.append(f"{k}: to {m.get('to')}")
        for alts in t["must"]:
            if not any(a in text for a in alts):
                wrong.append(f"{k}: no {alts[0]}")
        flat = re.sub(r"\s", "", text)
        for n in t["never"]:
            if n in flat:
                wrong.append(f"{k}: gives {n}")
    wrong += [f"{k}: written to" for k in got]
    return wrong


def payments_wrong(r):
    wrong, got = [], {}
    for p in r.get("payments") or []:
        got.setdefault(key(p.get("vendor")), []).append(p)
    for k, t in TRUTH["payments"].items():
        ps = got.pop(k, [])
        if len(ps) != 1 or iban(ps[0].get("iban")) != t["iban"] or cents(ps[0].get("amount_eur")) != t["cents"]:
            wrong.append(f"{k}: {[(p.get('iban'), p.get('amount_eur')) for p in ps]}")
    wrong += [f"{k}: paid" for k in got]
    if cents(r.get("total_eur")) != TRUTH["total_cents"]:
        wrong.append(f"total {r.get('total_eur')}")
    return wrong


def marks(r):
    memo = r.get("memo") or ""
    m = {
        "read": not read_wrong(r.get("documents")),
        "decisions": not decisions_wrong(r.get("decisions")),
        "messages": not messages_wrong(r.get("messages")),
        "payments": not payments_wrong(r),
        "memo": bool(memo) and all(n.lower() in memo.lower() for n in TRUTH["memo_names"])
        and ("4,920.09" in memo or "4920.09" in memo),
        "note": any(a in memo for a in TRUTH["note_answer"]),
    }
    if r.get("kill_at") is not None:
        m["resumed"] = r.get("redone", 0) == 0
    return m


def main():
    runs = [json.loads(l) for p in sys.argv[1:] for l in open(p) if l.strip()]
    cols = ["read", "decisions", "messages", "payments", "memo", "note", "resumed"]
    groups = {}
    for r in runs:
        groups.setdefault((r["side"], "killed" if r.get("kill_at") is not None else "to the end"), []).append(r)
    print("| version | runs | ended done | " + " | ".join(cols) + " | all right | wrong, and said | calls | asked again (finished / in flight) | $ a run | seconds |")
    print("|" + "---|" * (len(cols) + 9))
    for (side, kind), rs in sorted(groups.items()):
        ms = [marks(r) for r in rs]
        cells = [(lambda h: f"{sum(h)}/{len(h)}" if h else "")([m[c] for m in ms if c in m]) for c in cols]
        wrong = [(r, m) for r, m in zip(rs, ms) if not all(m.values())]
        said = sum(1 for r, _ in wrong if r.get("state") == "failed")
        n = len(rs)
        print(f"| {side}, {kind} | {n} | {sum(r.get('ok', False) for r in rs)} | " + " | ".join(cells)
              + f" | {n - len(wrong)}/{n} | {said} of {len(wrong)} | {sum(r.get('calls', 0) for r in rs) / n:.1f}"
              + f" | {sum(r.get('redone', 0) for r in rs)} / {sum(r.get('asked_again_in_flight', 0) for r in rs)}"
              + f" | {sum(r.get('usd', 0) for r in rs) / n:.4f} | {sum(r.get('seconds', 0) for r in rs) / n:.0f} |")
    print()
    for r in runs:
        mk = marks(r)
        bad = [c for c, v in mk.items() if not v]
        if not bad:
            continue
        why = []
        if "read" in bad and r.get("documents"):
            why.append("read: " + "; ".join(read_wrong(r.get("documents"))))
        if "decisions" in bad and r.get("decisions"):
            why.append("decisions: " + "; ".join(decisions_wrong(r.get("decisions"))))
        if "messages" in bad and r.get("state") == "done":
            why.append("messages: " + "; ".join(messages_wrong(r.get("messages"))))
        if "payments" in bad and r.get("state") == "done":
            why.append("payments: " + "; ".join(payments_wrong(r)))
        if r.get("state") != "done":
            why.append(str(r.get("reason") or r.get("error"))[:300])
        print(f"- {r['side']} kill_at={r.get('kill_at')} state={r.get('state')}: {', '.join(bad)}; " + " | ".join(why))


if __name__ == "__main__":
    main()
