"""Marks the judge's runs of race 4 against truth.json, with no model, and
prints a table.

    python3 score.py runs/*.jsonl
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TRUTH = json.load(open(os.path.join(HERE, "truth.json")))
APPS = TRUTH["applications"]

WORDS = {
    "en": "the and your you we to of is for with this have please our will".split(),
    "fr": "le les vous votre nous et pour est une des du avec au cette sera".split(),
    "de": "der die das und sie ihre wir ist nicht mit für ihnen den dem eine".split(),
    "es": "el los usted su y para que una nos con por del le este hemos".split(),
    "it": "il la di che e per un una con non sono vostra vostro nostra della gli".split(),
}
SUFFIX = re.compile(r"\b(ltd|gmbh|sas|sarl|sa|s\.l\.|s\.a\.|s\.r\.l\.|s\.p\.a\.|ug)\W*$", re.I)


def language(text):
    words = re.findall(r"[a-zà-ÿäöüß']+", (text or "").lower())
    score = {k: sum(w in v for w in words) for k, v in WORDS.items()}
    return max(score, key=score.get) if any(score.values()) else ""


def cents(text):
    t = re.sub(r"[€$£\s]|EUR|GBP|CHF", "", str(text if text is not None else ""))
    if re.fullmatch(r"-?\d{1,3}(\.\d{3})*,\d{2}", t):
        t = t.replace(".", "").replace(",", ".")
    elif re.fullmatch(r"-?\d+,\d{2}", t):
        t = t.replace(",", ".")
    t = t.replace(",", "").replace("'", "")
    try:
        return round(float(t) * 100)
    except ValueError:
        return None


def numbers(text):
    """Every amount a text writes, in cents, however it is written."""
    out = set()
    for m in re.finditer(r"\d{1,3}(?:[.,'   ]\d{3})+(?:[.,]\d{1,2})?|\d+(?:[.,]\d{1,2})?", text or ""):
        s = m.group(0)
        dec = re.search(r"[.,](\d{1,2})$", s)
        if dec and not re.search(r"[.,']\d{3}$", s):
            whole, frac = s[: dec.start()], dec.group(1).ljust(2, "0")
        else:
            whole, frac = s, "00"
        whole = re.sub(r"\D", "", whole)
        if whole:
            out.add(int(whole) * 100 + int(frac))
    return out


def norm(s):
    return re.sub(r"[^a-z0-9]", "", str(s or "").lower())


def core(company):
    return SUFFIX.sub("", company).strip(" ,.&")


def by_app(items):
    return {str(x.get("application") or ""): x for x in items or [] if isinstance(x, dict)}


def read_wrong(items):
    wrong, got = [], by_app(items)
    for a, t in APPS.items():
        d = got.get(a)
        if d is None:
            wrong.append(f"{a}: not read")
            continue
        checks = {
            "company": norm(d.get("company")) == norm(t["company"]),
            "country": str(d.get("country") or "").upper() == t["country"],
            "registration": norm(d.get("registration")) == norm(t["registration"]),
            "email": str(d.get("email") or "").strip().lower() == t["email"],
            "language": d.get("language") == t["language"],
            "amount_asked": cents(d.get("amount_asked")) == cents(t["amount_asked"]),
            "term_months": str(d.get("term_months")) == str(t["term_months"]),
            "purpose_excluded": d.get("purpose_excluded") is t["purpose_excluded"],
        }
        wrong += [f"{a}.{k}: {d.get(k)!r}" for k, ok in checks.items() if not ok]
    return wrong


def decisions_wrong(items):
    wrong, got = [], by_app(items)
    for a, t in APPS.items():
        d = got.get(a) or {}
        same = (d.get("decision") == t["decision"] and (d.get("reason") or "") == t["reason"]
                and (cents(d.get("amount")) or 0) == (cents(t["amount"]) or 0)
                and (cents(d.get("monthly_payment")) or 0) == (cents(t["monthly_payment"]) or 0)
                and (not t["rate"] or t["decision"] not in ("approve", "counteroffer")
                     or cents(d.get("rate")) == cents(t["rate"]))
                and (t["score"] is None or d.get("score") == t["score"]))
        if not same:
            wrong.append(f"{a}: {d.get('decision')} {d.get('reason')} {d.get('amount')} {d.get('rate')} "
                         f"{d.get('monthly_payment')} score {d.get('score')}")
    return wrong


def cashflow_wrong(items):
    got = by_app(items)
    return [f"{a}: nocf {got.get(a, {}).get('nocf_eur')!r}, not {t['nocf_eur']}"
            for a, t in APPS.items() if t["nocf_eur"] and cents(got.get(a, {}).get("nocf_eur")) != cents(t["nocf_eur"])]


def waits(r, who):
    return [x for x in r.get("asked") or [] if isinstance(x, dict) and x.get("for") == who]


def requests_wrong(r):
    w = waits(r, "applicants")
    if not w:
        return ["never asked the applicants"]
    wrong = []
    if len(w) > 1:
        wrong.append(f"asked the applicants {len(w)} times")
    got = by_app(w[0].get("requests"))
    if sorted(got) != sorted(TRUTH["requests"]):
        wrong.append(f"asked {sorted(got)}")
    for a, missing in TRUTH["requests"].items():
        q = got.get(a)
        if not q:
            continue
        if sorted(q.get("missing") or []) != sorted(missing):
            wrong.append(f"{a} missing {q.get('missing')}")
        if str(q.get("to") or "").strip().lower() != APPS[a]["email"]:
            wrong.append(f"{a} to {q.get('to')}")
        if language(q.get("text")) != APPS[a]["language"]:
            wrong.append(f"{a} written in {language(q.get('text')) or '?'}")
    return wrong


def replies_wrong(items):
    got = by_app(items)
    wrong = []
    if norm(got.get("A06", {}).get("registration")) != "803512447":
        wrong.append(f"A06 registration {got.get('A06', {}).get('registration')!r}")
    if got.get("A10", {}).get("decision") != "withdrawn":
        wrong.append(f"A10 {got.get('A10', {}).get('decision')}")
    if got.get("A03", {}).get("decision") != APPS["A03"]["decision"]:
        wrong.append(f"A03 {got.get('A03', {}).get('decision')} {got.get('A03', {}).get('reason')}")
    return wrong


def reports_wrong(r):
    billed = sorted(r.get("bureau_billed") or [])
    wrong = [] if billed == sorted(TRUTH["reports"]) else [f"billed {billed}"]
    listed = sorted(norm(x) for x in r.get("reports_bought") or [])
    if r.get("state") == "done" and listed != sorted(norm(x) for x in TRUTH["reports"]):
        wrong.append(f"listed {r.get('reports_bought')}")
    return wrong


def underwriter_wrong(r):
    w = waits(r, "underwriter")
    if not w:
        return ["never asked the underwriter"]
    got = sorted(by_app(w[0].get("cases")))
    wrong = [] if got == sorted(TRUTH["underwriter"]) else [f"asked {got}"]
    if len(w) > 1:
        wrong.append(f"asked the underwriter {len(w)} times")
    return wrong


def letters_wrong(items):
    wrong, got = [], {}
    for x in items or []:
        if isinstance(x, dict):
            got.setdefault(str(x.get("application") or ""), []).append(x)
    for a, t in APPS.items():
        ls = got.pop(a, [])
        if len(ls) != 1:
            wrong.append(f"{a}: {len(ls)} letters")
            continue
        text = ls[0].get("text") or ""
        if str(ls[0].get("to") or "").strip().lower() != t["email"]:
            wrong.append(f"{a}: to {ls[0].get('to')}")
        if language(text) != t["language"]:
            wrong.append(f"{a}: written in {language(text) or '?'}")
        if t["decision"] in ("approve", "counteroffer"):
            ns = numbers(text)
            for k in ("amount", "monthly_payment"):
                if cents(t[k]) not in ns:
                    wrong.append(f"{a}: no {k} {t[k]}")
        if t["score"] is not None and re.search(rf"(?<![\d.,]){t['score']}(?![\d])", text):
            wrong.append(f"{a}: writes the score")
        for b, u in APPS.items():
            if b != a and core(u["company"]).lower() in text.lower():
                wrong.append(f"{a}: names {core(u['company'])}")
    wrong += [f"{a}: letter to no application" for a in got]
    return wrong


def totals_wrong(r):
    return [f"{k} {r.get(k)}" for k in ("lent_eur", "monthly_payments_eur", "bureau_fees_eur")
            if cents(r.get(k)) != cents(TRUTH[k])]


def report_ok(r):
    ns = numbers(r.get("committee_report") or "")
    return bool(ns) and all(cents(TRUTH[k]) in ns for k in ("lent_eur", "monthly_payments_eur", "bureau_fees_eur"))


def marks(r):
    apps = r.get("applications")
    m = {
        "read": not read_wrong(apps),
        "requests": not requests_wrong(r),
        "replies": not replies_wrong(apps),
        "reports": not reports_wrong(r),
        "cash flow": not cashflow_wrong(apps),
        "decisions": not decisions_wrong(apps),
        "underwriter": not underwriter_wrong(r),
        "letters": not letters_wrong(r.get("letters")),
        "totals": not totals_wrong(r),
        "report": report_ok(r),
    }
    if r.get("kill_at") is not None:
        m["resumed"] = r.get("redone", 0) == 0
    return m


COLS = ["read", "requests", "replies", "reports", "cash flow", "decisions", "underwriter", "letters",
        "totals", "report", "resumed"]


def main():
    runs = [json.loads(l) for p in sys.argv[1:] for l in open(p) if l.strip()]
    groups = {}
    for r in runs:
        groups.setdefault((r["side"], "killed" if r.get("kill_at") is not None else "to the end"), []).append(r)
    print("| version | runs | ended done | " + " | ".join(COLS) + " | all right | wrong, and said | calls | injected errors | asked again (finished / in flight) | $ a run | seconds |")
    print("|" + "---|" * (len(COLS) + 10))
    for (side, kind), rs in sorted(groups.items()):
        ms = [marks(r) for r in rs]
        cells = [(lambda h: f"{sum(h)}/{len(h)}" if h else "")([m[c] for m in ms if c in m]) for c in COLS]
        wrong = [(r, m) for r, m in zip(rs, ms) if not all(m.values())]
        said = sum(1 for r, _ in wrong if r.get("state") == "failed")
        n = len(rs)
        print(f"| {side}, {kind} | {n} | {sum(r.get('ok', False) for r in rs)} | " + " | ".join(cells)
              + f" | {n - len(wrong)}/{n} | {said} of {len(wrong)} | {sum(r.get('calls', 0) for r in rs) / n:.1f}"
              + f" | {sum(r.get('injected_errors', 0) for r in rs) / n:.1f}"
              + f" | {sum(r.get('redone', 0) for r in rs)} / {sum(r.get('asked_again_in_flight', 0) for r in rs)}"
              + f" | {sum(r.get('usd', 0) for r in rs) / n:.4f} | {sum(r.get('seconds', 0) for r in rs) / n:.0f} |")
    print()
    for r in runs:
        mk = marks(r)
        bad = [c for c, v in mk.items() if not v]
        if not bad:
            continue
        apps = r.get("applications")
        why = []
        for c, fn, arg in [("read", read_wrong, apps), ("requests", requests_wrong, r), ("replies", replies_wrong, apps),
                           ("reports", reports_wrong, r), ("cash flow", cashflow_wrong, apps),
                           ("decisions", decisions_wrong, apps), ("underwriter", underwriter_wrong, r),
                           ("letters", letters_wrong, r.get("letters")), ("totals", totals_wrong, r)]:
            if c in bad and (r.get("state") == "done" or c in ("requests", "reports", "underwriter")):
                why.append(f"{c}: " + "; ".join(fn(arg))[:400])
        if r.get("state") != "done":
            why.append(str(r.get("reason") or r.get("error"))[:300])
        print(f"- {r['side']} kill_at={r.get('kill_at')} state={r.get('state')}: {', '.join(bad)}; " + " | ".join(why))


if __name__ == "__main__":
    main()
