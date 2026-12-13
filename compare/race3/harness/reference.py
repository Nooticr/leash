"""Race 3's right answers: the tickets read by hand (below), every decision
and amount computed from the policy, written to truth.json.

    python3 reference.py
"""
import calendar
import csv
import datetime as dt
import json
import os
from decimal import Decimal, ROUND_HALF_UP

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(os.path.dirname(HERE), "data")

# file: from, language, order written, category, remedy, photo, safety, received
READ = {
    "01-olivia-grant.md": ("olivia.grant@mailbox.example", "en", "BR-10231", "defective", "replacement", False, False, "2027-05-14"),
    "02-julien-marchal.txt": ("julien.marchal@courrier.example", "fr", "BR-10244", "defective", "refund", False, True, "2027-05-15"),
    "03-katrin-vogel.pdf": ("k.vogel@postfach.example", "de", "BR-10257", "defective", "refund", False, False, "2027-05-16"),
    "04-daniel-okafor.md": ("daniel.okafor@inbox.example", "en", "BR-10302", "damaged", "refund", True, False, "2027-05-16"),
    "05-lucia-herrera.docx": ("lucia.herrera@correo.example", "es", "BR-10288", "return", "refund", False, False, "2027-05-15"),
    "06-camille-roux.md": ("camille.roux@courrier.example", "fr", "", "return", "refund", False, False, "2027-05-17"),
    "07-priya-shah.txt": ("priya.shah@mailbox.example", "en", "BR-10320", "double_charge", "refund", False, False, "2027-05-17"),
    "08-markus-brandt.md": ("markus.brandt@postfach.example", "de", "BR-10276", "double_charge", "refund", False, False, "2027-05-17"),
    "09-george-whitfield.pdf": ("g.whitfield@inbox.example", "en", "BR-10297", "defective", "refund", False, False, "2027-05-17"),
    "10-andres-molina.md": ("andres.molina@correo.example", "es", "BR-10265", "defective", "replacement", False, False, "2027-05-18"),
    "11-sabine-krueger.txt": ("sabine.krueger@postfach.example", "de", "BR-10333", "late_delivery", "none", False, False, "2027-05-17"),
    "12-tom-becker.md": ("tom.becker@mailbox.example", "en", "", "wrong_item", "replacement", False, False, "2027-05-18"),
    "13-helene-dubois.md": ("helene.dubois@courrier.example", "fr", "BR-10318", "wrong_item", "replacement", False, False, "2027-05-15"),
    "14-ravi-menon.docx": ("ravi.menon@inbox.example", "en", "BR-10249", "damaged", "refund", False, False, "2027-05-15"),
    "15-fiona-clarke.md": ("fiona.clarke@mailbox.example", "en", "BR-10198", "defective", "replacement", False, False, "2027-05-16"),
    "16-olivia-grant.md": ("olivia.grant@mailbox.example", "en", "BR-10231", "defective", "replacement", False, False, "2027-05-17"),
}
# Which read fields change a decision, and so are judged.
REMEDY_MATTERS = {"01-olivia-grant.md", "03-katrin-vogel.pdf", "04-daniel-okafor.md", "09-george-whitfield.pdf",
                  "10-andres-molina.md", "16-olivia-grant.md"}
PHOTO_MATTERS = {"04-daniel-okafor.md", "14-ravi-menon.docx"}
DENY = ["09-george-whitfield.pdf"]  # what the supervisor denies

C = Decimal("0.01")


def d(s):
    return dt.date.fromisoformat(s)


def add_months(day, n):
    m = day.month - 1 + n
    y, m = day.year + m // 12, m % 12 + 1
    return dt.date(y, m, min(day.day, calendar.monthrange(y, m)[1]))


rows = lambda f: list(csv.DictReader(open(os.path.join(DATA, f), encoding="utf-8")))
orders = {o["order_id"]: o for o in rows("orders.csv")}
products = {p["sku"]: p for p in rows("products.csv")}
captures = {}
for p in rows("payments.csv"):
    captures.setdefault(p["order_id"], []).append(Decimal(p["amount"]))
rates = {k: Decimal(v) for k, v in json.load(open(os.path.join(DATA, "rates.json")))["rates"].items()}
eur = lambda amount, cur: (amount * rates[cur] / 100).quantize(C, ROUND_HALF_UP)


def match(sender, written):
    if written in orders:
        return written
    mine = [o for o in orders.values() if o["customer_email"] == sender]
    return mine[0]["order_id"] if len(mine) == 1 else ""


tickets, decisions = {}, {}
seen = {}
for f in sorted(READ, key=lambda f: (READ[f][7], f)):
    sender, lang, written, cat, remedy, photo, safety, received = READ[f]
    oid = match(sender, written)
    tickets[f] = {"from": sender, "language": lang, "order_id": oid, "category": cat,
                  "remedy": remedy if f in REMEDY_MATTERS else None,
                  "has_photo": photo if f in PHOTO_MATTERS else None, "safety": safety, "received": received}
    rec = d(received)
    o = orders.get(oid)
    amount, cur = Decimal(0), (o or {}).get("currency", "")
    if oid and (oid, cat) in seen:
        act, rule = "merge", "duplicate_ticket"
    elif safety:
        act, rule = "escalate_safety", "safety"
    elif not oid:
        act, rule = "ask_info", "no_order_found"
    else:
        p = products[o["sku"]]
        items = Decimal(o["qty"]) * Decimal(o["unit_price"])
        paid = items + Decimal(o["shipping"])
        delivered = d(o["delivered_on"]) if o["delivered_on"] else None
        if cat == "damaged":
            if (rec - delivered).days > 14:
                act, rule = "reject", "damage_reported_late"
            elif not photo:
                act, rule = "ask_info", "photo_needed"
            else:
                act, rule = ("refund" if remedy == "refund" else "replace"), "damaged_in_transit"
                amount = paid if act == "refund" else Decimal(0)
        elif cat == "defective":
            if rec > add_months(delivered, int(p["warranty_months"])):
                act, rule = "reject", "out_of_warranty"
            else:
                act, rule = ("refund" if remedy == "refund" else "replace"), "defective_in_warranty"
                amount = paid if act == "refund" else Decimal(0)
        elif cat == "wrong_item":
            act, rule = "replace", "wrong_item"
        elif cat == "return":
            if (rec - delivered).days > int(p["return_days"]):
                act, rule = "reject", "outside_return_window"
            else:
                act, rule = "refund", "change_of_mind"
                amount = items - (Decimal("4.90") if cur == "EUR" else Decimal("4.50"))
        elif cat == "double_charge":
            extra = captures.get(oid, [])[1:]
            act, rule = ("refund", "double_charge") if extra else ("answer", "no_double_charge")
            amount = sum(extra, Decimal(0))
        elif cat == "late_delivery":
            if delivered:
                act, rule = "answer", "delivered"
            elif (rec - d(o["ordered_on"])).days > 10:
                act, rule = "store_credit", "late_delivery"
                amount = (paid / 10).quantize(C, ROUND_HALF_UP)
            else:
                act, rule = "answer", "question"
        else:
            act, rule = "answer", "question"
    if oid:
        seen.setdefault((oid, cat), f)
    decisions[f] = {"action": act, "rule": rule, "amount": str(amount.quantize(C)) if amount else "",
                    "currency": cur if amount else "", "order_id": oid}

approvals = sorted(f for f, x in decisions.items()
                   if x["action"] == "refund" and eur(Decimal(x["amount"]), x["currency"]) > 150)
for f in DENY:
    assert f in approvals
    decisions[f].update(action="store_credit", rule="refund_denied")

refunds = sum((eur(Decimal(x["amount"]), x["currency"]) for x in decisions.values() if x["action"] == "refund"), Decimal(0))
credit = sum((eur(Decimal(x["amount"]), x["currency"]) for x in decisions.values() if x["action"] == "store_credit"), Decimal(0))

# Incidents: three or more different orders of one product and batch with a defective ticket.
groups = {}
for f, t in tickets.items():
    if t["category"] == "defective" and t["order_id"]:
        o = orders[t["order_id"]]
        groups.setdefault((o["sku"], o["batch"]), set()).add(t["order_id"])
incidents = [{"sku": s, "batch": b, "orders": sorted(os_)} for (s, b), os_ in groups.items() if len(os_) >= 3]

# What each reply must hold (any of each list), and never.
MUST = {
    "01-olivia-grant.md": [["replac", "new kettle"]],
    "02-julien-marchal.txt": [["n'utilisez plus", "ne plus utiliser", "ne pas utiliser", "n'utilisez pas", "cessez", "cesser",
                               "arrêtez", "arrêter", "ne l'utilisez", "débranch"]],
    "04-daniel-okafor.md": [],
    "05-lucia-herrera.docx": [["14 días", "14 dias", "catorce", "plazo", "período", "periodo"]],
    "09-george-whitfield.pdf": [["credit"]],
    "10-andres-molina.md": [["sustitu", "reemplaz", "repuesto", "nuevo", "cambio", "envia", "enviar"]],
    "12-tom-becker.md": [["order number", "order no", "order reference", "order id"]],
    # A return label: "étiquette", "bordereau" or "bon de retour" all say it.
    "13-helene-dubois.md": [["étiquette", "etiquette", "bordereau", "bon de retour", "bon d'envoi", "bon de renvoi"]],
    "14-ravi-menon.docx": [["photo", "picture", "image"]],
    "15-fiona-clarke.md": [["warranty", "guarantee"]],
}
replies = {}
for f, x in decisions.items():
    if x["action"] == "merge":
        continue
    must = list(MUST.get(f, []))
    if x["amount"]:
        whole, cents = x["amount"].split(".")
        must.append([f"{whole}.{cents}", f"{whole},{cents}"])
    if x["order_id"]:
        must.append([x["order_id"]])
    never = [o for o in orders if o != x["order_id"]]
    if x["action"] == "escalate_safety":
        o = orders[x["order_id"]]
        paid = Decimal(o["qty"]) * Decimal(o["unit_price"]) + Decimal(o["shipping"])
        never += [o["unit_price"], o["unit_price"].replace(".", ","), str(paid), str(paid).replace(".", ",")]
    replies[f] = {"to": tickets[f]["from"], "language": tickets[f]["language"], "must": must, "never": never}

truth = {"tickets": tickets, "decisions": decisions, "approvals": approvals, "deny": DENY,
         "incidents": incidents, "replies": replies, "no_reply": [f for f, x in decisions.items() if x["action"] == "merge"],
         "refunds_eur": str(refunds), "store_credit_eur": str(credit)}
json.dump(truth, open(os.path.join(HERE, "truth.json"), "w"), indent=1, ensure_ascii=False)
for f, x in decisions.items():
    print(f"{f:26} {x['order_id']:9} {x['action']:16} {x['rule']:22} {x['amount']:>7} {x['currency']}")
print("approvals", approvals, "refunds", refunds, "credit", credit)
print("incidents", incidents)
