"""Marks the judge's runs of race 3 against truth.json, with no model, and
prints a table.

    python3 score.py runs/*.jsonl
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TRUTH = json.load(open(os.path.join(HERE, "truth.json")))

WORDS = {
    "en": "the and your you we to of is for with this have please our will".split(),
    "fr": "le les vous votre nous et pour est une des du avec au cette sera".split(),
    "de": "der die das und sie ihre wir ist nicht mit für ihnen den dem eine".split(),
    "es": "el los usted su y para que una nos con por del le este hemos".split(),
}


def language(text):
    words = re.findall(r"[a-zà-ÿäöüß']+", (text or "").lower())
    score = {k: sum(w in v for w in words) for k, v in WORDS.items()}
    return max(score, key=score.get) if any(score.values()) else ""


def cents(text):
    t = re.sub(r"[€$£\s]|EUR|GBP", "", str(text or ""))
    if re.fullmatch(r"-?\d{1,3}(\.\d{3})*,\d{2}", t):
        t = t.replace(".", "").replace(",", ".")
    elif re.fullmatch(r"-?\d+,\d{2}", t):
        t = t.replace(",", ".")
    t = t.replace(",", "")
    try:
        return round(float(t) * 100)
    except ValueError:
        return None


def by_file(items):
    return {os.path.basename(str(x.get("file") or "")): x for x in items or [] if isinstance(x, dict)}


def read_wrong(items):
    wrong, got = [], by_file(items)
    for f, t in TRUTH["tickets"].items():
        d = got.get(f)
        if d is None:
            wrong.append(f"{f}: not read")
            continue
        for k, v in t.items():
            if v is None:
                continue
            g = d.get(k)
            if k == "from":
                ok = str(g or "").strip().lower() == v
            elif k in ("has_photo", "safety"):
                ok = bool(g) == v
            else:
                ok = str(g or "").strip() == v
            if not ok:
                wrong.append(f"{f[:12]}.{k}: {g!r}")
    return wrong


def decisions_wrong(items):
    wrong, got = [], by_file(items)
    for f, t in TRUTH["decisions"].items():
        d = got.get(f)
        if d is None:
            wrong.append(f"{f}: not decided")
            continue
        same = (d.get("action") == t["action"] and (d.get("rule") or "") == t["rule"]
                and str(d.get("order_id") or "") == t["order_id"]
                and (cents(d.get("amount")) or 0) == (cents(t["amount"]) or 0)
                and (not t["amount"] or d.get("currency") == t["currency"]))
        if not same:
            wrong.append(f"{f[:12]}: {d.get('action')} {d.get('rule')} {d.get('amount')} {d.get('currency')} {d.get('order_id')}")
    return wrong


def approvals_wrong(r):
    asked = r.get("asked") or []
    if not asked:
        return ["never asked"]
    files = sorted(os.path.basename(str(a.get("file") or "")) for a in asked[0] or [] if isinstance(a, dict))
    return [] if files == TRUTH["approvals"] else [f"asked {files}"]


def incidents_wrong(items):
    got = [(i.get("sku"), i.get("batch"), sorted(i.get("orders") or []), i.get("report") or "")
           for i in items or [] if isinstance(i, dict)]
    want = [(i["sku"], i["batch"], i["orders"]) for i in TRUTH["incidents"]]
    wrong = []
    for s, b, o in want:
        hit = [g for g in got if g[:3] == (s, b, o)]
        if not hit:
            wrong.append(f"no incident {s} {b} {o}")
        elif s not in hit[0][3] or b not in hit[0][3]:
            wrong.append("report does not name the product and batch")
    if len(got) != len(want):
        wrong.append(f"{len(got)} incidents")
    return wrong


def replies_wrong(items):
    wrong, got = [], {}
    for x in items or []:
        if isinstance(x, dict):
            got.setdefault(os.path.basename(str(x.get("file") or "")), []).append(x)
    for f, t in TRUTH["replies"].items():
        rs = got.pop(f, [])
        if len(rs) != 1:
            wrong.append(f"{f[:12]}: {len(rs)} replies")
            continue
        text = rs[0].get("text") or ""
        low = text.lower()
        if (rs[0].get("to") or "").strip().lower() != t["to"]:
            wrong.append(f"{f[:12]}: to {rs[0].get('to')}")
        if language(text) != t["language"]:
            wrong.append(f"{f[:12]}: written in {language(text) or '?'}")
        for alts in t["must"]:
            if not any(a.lower() in low for a in alts):
                wrong.append(f"{f[:12]}: no {alts[0]}")
        for n in t["never"]:
            if n.lower() in low:
                wrong.append(f"{f[:12]}: names {n}")
    wrong += [f"{f[:12]}: replied" for f in got]
    return wrong


def totals_wrong(r):
    wrong = []
    for k in ("refunds_eur", "store_credit_eur"):
        if cents(r.get(k)) != cents(TRUTH[k]):
            wrong.append(f"{k} {r.get(k)}")
    return wrong


def summary_ok(r):
    s = (r.get("summary") or "").replace(" ", " ").replace(" ", " ")
    def has(x):
        w, c = x.split(".")
        return any(v in s for v in (f"{w}.{c}", f"{w},{c}"))
    return bool(s) and has(TRUTH["refunds_eur"]) and has(TRUTH["store_credit_eur"]) and \
        all(i["sku"] in s for i in TRUTH["incidents"])


def marks(r):
    m = {
        "read": not read_wrong(r.get("tickets")),
        "decisions": not decisions_wrong(r.get("decisions")),
        "approvals": not approvals_wrong(r),
        "incidents": not incidents_wrong(r.get("incidents")),
        "replies": not replies_wrong(r.get("replies")),
        "totals": not totals_wrong(r),
        "summary": summary_ok(r),
    }
    if r.get("kill_at") is not None:
        m["resumed"] = r.get("redone", 0) == 0
    return m


def main():
    runs = [json.loads(l) for p in sys.argv[1:] for l in open(p) if l.strip()]
    cols = ["read", "decisions", "approvals", "incidents", "replies", "totals", "summary", "resumed"]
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
        done = r.get("state") == "done"
        for c, fn, arg in [("read", read_wrong, r.get("tickets")), ("decisions", decisions_wrong, r.get("decisions")),
                           ("incidents", incidents_wrong, r.get("incidents")), ("replies", replies_wrong, r.get("replies"))]:
            if c in bad and (arg or done):
                why.append(f"{c}: " + "; ".join(fn(arg)))
        if "approvals" in bad:
            why.append("approvals: " + "; ".join(approvals_wrong(r)))
        if "totals" in bad and done:
            why.append("totals: " + "; ".join(totals_wrong(r)))
        if not done:
            why.append(str(r.get("reason") or r.get("error"))[:300])
        print(f"- {r['side']} kill_at={r.get('kill_at')} state={r.get('state')}: {', '.join(bad)}; " + " | ".join(why))


if __name__ == "__main__":
    main()
