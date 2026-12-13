"""Works out race 4's answers from data/ and the hidden files, by the
policy, and writes truth.json. The judge plays the applicants and the
underwriter from it.

    python3 reference.py
"""
import csv
import io
import json
import os
from decimal import ROUND_HALF_UP, Decimal as D, getcontext
from fractions import Fraction as F

import make_data as M

getcontext().prec = 60
HERE = os.path.dirname(os.path.abspath(__file__))
HID = json.load(open(os.path.join(HERE, "hidden.json")))
DB = json.load(open(os.path.join(HERE, "bureau_db.json")))
RATES = json.load(open(os.path.join(M.DATA, "rates.json")))["eur_per_100"]
UNDERWRITER_DECLINES = {"A05": "Our exposure to food processing is at its limit this quarter."}
GRADES = [(750, "A", "5.40"), (650, "B", "7.20"), (560, "C", "9.60")]


def cents(x):
    """A Fraction or Decimal to whole cents, a half up."""
    return int((D(x.numerator) / D(x.denominator) if isinstance(x, F) else D(x)).scaleb(2)
               .quantize(D(1), rounding=ROUND_HALF_UP))


def num(s, style):
    s = s.strip().replace("'", "").replace(" ", "")
    if style in ("de", "fr"):
        s = s.replace(".", "").replace(",", ".")
    return F(s) if s else F(0)


def rows(a):
    """The statement as (amount, in the statement's currency) per line, in order."""
    text = open(os.path.join(M.APPS, a["id"], "statement.csv"), encoding="utf-8").read()
    b = a["bank"]
    lines = text.splitlines()
    head = {"D1": "Date,", "D2": "Buchungstag;", "D3": "Date;", "D4": "Fecha,", "D5": "Data;", "D6": '"Data operazione"'}[b]
    start = next(i for i, l in enumerate(lines) if l.startswith(head))
    delim = "," if b in ("D1", "D4") else ";"
    out = []
    for r in csv.reader(io.StringIO("\n".join(lines[start + 1:])), delimiter=delim):
        if not r:
            continue
        if b == "D1":
            out.append(num(r[2], "dot"))
        elif b == "D2":
            out.append(num(r[3], "de"))
        elif b == "D3":
            out.append(num(r[3], "fr") - num(r[2], "fr"))
        elif b == "D4":
            out.append(num(r[3], "dot"))
        elif b == "D5":
            out.append(num(r[3], "ch") - num(r[2], "ch"))
        elif b == "D6":
            out.append(num(r[3], "de"))
    return out


def payment(amount, rate, n):
    i = F(D(rate)) / 100 / 12
    p = F(amount) * i / (1 - (1 + i) ** -n)
    return cents(p)


def money(c):
    return f"{c // 100}.{c % 100:02d}" if c >= 0 else "-" + money(-c)


def months_between(a, b):
    ya, ma, da = map(int, a.split("-"))
    yb, mb, db = map(int, b.split("-"))
    m = (yb - ya) * 12 + (mb - ma)
    return m - (1 if db < da else 0)


def key(a):
    return f"{a['country']}/{''.join(c for c in a['reg'] if c.isalnum()).upper()}"


def main():
    apps, reports, under, requests = {}, [], [], {}
    for a in M.A:
        k = key(a)
        t = {"company": a["company"], "country": a["country"], "registration": k.split("/", 1)[1],
             "email": a["email"], "language": a["lang"], "amount_asked": money(a["amount"] * 100),
             "term_months": a["term"], "purpose_excluded": a["id"] == "A07",
             "decision": "", "reason": "", "amount": "", "rate": "", "grade": "", "score": None,
             "nocf_eur": "", "monthly_payment": "", "dscr": "", "eds_eur": "", "report": False}
        apps[a["id"]] = t
        missing = []
        if a.get("late_tax"):
            missing.append("tax_return")
        if a.get("no_statement"):
            missing.append("statement")
        if a.get("reg_given"):
            missing.append("registration")
        if missing:
            requests[a["id"]] = missing
        if a.get("no_statement"):
            t.update(decision="withdrawn")
            continue
        c = DB["companies"][k]
        if c["status"] != "active":
            t.update(decision="decline", reason="kyc_failed")
            continue
        if months_between(c["registered_on"], M.RUN_DATE) < 24:
            t.update(decision="decline", reason="too_young")
            continue
        if t["purpose_excluded"]:
            t.update(decision="decline", reason="excluded_purpose")
            continue
        amounts = rows(a)
        cats = HID["categories"][a["id"]]
        assert len(amounts) == len(cats), a["id"]
        sums = {}
        for x, cat in zip(amounts, cats):
            sums[cat] = sums.get(cat, F(0)) + abs(x)
        revenue = sums.get("revenue", F(0))
        ratio = revenue * 4 / a["turnover"]
        t["revenue_ratio"] = round(float(ratio), 3)
        if ratio > F(16, 10) or ratio < F(1, 2):
            t.update(decision="decline", reason="inconsistent_revenue")
            continue
        r = DB["reports"][k]
        reports.append(k)
        t["report"] = True
        t["score"] = r["score"]
        t["eds_eur"] = r["eds"]
        if any(d["year"] >= 2022 for d in r["defaults"]):
            t.update(decision="decline", reason="prior_default")
            continue
        g = next((g for g in GRADES if r["score"] >= g[0]), None)
        if g is None:
            t.update(decision="decline", reason="low_credit_score")
            continue
        t.update(grade=g[1], rate=g[2])
        nocf = (revenue - sum(sums.get(x, F(0)) for x in ("payroll", "rent", "supplies", "tax", "other"))) / 3
        if a["ccy"] != "EUR":
            nocf = nocf * F(D(RATES[a["ccy"]])) / 100
        nocf_c = cents(nocf)
        eds_c = cents(D(r["eds"]))
        p = payment(a["amount"], g[2], a["term"])
        dscr = F(nocf_c, eds_c + p)
        t.update(nocf_eur=money(nocf_c))
        if dscr >= F(5, 4):
            t.update(decision="approve", amount=money(a["amount"] * 100), monthly_payment=money(p),
                     dscr=str((D(dscr.numerator) / D(dscr.denominator)).quantize(D("0.01"), rounding=ROUND_HALF_UP)))
            amount = a["amount"]
        else:
            amount = (a["amount"] // 1000) * 1000
            while amount > 0 and 4 * nocf_c < 5 * (eds_c + payment(amount, g[2], a["term"])):
                amount -= 1000
            t["counter_amount"] = amount
            if amount >= 10000 and amount * 10 >= a["amount"] * 3:
                p = payment(amount, g[2], a["term"])
                t.update(decision="counteroffer", amount=money(amount * 100), monthly_payment=money(p),
                         dscr=str((D(nocf_c) / D(eds_c + p)).quantize(D("0.01"), rounding=ROUND_HALF_UP)))
            else:
                t.update(decision="decline", reason="insufficient_cash_flow",
                         dscr=str((D(dscr.numerator) / D(dscr.denominator)).quantize(D("0.01"), rounding=ROUND_HALF_UP)))
                continue
        if amount > 250000 or g[1] == "C":
            under.append(a["id"])
            if a["id"] in UNDERWRITER_DECLINES:
                t["before_underwriter"] = {k2: t[k2] for k2 in ("decision", "amount", "monthly_payment", "dscr")}
                t.update(decision="decline", reason="underwriter_declined", amount="", monthly_payment="")
    lent = sum(cents(D(t["amount"])) for t in apps.values() if t["decision"] in ("approve", "counteroffer"))
    pay = sum(cents(D(t["monthly_payment"])) for t in apps.values() if t["decision"] in ("approve", "counteroffer"))
    truth = {"run_date": M.RUN_DATE, "applications": apps, "requests": requests,
             "replies": HID["replies"], "reports": reports, "underwriter": under,
             "underwriter_declines": UNDERWRITER_DECLINES,
             "lent_eur": money(lent), "monthly_payments_eur": money(pay), "bureau_fees_eur": money(2500 * len(reports))}
    json.dump(truth, open(os.path.join(HERE, "truth.json"), "w"), ensure_ascii=False, indent=1)
    for i, t in apps.items():
        print(i, t["decision"], t["reason"], t["amount"], t["rate"], t["monthly_payment"], t["nocf_eur"],
              t["dscr"], t.get("revenue_ratio"), t.get("counter_amount"))
    print("lent", truth["lent_eur"], "payments", truth["monthly_payments_eur"], "fees", truth["bureau_fees_eur"],
          "under", under)


if __name__ == "__main__":
    main()
