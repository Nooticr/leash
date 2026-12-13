"""Supplier payment run, orchestrated with LangGraph.

./run.sh                      play the run, or go on with the run in this folder
./run.sh --answer '{...}'     give the controller's answer and go on
./run.sh --history            show what the run did, step by step
"""
import csv
import hashlib
import json
import operator
import os
import re
import sqlite3
import sys
import threading
import time
from datetime import date, timedelta
from decimal import Decimal, ROUND_HALF_UP, InvalidOperation
from pathlib import Path
from typing import Annotated, Any, TypedDict

import anthropic
from langgraph.checkpoint.sqlite import SqliteSaver
from langgraph.errors import GraphBubbleUp
from langgraph.graph import END, START, StateGraph
from langgraph.types import Command, Send, interrupt

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"
STATE_DIR = HERE / "state"
STATUS = HERE / "status.json"
MODEL = "claude-haiku-5-5"
MAX_ATTEMPTS = 3
MAX_REVIEW_ROUNDS = 3
MAX_DECISIONS = 3
THREAD = {"configurable": {"thread_id": "payment-run"}, "max_concurrency": 3}

# ---------------------------------------------------------------- data


def load_csv(name):
    with open(DATA / name, newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def norm_iban(s):
    return re.sub(r"[^A-Z0-9]", "", (s or "").upper())


def norm_key(s):
    return re.sub(r"[^a-z0-9]", "", (s or "").lower())


def fmt_eur(d: Decimal) -> str:
    return f"{d.quantize(Decimal('0.01'), rounding=ROUND_HALF_UP):,.2f}"


def fmt_amt(d: Decimal) -> str:
    if d == d.quantize(Decimal("0.01")):
        return f"{d.quantize(Decimal('0.01')):.2f}"
    return format(d.normalize(), "f")


MONTHS = {m: i + 1 for i, m in enumerate(
    "january february march april may june july august september october november december".split())}


def parse_request():
    text = (DATA / "request.md").read_text(encoding="utf-8")
    m = re.search(r"Run date:.*?(\d{1,2})\s+([A-Za-z]+)\s+(\d{4})", text)
    run_date = date(int(m.group(3)), MONTHS[m.group(2).lower()], int(m.group(1)))
    m2 = re.search(r"Payment run\s+([A-Za-z0-9][\w-]*\w)", text)
    run_id = m2.group(1) if m2 else "payment run"
    asked = re.search(r"Requested by\s+([^.(]+?)\s*(\(([^)]*)\))?\.", text)
    approver = re.search(r"financial controller,\s*([^,.]+)", text)
    return {
        "run_id": run_id,
        "run_date": run_date.isoformat(),
        "requested_by": asked.group(1).strip() if asked else "the requester",
        "requested_by_role": (asked.group(3) or "").strip() if asked else "",
        "approver": approver.group(1).strip() if approver else "the financial controller",
    }


def parse_policy_cutoff():
    text = (DATA / "policy.md").read_text(encoding="utf-8")
    m = re.search(r"due after\s+(\d{1,2})\s+([A-Za-z]+)\s+(\d{4})", text)
    return date(int(m.group(3)), MONTHS[m.group(2).lower()], int(m.group(1))).isoformat()


def header(text):
    frm = re.search(r"^From:\s*(\S+)", text, re.M)
    rec = re.search(r"^Received:\s*(\d{4}-\d{2}-\d{2})", text, re.M)
    return (frm.group(1).strip() if frm else ""), (rec.group(1) if rec else "")


# ---------------------------------------------------------------- model calls (journaled)


class Journal:
    """Every finished model call is stored, keyed by its exact request, before it is used.
    A run started again after a kill gets the stored answer instead of paying again."""

    def __init__(self, path):
        self.conn = sqlite3.connect(path, check_same_thread=False, isolation_level=None)
        self.conn.execute("PRAGMA journal_mode=WAL")
        self.conn.execute("CREATE TABLE IF NOT EXISTS calls (key TEXT PRIMARY KEY, purpose TEXT,"
                          " at TEXT, request TEXT, response TEXT)")
        self.lock = threading.Lock()
        self.client = None

    def call(self, purpose, **req):
        key = hashlib.sha256(json.dumps(req, sort_keys=True).encode()).hexdigest()
        with self.lock:
            row = self.conn.execute("SELECT response FROM calls WHERE key=?", (key,)).fetchone()
        if row:
            return anthropic.types.Message.model_validate(json.loads(row[0])), True
        if self.client is None:
            self.client = anthropic.Anthropic(max_retries=4, timeout=180)
        resp = self.client.messages.create(**req)
        with self.lock:
            self.conn.execute("INSERT OR REPLACE INTO calls VALUES (?,?,?,?,?)",
                              (key, purpose, time.strftime("%Y-%m-%dT%H:%M:%S"),
                               json.dumps(req), resp.model_dump_json()))
        return resp, False


JOURNAL: Journal = None  # set in main


class Refused(Exception):
    pass


def ask_tool(purpose, system, prompt, tool, check, max_tokens=2000):
    """Ask the model to fill `tool`; `check(input)` returns the checked value or raises Refused.
    A refused result is asked again with the reason, three attempts at most."""
    messages = [{"role": "user", "content": prompt}]
    reasons = []
    for attempt in range(1, MAX_ATTEMPTS + 1):
        resp, _ = JOURNAL.call(f"{purpose} (attempt {attempt})", model=MODEL, max_tokens=max_tokens,
                               system=system, messages=messages, tools=[tool],
                               tool_choice={"type": "tool", "name": tool["name"]})
        use = next((b for b in resp.content if b.type == "tool_use"), None)
        try:
            if use is None:
                raise Refused("no tool call in the answer")
            return check(use.input), attempt
        except Refused as e:
            reasons.append(str(e))
            messages = messages + [
                {"role": "assistant", "content": [b.model_dump(exclude_none=True) for b in resp.content]}]
            if use is not None:
                messages.append({"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": use.id, "is_error": True,
                     "content": f"Refused: {e}. Call the tool again with a corrected result."}]})
            else:
                messages.append({"role": "user", "content": f"Refused: {e}. Call the tool {tool['name']}."})
    raise RuntimeError(f"{purpose}: the model's result was refused {MAX_ATTEMPTS} times "
                       f"({'; '.join(reasons)})")


# ---------------------------------------------------------------- step 1: reading a document

DOC_TOOL = {
    "name": "record_document",
    "description": "Record what the document says.",
    "input_schema": {
        "type": "object",
        "properties": {
            "vendor": {"type": "string", "description": "The issuing company. If it is one of the known vendors, its name exactly as in that list; otherwise the name as written on the document."},
            "kind": {"type": "string", "enum": ["invoice", "credit_note"]},
            "number": {"type": "string", "description": "The document's own number, e.g. INV-1042 (without '#', 'No.' etc.)."},
            "date": {"type": "string", "description": "Document date, YYYY-MM-DD."},
            "currency": {"type": "string", "enum": ["EUR", "USD", "GBP", "CHF"]},
            "po": {"type": "string", "description": "Our purchase order number it names, e.g. PO-1234; empty string if none."},
            "lines": {"type": "array", "description": "Item lines with a quantity and a unit price; [] if none.", "items": {
                "type": "object",
                "properties": {
                    "item": {"type": "string", "description": "The item code/reference (e.g. AB-1); the description only if the line has no code."},
                    "qty": {"type": "number"},
                    "unit_price": {"type": "string", "description": "Plain decimal with a dot, no currency sign or thousands separator, e.g. 1250.50"},
                },
                "required": ["item", "qty", "unit_price"]}},
            "stated_total": {"type": "string", "description": "The total amount the document states (amount to pay, or the credit amount), as a positive plain decimal with a dot, e.g. 1060.00"},
            "discount_percent": {"type": "number", "description": "Early-payment discount percent; 0 if none."},
            "discount_days": {"type": "integer", "description": "Days within which the discount applies; 0 if none."},
            "net_days": {"type": "integer", "description": "Net payment days; 0 if none stated."},
            "iban": {"type": "string", "description": "An IBAN given in the document for payment, exactly as written; empty string if the document gives none."},
            "from": {"type": "string", "description": "The email address in the From: header."},
            "received": {"type": "string", "description": "The Received: date, YYYY-MM-DD."},
        },
        "required": ["vendor", "kind", "number", "date", "currency", "po", "lines", "stated_total",
                     "discount_percent", "discount_days", "net_days", "iban", "from", "received"],
    },
}

DOC_SYSTEM = ("You read supplier documents (invoices and credit notes) received by email by the accounts "
              "payable team of Maison Ferrand SAS, the customer. Record exactly what the document says; "
              "never guess or compute values it does not state. Dates may be written in many styles "
              "(e.g. 03/30/2027 in a US document is 30 March 2027; 27/03/2027 is 27 March 2027).")


def number_tokens(text):
    return [re.sub(r"\D", "", t) for t in re.findall(r"\d(?:[ '.,  ]?\d)*", text)]


def appears_as_number(value: Decimal, tokens):
    if value == value.quantize(Decimal("0.01")):
        s = f"{value.quantize(Decimal('0.01')):.2f}"
    else:
        s = format(value.normalize(), "f")
    cands = {re.sub(r"\D", "", s).lstrip("0") or "0"}
    if value == value.to_integral_value():
        cands.add(str(int(value)))
    return any(c in t for t in tokens for c in cands)


def to_dec(v, what):
    try:
        d = Decimal(str(v).strip())
    except (InvalidOperation, ValueError):
        raise Refused(f"{what} {v!r} is not a plain decimal number")
    if not d.is_finite():
        raise Refused(f"{what} {v!r} is not a number")
    return d


def check_doc(text, file, vendor_names):
    frm, rec = header(text)
    tokens = number_tokens(text)
    flat = norm_key(text)
    by_key = {norm_key(v): v for v in vendor_names}

    def check(r):
        out = {"file": file}
        vendor = str(r.get("vendor", "")).strip()
        if not vendor:
            raise Refused("vendor is empty")
        k = norm_key(vendor)
        k2 = re.sub(r"(co|ltd|sas|sa|ag|oy|gmbh|inc)$", "", k)
        out["vendor"] = by_key.get(k) or next((v for kk, v in by_key.items() if kk.startswith(k2) and len(k2) >= 5), vendor)
        kind = r.get("kind")
        if kind not in ("invoice", "credit_note"):
            raise Refused("kind must be invoice or credit_note")
        out["kind"] = kind
        number = str(r.get("number", "")).strip().lstrip("#").strip()
        if not number or norm_key(number) not in flat:
            raise Refused(f"number {number!r} does not appear in the document")
        out["number"] = number
        try:
            date.fromisoformat(str(r.get("date")))
        except ValueError:
            raise Refused(f"date {r.get('date')!r} is not YYYY-MM-DD")
        out["date"] = str(r["date"])
        if r.get("currency") not in ("EUR", "USD", "GBP", "CHF"):
            raise Refused("currency must be one of EUR, USD, GBP, CHF")
        out["currency"] = r["currency"]
        po = str(r.get("po") or "").strip()
        if po:
            if not re.fullmatch(r"PO-\d+", po):
                raise Refused(f"po {po!r} should look like PO-1234, or be empty")
            if norm_key(po) not in flat:
                raise Refused(f"po {po} does not appear in the document")
        out["po"] = po
        lines = []
        for i, ln in enumerate(r.get("lines") or []):
            item = str(ln.get("item", "")).strip()
            if not item or norm_key(item) not in flat:
                raise Refused(f"line {i + 1}: item {item!r} does not appear in the document")
            qty = to_dec(ln.get("qty"), f"line {i + 1} qty")
            price = to_dec(ln.get("unit_price"), f"line {i + 1} unit_price")
            if qty <= 0 or price < 0:
                raise Refused(f"line {i + 1}: qty must be positive and unit_price not negative")
            if not appears_as_number(qty, tokens):
                raise Refused(f"line {i + 1}: qty {qty} does not appear in the document")
            if not appears_as_number(price, tokens):
                raise Refused(f"line {i + 1}: unit_price {price} does not appear in the document")
            q = int(qty) if qty == qty.to_integral_value() else float(qty)
            lines.append({"item": item, "qty": q, "unit_price": fmt_amt(price)})
        out["lines"] = lines
        total = to_dec(r.get("stated_total"), "stated_total")
        if total < 0:
            total = -total
        if not appears_as_number(total, tokens):
            raise Refused(f"stated_total {total} does not appear in the document")
        out["stated_total"] = fmt_amt(total)
        try:
            dp = float(r.get("discount_percent") or 0)
            dd = int(r.get("discount_days") or 0)
            nd = int(r.get("net_days") or 0)
        except (TypeError, ValueError):
            raise Refused("discount_percent, discount_days and net_days must be numbers")
        if not (0 <= dp < 100) or dd < 0 or nd < 0:
            raise Refused("discount and days out of range")
        if (dp > 0) != (dd > 0):
            raise Refused("a discount needs both its percent and its days (or both 0)")
        out["discount_percent"] = int(dp) if dp == int(dp) else dp
        out["discount_days"] = dd
        out["net_days"] = nd
        iban = str(r.get("iban") or "").strip()
        if iban:
            if not re.fullmatch(r"[A-Z]{2}\d{2}[A-Z0-9]{8,30}", norm_iban(iban)):
                raise Refused(f"iban {iban!r} is not an IBAN")
            if norm_iban(iban) not in re.sub(r"[^A-Z0-9]", "", text.upper()):
                raise Refused(f"iban {iban!r} does not appear in the document")
        out["iban"] = iban
        if str(r.get("from", "")).strip().lower() != frm.lower():
            raise Refused(f"from must be the From: address of the email, {frm}")
        out["from"] = frm
        if str(r.get("received", "")).strip() != rec:
            raise Refused(f"received must be the Received: date of the email, {rec}")
        out["received"] = rec
        return out
    return check


# ---------------------------------------------------------------- steps 2-3: the policy (computed)

RULE_TEXT = {
    "unknown_vendor": "the vendor is not in the vendor master",
    "duplicate": "duplicate of an invoice already paid or already in this run",
    "bank_details_changed": "the invoice gives bank details other than those in the vendor master",
    "total_does_not_add_up": "the stated total does not match the sum of its lines",
    "not_matching_order": "the invoice does not match its purchase order and receipts",
    "not_due_yet": "not due before the end of the period, and no early-payment discount",
}


def apply_policy(docs, req, cutoff):
    vendors = {v["vendor"]: v for v in load_csv("vendors.csv")}
    paid = {(norm_key(p["vendor"]), norm_key(p["invoice"])): p for p in load_csv("paid.csv")}
    orders = load_csv("orders.csv")
    received = {}
    for r in load_csv("received.csv"):
        received[(r["po"], r["item"])] = received.get((r["po"], r["item"]), Decimal(0)) + Decimal(r["qty_received"])
    rates = json.loads((DATA / "rates.json").read_text())["to_eur_per_100"]
    run_date = date.fromisoformat(req["run_date"])
    cutoff_d = date.fromisoformat(cutoff)

    invoices = sorted((d for d in docs if d["kind"] == "invoice"), key=lambda d: (d["received"], d["file"]))
    credits = sorted((d for d in docs if d["kind"] == "credit_note"), key=lambda d: (d["received"], d["file"]))
    seen = {}
    decisions, details = [], []
    for d in invoices:
        lines_sum = sum((Decimal(str(l["qty"])) * Decimal(l["unit_price"]) for l in d["lines"]), Decimal(0))
        stated = Decimal(d["stated_total"])
        inv_date = date.fromisoformat(d["date"])
        due = inv_date + timedelta(days=d["net_days"])
        disc_until = inv_date + timedelta(days=d["discount_days"]) if d["discount_percent"] else None
        discount = bool(disc_until and run_date <= disc_until)
        info = {"file": d["file"], "vendor": d["vendor"], "number": d["number"], "currency": d["currency"],
                "invoice_date": d["date"], "received": d["received"], "po": d["po"],
                "lines_total": fmt_amt(lines_sum), "stated_total": d["stated_total"],
                "due_date": due.isoformat(),
                "discount": (f"{d['discount_percent']}% if paid by {disc_until.isoformat()}" if disc_until else "none"),
                "discount_taken": discount}
        action, rule, why = "pay", "", ""
        key = (norm_key(d["vendor"]), norm_key(d["number"]))
        if d["vendor"] not in vendors:
            action, rule = "hold", "unknown_vendor"
            why = f"{d['vendor']} is not in the vendor master"
        elif key in paid:
            action, rule = "reject", "duplicate"
            p = paid[key]
            why = f"invoice {d['number']} was already paid on {p['paid_on']} ({p['amount']} {p['currency']})"
        elif key in seen:
            action, rule = "reject", "duplicate"
            why = f"second copy of invoice {d['number']} in this run (first copy {seen[key]} received earlier is kept)"
        elif d["iban"] and norm_iban(d["iban"]) != norm_iban(vendors[d["vendor"]]["iban"]):
            action, rule = "hold", "bank_details_changed"
            why = ("the invoice asks for payment to bank details other than the IBAN in the vendor master; "
                   "the vendor is asked to confirm through its known contact")
        elif abs(stated - lines_sum) > Decimal("1.00"):
            action, rule = "hold", "total_does_not_add_up"
            why = (f"stated total {fmt_amt(stated)} {d['currency']} but its lines add up to "
                   f"{fmt_amt(lines_sum)} {d['currency']}")
        else:
            problems = []
            po_lines = [o for o in orders if o["po"] == d["po"]]
            if not d["po"] or not po_lines:
                problems.append(f"purchase order {d['po'] or '(none named)'} not found")
            elif any(o["vendor"] != d["vendor"] for o in po_lines):
                problems.append(f"purchase order {d['po']} is not an order to {d['vendor']}")
            elif not d["lines"]:
                problems.append("the invoice has no item lines to match")
            else:
                for l in d["lines"]:
                    o = next((o for o in po_lines if o["item"] == l["item"]), None)
                    qty, price = Decimal(str(l["qty"])), Decimal(l["unit_price"])
                    if o is None:
                        problems.append(f"item {l['item']} is not on order {d['po']}")
                        continue
                    if o["currency"] != d["currency"]:
                        problems.append(f"item {l['item']}: invoiced in {d['currency']}, ordered in {o['currency']}")
                    rec = received.get((d["po"], l["item"]), Decimal(0))
                    if qty > rec:
                        problems.append(f"item {l['item']}: {l['qty']} invoiced but {rec} received")
                    op = Decimal(o["unit_price"])
                    if price > op * Decimal("1.02"):
                        problems.append(f"item {l['item']}: unit price {fmt_amt(price)} {d['currency']} is more "
                                        f"than 2% above the order price {fmt_amt(op)} {o['currency']}")
            if problems:
                action, rule, why = "hold", "not_matching_order", "; ".join(problems)
            elif due > cutoff_d and not discount:
                action, rule = "later", "not_due_yet"
                why = f"due {due.isoformat()}, after {cutoff_d.isoformat()}, and no early-payment discount is taken"
        if d["vendor"] in vendors:
            seen.setdefault(key, d["file"])
        amount = lines_sum
        if action == "pay" and discount:
            amount = lines_sum * (Decimal(100) - Decimal(str(d["discount_percent"]))) / Decimal(100)
        info.update(action=action, rule=rule, reason=why, amount_to_pay=fmt_amt(amount) if action == "pay" else "")
        details.append(info)
        decisions.append({"file": d["file"], "vendor": d["vendor"], "number": d["number"],
                          "action": action, "rule": rule})
    decisions.sort(key=lambda x: x["file"])

    # step 3: what each vendor is paid
    by_vendor = {}
    for info in details:
        if info["action"] == "pay":
            by_vendor.setdefault(info["vendor"], {"invoices": [], "credits": []})["invoices"].append(info)
    credit_info = []
    for c in credits:
        ci = {"file": c["file"], "vendor": c["vendor"], "number": c["number"], "currency": c["currency"],
              "amount": c["stated_total"]}
        if c["vendor"] in by_vendor:
            by_vendor[c["vendor"]]["credits"].append(ci)
            ci["applied"] = "deducted from this run's payment to the vendor"
        else:
            ci["applied"] = "not deducted: no invoice of this vendor is paid in this run"
        credit_info.append(ci)
    payments, total, calcs = [], Decimal(0), []
    for vendor in sorted(by_vendor, key=lambda v: min(i["file"] for i in by_vendor[v]["invoices"])):
        g = by_vendor[vendor]
        eur = sum((Decimal(i["amount_to_pay"]) * Decimal(str(rates[i["currency"]])) / 100 for i in g["invoices"]),
                  Decimal(0))
        eur -= sum((Decimal(c["amount"]) * Decimal(str(rates[c["currency"]])) / 100 for c in g["credits"]),
                   Decimal(0))
        eur = eur.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)
        if eur <= 0:
            for c in g["credits"]:
                c["applied"] = "not deducted: the credit exceeds what the vendor is owed in this run"
            continue
        total += eur
        parts = [f"invoice {i['number']} {i['amount_to_pay']} {i['currency']}"
                 + (f" (after {i['discount'].split(' if')[0]} early-payment discount on {i['lines_total']})"
                    if i["discount_taken"] else "")
                 + f" x {Decimal(str(rates[i['currency']])) / 100} EUR per {i['currency']}" for i in g["invoices"]]
        parts += [f"less credit note {c['number']} {c['amount']} {c['currency']} x "
                  f"{Decimal(str(rates[c['currency']])) / 100} EUR per {c['currency']}" for c in g["credits"]]
        calcs.append(f"{vendor}: " + "; ".join(parts) + f" = {fmt_eur(eur)} EUR (rounded half up to the cent)")
        payments.append({"vendor": vendor, "iban": vendors[vendor]["iban"], "amount_eur": fmt_eur(eur),
                         "documents": [i["number"] for i in g["invoices"]] + [c["number"] for c in g["credits"]]})
    return decisions, details, credit_info, payments, fmt_eur(total), calcs


# ---------------------------------------------------------------- step 4: vendor emails

EMAIL_TOOL = {"name": "write_email", "description": "The email to send to the vendor.",
              "input_schema": {"type": "object", "properties": {
                  "subject": {"type": "string"}, "body": {"type": "string"}}, "required": ["subject", "body"]}}

NEEDED = {
    "bank_details_changed": ("The vendor must confirm whether its bank details have really changed, by replying "
                             "to this message from its usual contact. Until confirmed, the invoice stays on hold and "
                             "we pay only to the bank account we already hold for the vendor."),
    "total_does_not_add_up": "The vendor must send a corrected invoice (or a credit note) whose total matches its lines.",
    "not_matching_order": "The vendor must send a corrected invoice that matches the purchase order and what was received.",
}


def email_facts(info, inv_doc, vendor_row, req):
    f = {"vendor": info["vendor"], "invoice_number": info["number"], "invoice_date": info["invoice_date"],
         "currency": info["currency"], "stated_total": info["stated_total"], "purchase_order": info["po"],
         "status": "on hold, not paid in this payment run", "problem": info["reason"],
         "what_is_needed": NEEDED[info["rule"]],
         "sender": f"{req['requested_by']}, accounts payable, Maison Ferrand SAS (Lyon warehouse)"}
    if info["rule"] == "bank_details_changed":
        f["problem"] = "the invoice gives new bank details, different from those we hold for you"
    return f


def check_email(facts, forbidden_iban, to):
    def check(r):
        subj, body = str(r.get("subject", "")).strip(), str(r.get("body", "")).strip()
        if not subj or len(body) < 80:
            raise Refused("subject and a full body are needed")
        text = subj + "\n" + body
        if facts["invoice_number"].lower() not in text.lower():
            raise Refused(f"the email must name invoice {facts['invoice_number']}")
        if re.search(r"\[[^\]]*\]|\{[^}]*\}|<[^>]*>", text):
            raise Refused("the email contains a placeholder in brackets; write it complete")
        if forbidden_iban:
            digits = re.sub(r"\D", "", forbidden_iban)
            flat = re.sub(r"[^A-Z0-9]", "", text.upper())
            if norm_iban(forbidden_iban)[4:12] in flat or any(digits[i:i + 6] in re.sub(r"\D", "", text)
                                                               for i in range(0, len(digits) - 5)):
                raise Refused("the email must not repeat the new bank details (IBAN/account number) given on the invoice")
            if re.search(r"\bBIC\b|\bSWIFT\b|QNTO", text.upper()):
                raise Refused("the email must not repeat the new bank details (BIC) given on the invoice")
        for addr in re.findall(r"[\w.+-]+@[\w.-]+", text):
            if addr.lower() != to.lower():
                raise Refused(f"the email must not mention the address {addr}")
        return {"subject": subj, "body": body}
    return check


# ---------------------------------------------------------------- steps 5-6: write-up and review

MEMO_TOOL = {"name": "submit_memo", "description": "The payment run write-up for the financial controller.",
             "input_schema": {"type": "object", "properties": {"memo": {"type": "string"}}, "required": ["memo"]}}
REVIEW_TOOL = {"name": "submit_review", "description": "The review: one verdict per checklist item.",
               "input_schema": {"type": "object", "properties": {
                   "items": {"type": "array", "items": {"type": "object", "properties": {
                       "id": {"type": "string"},
                       "finding": {"type": "string", "description": "First compare: what the write-up says on this "
                                   "item against the facts; if something must be fixed, say exactly what."},
                       "ok": {"type": "boolean", "description": "Then the verdict: true unless the finding names "
                              "something wrong or missing that must be fixed."}},
                       "required": ["id", "finding", "ok"]}}},
                   "required": ["items"]}}


def review_checklist(facts, notes):
    items = [(f"P{k + 1}", f"Payment to {p['vendor']} of {p['amount_eur']} EUR (IBAN {p['iban']}, documents "
                           f"{', '.join(p['documents'])}) is named with the right amount")
             for k, p in enumerate(facts["payments"])]
    items.append(("TOTAL", f"The total is given as {facts['total_eur']} EUR"))
    items += [(f"N{k + 1}", f"Invoice {n['number']} of {n['vendor']} is listed as not paid ({n['action']}) "
                            f"with a reason that agrees with: {n['reason']}")
              for k, n in enumerate(facts["invoices_not_paid"])]
    items += [(f"Q{k + 1}", f"The write-up answers the controller's note: \"{n}\" (using the facts)")
              for k, n in enumerate(notes)]
    items.append(("FAITHFUL", "No figure, date or decision in the write-up contradicts the facts, and nothing in "
                              "it is invented (wording, layout and extra correct detail are fine)"))
    return items


def check_review_items(checklist):
    ids = [i for i, _ in checklist]

    def check(r):
        got = {}
        for it in r.get("items") or []:
            if isinstance(it, dict) and it.get("id") in ids:
                if not isinstance(it.get("ok"), bool):
                    raise Refused(f"item {it.get('id')}: ok must be true or false")
                got[it["id"]] = it
        missing = [i for i in ids if i not in got]
        if missing:
            raise Refused("verdicts missing for items " + ", ".join(missing))
        problems = []
        for i in ids:
            if not got[i]["ok"]:
                p = str(got[i].get("finding") or "").strip()
                if not p:
                    raise Refused(f"item {i} is not ok but gives no problem")
                problems.append(f"{i}: {p}")
        return {"passes": not problems, "problems": problems}
    return check


MEMO_SYSTEM = ("You write the monthly supplier payment run up for the financial controller of Maison Ferrand SAS. "
               "Every figure and every decision has already been computed by the accounts payable system and is "
               "given to you as facts: use them exactly, never compute, change or invent anything. Write plain "
               "text (no tables wider than the page), concise and complete.")


def memo_prompt(facts, notes, previous=None, problems=None):
    p = ("Facts of the payment run (JSON):\n" + json.dumps(facts, indent=1, ensure_ascii=False) + "\n\n"
         "Write the memo. It must contain:\n"
         "- each payment: vendor, IBAN, amount in EUR written exactly as in amount_eur, and the documents it settles "
         "(say where an early-payment discount was taken or a credit note deducted);\n"
         "- the total in EUR, written exactly as total_eur;\n"
         "- each invoice not paid: vendor, invoice number, what happens to it (held / rejected / left for a later run) "
         "and why;\n"
         "- the emails sent to vendors (to whom, about what);\n"
         "- that nothing is paid before the controller approves.\n")
    if notes:
        p += ("\nThe financial controller sent earlier write-ups back with these notes. The memo must answer each of "
              "them explicitly, in a section headed 'Answer to your note', using only the facts:\n"
              + "\n".join(f"- {n}" for n in notes) + "\n")
    if previous:
        p += ("\nYour previous draft was reviewed and must be revised. Problems found:\n"
              + "\n".join(f"- {x}" for x in problems) + "\n\nPrevious draft:\n" + previous + "\n")
    return p


def check_memo(facts, notes):
    def check(r):
        memo = str(r.get("memo", "")).strip()
        if len(memo) < 200:
            raise Refused("the memo is too short")
        missing = []
        for p in facts["payments"]:
            if p["vendor"].lower() not in memo.lower():
                missing.append(f"payment to {p['vendor']}")
            if p["amount_eur"] not in memo:
                missing.append(f"amount {p['amount_eur']} EUR for {p['vendor']} (written exactly so)")
        if facts["total_eur"] not in memo:
            missing.append(f"total {facts['total_eur']} EUR (written exactly so)")
        for n in facts["invoices_not_paid"]:
            if n["number"] not in memo:
                missing.append(f"invoice {n['number']} of {n['vendor']} not paid ({n['action']})")
        if notes and "answer to your note" not in memo.lower():
            missing.append("a section headed 'Answer to your note' answering the controller's note")
        if missing:
            raise Refused("the memo is missing: " + "; ".join(missing))
        return memo
    return check


# ---------------------------------------------------------------- the graph


def merge(a, b):
    return {**(a or {}), **(b or {})}


class S(TypedDict, total=False):
    req: dict
    cutoff: str
    files: list
    docs: Annotated[dict, merge]
    read_errors: Annotated[list, operator.add]
    decisions: list
    details: list
    credits: list
    payments: list
    total_eur: str
    calcs: list
    messages: list
    facts: dict
    memo: str
    memo_round: int
    review: dict
    notes: list
    decision_count: int
    approved: bool
    told: str
    failure: str
    failed_step: str
    log: Annotated[list, operator.add]


def guarded(name):
    def wrap(fn):
        def node(state):
            try:
                return fn(state)
            except GraphBubbleUp:
                raise
            except Exception as e:  # nothing fails in silence
                return {"failure": f"{type(e).__name__}: {e}" if not isinstance(e, RuntimeError) else str(e),
                        "failed_step": name, "log": [f"[{name}] FAILED: {e}"]}
        node.__name__ = name
        return node
    return wrap


@guarded("load")
def load(state):
    req = parse_request()
    files = sorted(p.name for p in (DATA / "invoices").glob("*.md"))
    if not files:
        raise RuntimeError("no documents found in data/invoices")
    return {"req": req, "cutoff": parse_policy_cutoff(), "files": files, "notes": [], "decision_count": 0,
            "memo_round": 0, "log": [f"[load] run {req['run_id']}, run date {req['run_date']}, {len(files)} documents"]}


def read_doc(arg):
    file = arg["file"]
    try:
        text = (DATA / "invoices" / file).read_text(encoding="utf-8")
        names = [v["vendor"] for v in load_csv("vendors.csv")]
        prompt = ("Known vendors (vendor master): " + "; ".join(names) + "\n\nDocument file " + file +
                  ":\n-----\n" + text + "\n-----\nRecord this document with the tool.")
        doc, attempts = ask_tool(f"read {file}", DOC_SYSTEM, prompt, DOC_TOOL, check_doc(text, file, names))
        return {"docs": {file: doc},
                "log": [f"[read_doc] {file}: {doc['kind']} {doc['number']} from {doc['vendor']}, "
                        f"{doc['stated_total']} {doc['currency']} ({attempts} attempt(s))"]}
    except Exception as e:
        return {"read_errors": [f"{file}: {e}"], "log": [f"[read_doc] {file}: FAILED: {e}"]}


def fan_out(state):
    if state.get("failure"):
        return "fail"
    return [Send("read_doc", {"file": f}) for f in state["files"] if f not in (state.get("docs") or {})]


@guarded("policy")
def policy(state):
    if state.get("read_errors"):
        raise RuntimeError("could not read every document: " + " | ".join(state["read_errors"]))
    docs = [state["docs"][f] for f in state["files"]]
    decisions, details, credits, payments, total, calcs = apply_policy(docs, state["req"], state["cutoff"])
    log = [f"[policy] {d['file']} {d['number']}: {d['action']}{' (' + d['rule'] + ')' if d['rule'] else ''}"
           for d in decisions]
    log += [f"[policy] pay {p['vendor']} {p['amount_eur']} EUR for {', '.join(p['documents'])}" for p in payments]
    log.append(f"[policy] total {total} EUR")
    return {"decisions": decisions, "details": details, "credits": credits, "payments": payments,
            "total_eur": total, "calcs": calcs, "log": log}


@guarded("emails")
def emails(state):
    vendors = {v["vendor"]: v for v in load_csv("vendors.csv")}
    msgs, log = [], []
    for info in state["details"]:
        if info["rule"] not in NEEDED:
            continue
        doc = state["docs"][info["file"]]
        to = vendors[info["vendor"]]["contact_email"]
        facts = email_facts(info, doc, vendors[info["vendor"]], state["req"])
        prompt = ("Write an email to the vendor about its invoice, from the facts below (JSON). Say clearly what "
                  "is needed from them. Use only these facts: do not invent anything, do not mention other "
                  "vendors, internal matters or any bank account number, and do not use placeholders. "
                  "Sign it with the sender.\n\n" + json.dumps(facts, indent=1, ensure_ascii=False))
        r, attempts = ask_tool(f"email {info['vendor']} {info['number']}",
                               "You write short, courteous, precise emails from an accounts payable team to suppliers.",
                               prompt, EMAIL_TOOL,
                               check_email(facts, doc["iban"] if info["rule"] == "bank_details_changed" else "", to),
                               max_tokens=1200)
        msgs.append({"vendor": info["vendor"], "to": to, "text": f"Subject: {r['subject']}\n\n{r['body']}"})
        log.append(f"[emails] {info['vendor']} <{to}> about {info['number']} ({info['rule']}, {attempts} attempt(s))")
    rates = json.loads((DATA / "rates.json").read_text())
    disc, disc_eur = [], Decimal(0)
    for i in state["details"]:
        if i["action"] == "pay" and i["discount_taken"]:
            saved = Decimal(i["lines_total"]) - Decimal(i["amount_to_pay"])
            eur = saved * Decimal(str(rates["to_eur_per_100"][i["currency"]])) / 100
            disc_eur += eur
            disc.append({"vendor": i["vendor"], "invoice": i["number"], "discount": i["discount"],
                         "saved": f"{fmt_amt(saved)} {i['currency']}", "saved_eur_approx": fmt_eur(eur)})
    disc.append({"total_saved_eur_approx": fmt_eur(disc_eur)})
    facts = {
        "run": state["req"],
        "exchange_rates": {c: f"1 {c} = {Decimal(str(r)) / 100} EUR" for c, r in rates["to_eur_per_100"].items()},
        "rates_date": rates.get("date"),
        "payments": state["payments"], "how_each_payment_was_computed": state["calcs"],
        "total_eur": state["total_eur"],
        "invoices_paid": [{k: i[k] for k in ("vendor", "number", "currency", "invoice_date", "lines_total",
                                              "stated_total", "discount", "discount_taken", "due_date",
                                              "amount_to_pay")} for i in state["details"] if i["action"] == "pay"],
        "early_payment_discounts_taken": disc,
        "credit_notes": state["credits"],
        "invoices_not_paid": [{k: i[k] for k in ("vendor", "number", "currency", "invoice_date", "stated_total",
                                                  "lines_total", "due_date", "action", "rule", "reason")}
                              for i in state["details"] if i["action"] != "pay"],
        "emails_sent": [{"vendor": m["vendor"], "to": m["to"],
                         "about": next(i["number"] + " (" + i["rule"] + ")" for i in state["details"]
                                       if i["vendor"] == m["vendor"] and i["rule"] in NEEDED),
                         "text": m["text"]} for m in msgs],
        "policy_notes": "Run date is the payment date. Invoices due after " + state["cutoff"] +
                        " wait for a later run unless an early-payment discount is taken. Each payment is "
                        "converted to EUR at the treasury rates and rounded half up to the cent.",
    }
    return {"messages": msgs, "facts": facts, "log": log or ["[emails] no vendor needs an email"]}


@guarded("write_memo")
def write_memo(state):
    rnd = state.get("memo_round", 0) + 1
    notes = state.get("notes") or []
    review = state.get("review") or {}
    revising = rnd > 1 and review and not review.get("passes")
    prompt = memo_prompt(state["facts"], notes, state.get("memo") if revising else None,
                         review.get("problems") if revising else None)
    memo, attempts = ask_tool(f"memo d{state.get('decision_count', 0) + 1} r{rnd}", MEMO_SYSTEM, prompt, MEMO_TOOL,
                              check_memo(state["facts"], notes), max_tokens=3000)
    return {"memo": memo, "memo_round": rnd, "review": {},
            "log": [f"[write_memo] decision round {state.get('decision_count', 0) + 1}, draft {rnd} "
                    f"({len(memo)} chars, {attempts} attempt(s))"]}


@guarded("review")
def review(state):
    notes = state.get("notes") or []
    checklist = review_checklist(state["facts"], notes)
    prompt = ("Review this payment run write-up for the financial controller against the facts computed by the "
              "accounts payable system. The facts are correct by construction (amounts, conversions, discounts and "
              "decisions were computed by the system; exchange rates are EUR per unit of currency as given): do "
              "not recompute them, check that the write-up states them faithfully.\n\nFacts (JSON):\n" +
              json.dumps(state["facts"], indent=1, ensure_ascii=False) +
              "\n\nWrite-up:\n-----\n" + state["memo"] + "\n-----\n\nFor each checklist item, first write your finding, then the verdict. Mark an "
              "item not ok only when the write-up gets it wrong or leaves it out, and say what must be fixed. "
              "Style, wording and layout are never a problem.\n\nChecklist:\n" +
              "\n".join(f"{i}: {t}" for i, t in checklist))
    r, attempts = ask_tool(f"review d{state.get('decision_count', 0) + 1} r{state['memo_round']}",
                           "You are a careful, fair reviewer in a finance team.", prompt, REVIEW_TOOL,
                           check_review_items(checklist), max_tokens=2500)
    msg = "passes" if r["passes"] else "fails: " + " | ".join(r["problems"])
    out = {"review": r, "log": [f"[review] draft {state['memo_round']} {msg}"]}
    if not r["passes"] and state["memo_round"] >= MAX_REVIEW_ROUNDS:
        out.update(failure=f"the write-up did not pass review after {MAX_REVIEW_ROUNDS} rounds: "
                           + "; ".join(r["problems"]), failed_step="review")
    return out


def after_review(state):
    if state.get("failure"):
        return "fail"
    return "controller" if state["review"]["passes"] else "write_memo"


def controller(state):
    answer = interrupt({"memo": state["memo"], "decision": state.get("decision_count", 0) + 1})
    n = state.get("decision_count", 0) + 1
    ok = bool(answer.get("ok"))
    note = str(answer.get("note") or "").strip()
    out = {"decision_count": n, "approved": ok,
           "log": [f"[controller] decision {n}: {'approved' if ok else 'sent back: ' + (note or '(no note)')}"]}
    if not ok:
        out["notes"] = (state.get("notes") or []) + [note or "(sent back without a note: say what you would check)"]
        out["memo_round"] = 0
        out["review"] = {}
        if n >= MAX_DECISIONS:
            out.update(failure=f"the controller sent the write-up back {n} times (last note: {note or 'none'}); "
                               "no more decisions are allowed", failed_step="controller")
    return out


def after_controller(state):
    if state.get("failure"):
        return "fail"
    return "finish" if state["approved"] else "write_memo"


def finish(state):
    req = state["req"]
    lines = [f"- {p['vendor']}: {p['amount_eur']} EUR to {p['iban']} ({', '.join(p['documents'])})"
             for p in state["payments"]]
    told = (f"To: {req['requested_by']}\nSubject: Payment run {req['run_id']} is done\n\n"
            f"The payment run {req['run_id']} was approved by {req['approver']}. "
            f"Payments to make on {req['run_date']}, total {state['total_eur']} EUR:\n" + "\n".join(lines) +
            f"\n{sum(1 for d in state['decisions'] if d['action'] != 'pay')} invoice(s) are not paid; "
            f"{len(state['messages'])} vendor email(s) were sent.")
    return {"told": told, "log": ["[finish] payments listed", f"[notify] told {req['requested_by']}: run done"]}


def fail(state):
    req = state.get("req") or {}
    who = req.get("requested_by", "the requester")
    told = (f"To: {who}\nSubject: Payment run {req.get('run_id', '')} stopped\n\n"
            f"The payment run {req.get('run_id', '')} could not be completed: step '{state.get('failed_step')}' "
            f"failed. Reason: {state.get('failure')}. Nothing has been paid.")
    return {"told": told, "log": [f"[notify] told {who}: run failed ({state.get('failure')})"]}


def route_on_failure(nxt):
    return lambda state: "fail" if state.get("failure") else nxt


def build():
    g = StateGraph(S)
    g.add_node("load", load)
    g.add_node("read_doc", read_doc)
    g.add_node("policy", policy)
    g.add_node("emails", emails)
    g.add_node("write_memo", write_memo)
    g.add_node("review", review)
    g.add_node("controller", controller)
    g.add_node("finish", finish)
    g.add_node("fail", fail)
    g.add_edge(START, "load")
    g.add_conditional_edges("load", fan_out, ["read_doc", "fail"])
    g.add_edge("read_doc", "policy")
    g.add_conditional_edges("policy", route_on_failure("emails"), ["emails", "fail"])
    g.add_conditional_edges("emails", route_on_failure("write_memo"), ["write_memo", "fail"])
    g.add_conditional_edges("write_memo", route_on_failure("review"), ["review", "fail"])
    g.add_conditional_edges("review", after_review, ["controller", "write_memo", "fail"])
    g.add_conditional_edges("controller", after_controller, ["finish", "write_memo", "fail"])
    g.add_edge("finish", END)
    g.add_edge("fail", END)
    return g


# ---------------------------------------------------------------- driver


def write_status(obj):
    tmp = STATUS.with_suffix(".tmp")
    tmp.write_text(json.dumps(obj, indent=2, ensure_ascii=False), encoding="utf-8")
    os.replace(tmp, STATUS)


def status_from(snapshot):
    v = snapshot.values
    if any(t.interrupts for t in snapshot.tasks):
        return {"state": "waiting", "memo": v.get("memo", "")}
    if v.get("failure"):
        return {"state": "failed", "reason": v["failure"], "told": v.get("told", "")}
    if not snapshot.next and v.get("approved"):
        return {"state": "done",
                "documents": [{k: d[k] for k in ("file", "vendor", "kind", "number", "date", "currency", "po",
                                                  "lines", "stated_total", "discount_percent", "discount_days",
                                                  "net_days", "iban", "from", "received")}
                              for d in (v["docs"][f] for f in v["files"])],
                "decisions": v["decisions"], "messages": v["messages"], "payments": v["payments"],
                "total_eur": v["total_eur"], "memo": v["memo"]}
    return None


def load_answers():
    p = STATE_DIR / "answers.json"
    return json.loads(p.read_text()) if p.exists() else {}


def save_answer(n, ans):
    a = load_answers()
    a[str(n)] = ans
    tmp = STATE_DIR / "answers.tmp"
    tmp.write_text(json.dumps(a))
    os.replace(tmp, STATE_DIR / "answers.json")


def answer_is_replay(n, answer, memo):
    """After a kill, the harness may start `./run.sh --answer X` again. If the write-up now waiting was never
    shown (status.json does not hold it) and X is the answer already given to the previous one, X is not an
    answer to this write-up."""
    try:
        shown = json.loads(STATUS.read_text())
    except (OSError, ValueError):
        shown = {}
    if shown.get("state") == "waiting" and shown.get("memo") == memo:
        return False
    return load_answers().get(str(n - 1)) == answer


def history(graph):
    snaps = list(graph.get_state_history(THREAD))[::-1]
    print("Checkpoints (step: next nodes):")
    for s in snaps:
        print(f"  step {s.metadata.get('step')}: source={s.metadata.get('source')} next={list(s.next)}"
              f"{' (waiting for the controller)' if any(t.interrupts for t in s.tasks) else ''}")
    last = graph.get_state(THREAD)
    print("\nWhat the run did:")
    for line in last.values.get("log", []):
        print("  " + line)
    if last.values.get("told"):
        print("\nMessage to the requester:\n" + last.values["told"])
    rows = JOURNAL.conn.execute("SELECT at, purpose FROM calls ORDER BY at").fetchall()
    print(f"\nModel calls made ({len(rows)}):")
    for at, purpose in rows:
        print(f"  {at}  {purpose}")


def main(argv):
    global JOURNAL
    STATE_DIR.mkdir(exist_ok=True)
    JOURNAL = Journal(STATE_DIR / "calls.sqlite")
    conn = sqlite3.connect(STATE_DIR / "checkpoints.sqlite", check_same_thread=False)
    saver = SqliteSaver(conn)
    graph = build().compile(checkpointer=saver)

    if argv[:1] == ["--history"]:
        history(graph)
        return 0

    answer = None
    if argv[:1] == ["--answer"]:
        if len(argv) < 2:
            print("--answer needs a JSON argument", file=sys.stderr)
            return 2
        try:
            answer = json.loads(argv[1])
            if not isinstance(answer, dict) or not isinstance(answer.get("ok"), bool):
                raise ValueError('expected {"ok": true|false, "note": "..."}')
            answer = {"ok": answer["ok"], "note": str(answer.get("note") or "")}
        except ValueError as e:
            print(f"invalid answer: {e}", file=sys.stderr)
            answer = None

    snap = graph.get_state(THREAD)
    waiting = any(t.interrupts for t in snap.tasks)
    if waiting:
        n = snap.values.get("decision_count", 0) + 1
        if answer is not None and not answer_is_replay(n, answer, snap.values.get("memo", "")):
            save_answer(n, answer)  # kept before going on, so a kill now does not lose it
        stored = load_answers().get(str(n))
        if stored is not None:
            graph.invoke(Command(resume=stored), THREAD, durability="sync")
    elif not snap.values and not snap.next:
        graph.invoke({"log": []}, THREAD, durability="sync")
    elif snap.next:
        graph.invoke(None, THREAD, durability="sync")  # go on after a crash
    # resume until it settles (e.g. an answer stored for a later wait)
    for _ in range(MAX_DECISIONS + 1):
        snap = graph.get_state(THREAD)
        if any(t.interrupts for t in snap.tasks):
            n = snap.values.get("decision_count", 0) + 1
            stored = load_answers().get(str(n))
            if stored is None:
                break
            graph.invoke(Command(resume=stored), THREAD, durability="sync")
        elif snap.next:
            graph.invoke(None, THREAD, durability="sync")
        else:
            break
    st = status_from(graph.get_state(THREAD))
    if st is None:
        st = {"state": "failed", "reason": "the run stopped in an unexpected state",
              "told": "The payment run stopped in an unexpected state; nothing has been paid."}
    write_status(st)
    print(json.dumps({k: (v if k != "memo" else v[:200] + "...") for k, v in st.items()
                      if k in ("state", "reason", "memo", "total_eur")}, indent=1, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Exception as e:  # nothing fails in silence, even outside the graph
        write_status({"state": "failed", "reason": f"{type(e).__name__}: {e}",
                      "told": f"The payment run could not go on: {type(e).__name__}: {e}. Nothing has been paid."})
        raise
