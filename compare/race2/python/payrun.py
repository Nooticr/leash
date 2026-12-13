"""Supplier payment run, driven by a language model (Anthropic SDK, plain Python).

Design for restarts: every finished model call is stored in state/calls/<hash>.json
(atomically) before its result is used. Prompts are built deterministically from
the data and from earlier (stored) results, so a restarted run replays the same
chain and reads every finished call from disk instead of paying for it again.
The only other persisted inputs are the controller's answers (state/answers.json).
"""
import csv
import datetime as dt
import hashlib
import json
import os
import re
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from decimal import Decimal, ROUND_HALF_UP, InvalidOperation

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")
STATE = os.path.join(HERE, "state")
CALLS = os.path.join(STATE, "calls")
LOG = os.path.join(STATE, "log.jsonl")
ANSWERS = os.path.join(STATE, "answers.json")
SHOWN = os.path.join(STATE, "shown.json")
FINAL = os.path.join(STATE, "final.json")
OUTBOX = os.path.join(STATE, "outbox.jsonl")
STATUS = os.path.join(HERE, "status.json")
MODEL = "claude-haiku-5-5"
MAX_ATTEMPTS = 3
MAX_REVIEW_ROUNDS = 3
MAX_DECISIONS = 3

_log_lock = threading.Lock()
RUN_ID = dt.datetime.now().strftime("%Y%m%dT%H%M%S") + "-" + str(os.getpid())


class StepFailed(Exception):
    pass


class Refused(Exception):
    """A model result that failed its check; the reason is sent back to the model."""


# ---------------------------------------------------------------- persistence

def atomic_write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = f"{path}.tmp.{os.getpid()}.{threading.get_ident()}"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def read_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except FileNotFoundError:
        return default


def log(step, event, **info):
    rec = {"t": dt.datetime.now().isoformat(timespec="seconds"), "run": RUN_ID,
           "step": step, "event": event, **info}
    with _log_lock:
        os.makedirs(STATE, exist_ok=True)
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
            f.flush()
            os.fsync(f.fileno())


def write_status(obj):
    atomic_write(STATUS, json.dumps(obj, ensure_ascii=False, indent=2) + "\n")


# ---------------------------------------------------------------- model calls

_client = None
_client_lock = threading.Lock()


def client():
    global _client
    with _client_lock:
        if _client is None:
            import anthropic
            _client = anthropic.Anthropic(max_retries=4, timeout=180.0)
        return _client


def call_model(step, system, messages, max_tokens):
    """One model call, stored on disk once finished. Returns the reply text."""
    req = {"model": MODEL, "system": system, "messages": messages,
           "max_tokens": max_tokens}
    key = hashlib.sha256(json.dumps(req, sort_keys=True, ensure_ascii=False)
                         .encode()).hexdigest()[:32]
    path = os.path.join(CALLS, key + ".json")
    stored = read_json(path)
    if stored is not None:
        log(step, "model_call_reused", key=key)
        return stored["text"], stored["stop_reason"]
    t0 = time.time()
    try:
        resp = client().messages.create(**req)
    except Exception as e:  # network, budget, server errors after SDK retries
        log(step, "model_call_error", key=key, error=repr(e)[:500])
        raise StepFailed(f"{step}: the model could not be reached ({type(e).__name__}: {str(e)[:200]})")
    text = "".join(b.text for b in resp.content if getattr(b, "type", "") == "text")
    rec = {"step": step, "request": req, "text": text, "stop_reason": resp.stop_reason,
           "usage": {"input_tokens": resp.usage.input_tokens,
                     "output_tokens": resp.usage.output_tokens},
           "seconds": round(time.time() - t0, 2)}
    atomic_write(path, json.dumps(rec, ensure_ascii=False, indent=1))
    log(step, "model_call", key=key, stop_reason=resp.stop_reason, usage=rec["usage"])
    return text, resp.stop_reason


def checked_call(step, system, prompt, check, max_tokens=1500):
    """Ask, check the result, and on refusal ask again with the reason (3 attempts)."""
    messages = [{"role": "user", "content": prompt}]
    reasons = []
    for attempt in range(1, MAX_ATTEMPTS + 1):
        text, stop = call_model(step, system, messages, max_tokens)
        try:
            if stop == "refusal":
                raise Refused("the model declined to answer")
            if stop == "max_tokens":
                # cut off (the model thinks before answering): ask again with more room
                reasons.append("the answer was cut off")
                log(step, "result_refused", attempt=attempt, reason="cut off at max_tokens")
                max_tokens *= 2
                continue
            result = check(text)
            log(step, "result_accepted", attempt=attempt)
            return result
        except Refused as r:
            reason = str(r)
            reasons.append(reason)
            log(step, "result_refused", attempt=attempt, reason=reason)
            messages = messages + [
                {"role": "assistant", "content": text or "(empty)"},
                {"role": "user", "content": "Your answer was not accepted: " + reason +
                 "\nPlease answer again, in full, fixing this."}]
    raise StepFailed(f"{step}: no acceptable model result after {MAX_ATTEMPTS} attempts "
                     f"(last reason: {reasons[-1]})")


def parse_json_obj(text):
    t = text.strip()
    m = re.search(r"```(?:json)?\s*(.*?)```", t, re.S)
    if m:
        t = m.group(1).strip()
    if not t.startswith("{"):
        i, j = t.find("{"), t.rfind("}")
        if i < 0 or j < 0:
            raise Refused("the answer is not a JSON object")
        t = t[i:j + 1]
    try:
        obj = json.loads(t)
    except json.JSONDecodeError as e:
        raise Refused(f"the answer is not valid JSON ({e})")
    if not isinstance(obj, dict):
        raise Refused("the answer is not a JSON object")
    return obj


# ---------------------------------------------------------------- data

def D(x):
    try:
        return Decimal(str(x).strip())
    except (InvalidOperation, ValueError):
        raise ValueError(f"not a number: {x!r}")


def money(x):
    return Decimal(x).quantize(Decimal("0.01"), ROUND_HALF_UP)


def eur(x):
    return f"{money(x):,.2f}"


def plain(x):
    return f"{money(x):.2f}"


def norm_iban(s):
    return re.sub(r"[^A-Z0-9]", "", (s or "").upper())


MONTHS = {m: i + 1 for i, m in enumerate(
    ["january", "february", "march", "april", "may", "june", "july", "august",
     "september", "october", "november", "december"])}


def parse_long_date(s):
    m = re.search(r"(\d{1,2})\s+([A-Za-z]+)\s+(\d{4})", s)
    if not m or m.group(2).lower() not in MONTHS:
        return None
    return dt.date(int(m.group(3)), MONTHS[m.group(2).lower()], int(m.group(1)))


def load_data():
    def rd(name):
        with open(os.path.join(DATA, name), encoding="utf-8") as f:
            return f.read()

    def rcsv(name):
        with open(os.path.join(DATA, name), encoding="utf-8", newline="") as f:
            return list(csv.DictReader(f))

    request = rd("request.md")
    policy = rd("policy.md")
    m = re.search(r"Run date:([^\n]*)", request)
    run_date = parse_long_date(m.group(1)) if m else None
    if not run_date:
        raise StepFailed("request.md: the run date cannot be read")
    m = re.search(r"due after\s+(\d{1,2}\s+[A-Za-z]+\s+\d{4})", policy)
    cutoff = parse_long_date(m.group(1)) if m else None
    if not cutoff:
        raise StepFailed("policy.md: the due-date cut-off (rule 7) cannot be read")
    m = re.search(r"Requested by\s+([^(\n.]+)", request)
    requester = m.group(1).strip() if m else "the requester"
    m = re.search(r"financial controller,\s*([^,.\n]+)", request)
    controller = m.group(1).strip() if m else "the financial controller"
    m = re.search(r"Payment run\s+([A-Za-z0-9_-]+)", request)
    run_name = m.group(1) if m else "payment run"
    rates = json.loads(rd("rates.json"))["to_eur_per_100"]
    inv_dir = os.path.join(DATA, "invoices")
    docs = {}
    for fn in sorted(os.listdir(inv_dir)):
        if fn.endswith(".md"):
            with open(os.path.join(inv_dir, fn), encoding="utf-8") as f:
                docs[fn] = f.read()
    if not docs:
        raise StepFailed("data/invoices: no documents found")
    return {
        "request": request, "policy": policy, "run_date": run_date, "cutoff": cutoff,
        "requester": requester, "controller": controller, "run_name": run_name,
        "rates": {k: D(v) for k, v in rates.items()},
        "vendors": rcsv("vendors.csv"), "orders": rcsv("orders.csv"),
        "received": rcsv("received.csv"), "paid": rcsv("paid.csv"), "docs": docs,
    }


# ---------------------------------------------------------------- step 1: read documents

EXTRACT_SYSTEM = """You read one supplier document (an invoice or a credit note) that arrived by email, and return its data as one JSON object, nothing else.

Fields:
- "vendor": the company that issued the document, in normal capitalisation (e.g. "Acme Tools Ltd", not "ACME TOOLS LTD.").
- "kind": "invoice" or "credit_note".
- "number": the document number exactly as written (e.g. "INV-1042"); without a leading "#" or "No.".
- "date": the document date as YYYY-MM-DD. US senders write MM/DD/YYYY; European senders write DD/MM/YYYY or DD.MM.YYYY.
- "currency": ISO code: "EUR", "USD", "GBP" or "CHF".
- "po": the buyer's purchase order reference as written (e.g. "PO-3101"), or "" if none. An invoice number referred to by a credit note is not a purchase order.
- "lines": the document's priced lines, each {"item": the item code as written (e.g. "BX-40"; if a line has no code, its description), "qty": number, "unit_price": decimal string with a dot and no thousands separator (e.g. "1250.50")}. [] if the document has no table of priced lines.
- "stated_total": the total the document states as payable (for a credit note, the amount credited), as a positive decimal string with a dot and no thousands separator (e.g. "1060.00").
- "discount_percent": the early-payment discount in percent (e.g. 2 or 1.5), 0 if none.
- "discount_days": the number of days within which the discount applies, 0 if none.
- "net_days": the net payment term in days, 0 if none is stated.
- "iban": the IBAN given in the document for payment, copied exactly, or "" if the document gives none (e.g. "pay to the usual account" means "").

Report what the document says even if it looks wrong (e.g. a total that does not add up). Do not compute or correct anything."""


def digits(s):
    return re.sub(r"\D", "", s)


def appears_in(needle, text):
    return re.sub(r"\s+", " ", needle.strip()).lower() in re.sub(r"\s+", " ", text).lower()


def amount_in_text(value, text):
    """Weak check that an amount (Decimal) is written somewhere in the text."""
    want = digits(f"{value:.2f}")
    want_int = digits(f"{value:.0f}") if value == value.to_integral_value() else None
    for line in text.splitlines():
        for tok in re.findall(r"\d+(?:[ '’.,\u00a0\u202f]+\d+)*", line):
            groups = [g for g in re.split(r"[ '’.,\u00a0\u202f]+", tok) if g]
            for i in range(len(groups)):
                for j in range(i + 1, len(groups) + 1):
                    dtok = "".join(groups[i:j])
                    if dtok == want or (want_int and dtok in (want_int, want_int + "00")):
                        return True
    return False


def header(text, name):
    m = re.search(rf"^{name}:\s*(.+)$", text, re.M | re.I)
    return m.group(1).strip() if m else ""


def make_extract_check(fn, text, rates):
    received = header(text, "Received")
    sender = header(text, "From")

    def check(reply):
        o = parse_json_obj(reply)
        req = ["vendor", "kind", "number", "date", "currency", "po", "lines", "stated_total",
               "discount_percent", "discount_days", "net_days", "iban"]
        missing = [k for k in req if k not in o]
        if missing:
            raise Refused("missing fields: " + ", ".join(missing))
        problems = []
        vendor = str(o["vendor"]).strip()
        if not vendor:
            problems.append("vendor is empty")
        kind = o["kind"]
        if kind not in ("invoice", "credit_note"):
            problems.append('kind must be "invoice" or "credit_note"')
        number = str(o["number"]).strip().lstrip("#").strip()
        if not number or not appears_in(number, text):
            problems.append(f"number {number!r} is not written in the document")
        try:
            date = dt.date.fromisoformat(str(o["date"]))
        except ValueError:
            date = None
            problems.append("date is not YYYY-MM-DD")
        if date and received:
            try:
                rec = dt.date.fromisoformat(received)
                if date > rec or (rec - date).days > 180:
                    problems.append(f"date {date} is not plausible for a document received on {rec} "
                                    "(check the day/month order)")
            except ValueError:
                pass
        cur = str(o["currency"]).upper()
        if cur not in rates:
            problems.append(f"currency must be one of {sorted(rates)}")
        po = str(o["po"] or "").strip()
        if po and not appears_in(po, text):
            problems.append(f"po {po!r} is not written in the document")
        lines = o["lines"]
        clean_lines = []
        if not isinstance(lines, list):
            problems.append("lines must be a list")
            lines = []
        for i, ln in enumerate(lines, 1):
            if not isinstance(ln, dict) or not {"item", "qty", "unit_price"} <= set(ln):
                problems.append(f"line {i} must have item, qty, unit_price")
                continue
            item = str(ln["item"]).strip()
            if not item or not appears_in(item, text):
                problems.append(f"line {i}: item {item!r} is not written in the document")
            try:
                qty = D(ln["qty"])
                price = D(str(ln["unit_price"]).replace(",", ""))
                if qty <= 0 or price < 0:
                    raise ValueError
                if not amount_in_text(price, text):
                    problems.append(f"line {i}: unit price {price} is not written in the document")
            except ValueError:
                problems.append(f"line {i}: qty and unit_price must be positive numbers")
                continue
            clean_lines.append({"item": item, "qty": qty, "unit_price": price})
        try:
            total = D(str(o["stated_total"]).replace(",", "")).copy_abs()
            if not amount_in_text(total, text):
                problems.append(f"stated_total {total} is not written in the document")
        except ValueError:
            total = None
            problems.append("stated_total must be a number")
        try:
            dp = D(o["discount_percent"] or 0)
            dd = int(D(o["discount_days"] or 0))
            nd = int(D(o["net_days"] or 0))
            if not (0 <= dp < 100) or dd < 0 or nd < 0:
                raise ValueError
            if (dp > 0) != (dd > 0):
                problems.append("discount_percent and discount_days must both be set or both be 0")
        except (ValueError, TypeError):
            problems.append("discount_percent, discount_days, net_days must be non-negative numbers")
            dp, dd, nd = Decimal(0), 0, 0
        iban = str(o["iban"] or "").strip()
        if iban and norm_iban(iban) not in norm_iban(text):
            problems.append(f"iban {iban!r} is not written in the document")
        if iban and not re.fullmatch(r"[A-Z]{2}\d{2}[A-Z0-9]{8,30}", norm_iban(iban)):
            problems.append(f"iban {iban!r} is not an IBAN")
        if problems:
            raise Refused("; ".join(problems))
        return {"file": fn, "vendor": vendor, "kind": kind, "number": number,
                "date": date.isoformat(), "currency": cur, "po": po.upper(),
                "lines": clean_lines, "stated_total": total, "discount_percent": dp,
                "discount_days": dd, "net_days": nd, "iban": iban, "from": sender,
                "received": received}
    return check


def read_documents(data):
    log("1-read", "start", documents=len(data["docs"]))

    def one(fn):
        text = data["docs"][fn]
        r = checked_call(f"1-read:{fn}", EXTRACT_SYSTEM, f"Document file: {fn}\n\n{text}",
                         make_extract_check(fn, text, data["rates"]), max_tokens=1500)
        log("1-read", "document_read", file=fn, vendor=r["vendor"], kind=r["kind"],
            number=r["number"])
        return r

    with ThreadPoolExecutor(max_workers=3) as ex:
        futs = [ex.submit(one, fn) for fn in data["docs"]]
        errors, out = [], []
        for f in futs:
            try:
                out.append(f.result())
            except StepFailed as e:
                errors.append(str(e))
    if errors:
        raise StepFailed("reading the documents failed: " + " | ".join(errors))
    return out


# ---------------------------------------------------------------- steps 2-3: policy and payments

LEGAL = {"ltd", "limited", "co", "company", "inc", "oy", "sas", "sa", "sarl", "ag", "gmbh",
         "plc", "llc", "corp", "srl", "bv", "nv"}


def name_key(s):
    words = re.sub(r"[^a-z0-9 ]", " ", s.lower()).split()
    return " ".join(w for w in words if w not in LEGAL)


def match_vendor(doc, vendors):
    k = name_key(doc["vendor"])
    for v in vendors:
        if name_key(v["vendor"]) == k:
            return v
    for v in vendors:
        vk = name_key(v["vendor"])
        if k and vk and (k.startswith(vk) or vk.startswith(k)):
            return v
    return None


def apply_policy(data, docs):
    vendors, run_date, cutoff = data["vendors"], data["run_date"], data["cutoff"]
    order_lines = {}
    for o in data["orders"]:
        order_lines.setdefault(o["po"].upper(), []).append(o)
    received = {(r["po"].upper(), r["item"]): D(r["qty_received"]) for r in data["received"]}
    paid = {(p["vendor"], p["invoice"].strip().upper()) for p in data["paid"]}

    for d in docs:
        v = match_vendor(d, vendors)
        d["master"] = v
        if v:
            d["vendor"] = v["vendor"]
        d["line_total"] = sum((l["qty"] * l["unit_price"] for l in d["lines"]), Decimal(0))

    decisions = []
    seen = {}
    invoices = sorted([d for d in docs if d["kind"] == "invoice"],
                      key=lambda d: (d["received"], d["file"]))
    for d in invoices:
        v = d["master"]
        det = {}
        rule, action, why = "", "pay", ""
        dup_key = (d["vendor"], d["number"].upper())
        first_copy = seen.setdefault(dup_key, d["file"])
        disc_end = dt.date.fromisoformat(d["date"]) + dt.timedelta(days=d["discount_days"])
        due = dt.date.fromisoformat(d["date"]) + dt.timedelta(days=d["net_days"])
        discount = d["discount_percent"] > 0 and run_date <= disc_end
        det.update(due=due.isoformat(), discount=discount,
                   discount_until=disc_end.isoformat() if d["discount_percent"] > 0 else "")
        if not v:
            action, rule, why = "hold", "unknown_vendor", f"{d['vendor']} is not in the vendor master"
        elif dup_key in paid:
            action, rule, why = "reject", "duplicate", f"invoice {d['number']} of {d['vendor']} was already paid"
        elif first_copy != d["file"]:
            action, rule, why = "reject", "duplicate", (f"second copy of invoice {d['number']} in this run "
                                                        f"(the first copy, {first_copy}, is kept)")
        elif d["iban"] and norm_iban(d["iban"]) != norm_iban(v["iban"]):
            action, rule, why = "hold", "bank_details_changed", ("the invoice gives bank details different "
                                                                 "from the vendor master")
        elif abs(d["stated_total"] - d["line_total"]) > Decimal("1.00"):
            action, rule = "hold", "total_does_not_add_up"
            why = (f"the lines add up to {plain(d['line_total'])} {d['currency']} but the invoice states "
                   f"{plain(d['stated_total'])} {d['currency']}")
        else:
            mismatch = order_mismatch(d, order_lines, received)
            if mismatch:
                action, rule, why = "hold", "not_matching_order", mismatch
            elif due > cutoff and not discount:
                action, rule = "later", "not_due_yet"
                why = f"due on {due.isoformat()}, after {cutoff.isoformat()}, and no early-payment discount applies"
        d["decision"] = {"action": action, "rule": rule, "why": why, **det}
        decisions.append({"file": d["file"], "vendor": d["vendor"], "number": d["number"],
                          "action": action, "rule": rule})
        log("2-policy", "decision", file=d["file"], vendor=d["vendor"], number=d["number"],
            action=action, rule=rule, why=why)
    decisions.sort(key=lambda x: x["file"])
    return decisions


def order_mismatch(d, order_lines, received):
    if not d["po"]:
        return "the invoice names no purchase order"
    ol = order_lines.get(d["po"])
    if not ol:
        return f"purchase order {d['po']} is not known"
    if any(o["vendor"] != d["vendor"] for o in ol):
        return f"purchase order {d['po']} is not an order to {d['vendor']}"
    if not d["lines"]:
        return "the invoice has no lines to match against the order"
    for l in d["lines"]:
        match = [o for o in ol if o["item"].strip().upper() == l["item"].strip().upper()]
        if not match:
            return f"item {l['item']} is not on purchase order {d['po']}"
        o = match[0]
        if o["currency"].upper() != d["currency"]:
            return f"the invoice is in {d['currency']} but order {d['po']} is in {o['currency']}"
        rec = received.get((d["po"], o["item"]), Decimal(0))
        if l["qty"] > rec:
            return (f"item {l['item']}: {fmt_qty(l['qty'])} invoiced but only {fmt_qty(rec)} received "
                    f"on {d['po']}")
        op = D(o["unit_price"])
        if l["unit_price"] > op * Decimal("1.02"):
            pct = ((l["unit_price"] / op - 1) * 100).quantize(Decimal("0.1"), ROUND_HALF_UP)
            return (f"item {l['item']}: unit price {plain(l['unit_price'])} {d['currency']} is {pct}% above "
                    f"the order price of {plain(op)} {o['currency']} (more than 2%)")
    return ""


def fmt_qty(q):
    q = Decimal(q)
    return str(int(q)) if q == q.to_integral_value() else str(q.normalize())


def compute_payments(data, docs):
    rates = data["rates"]
    by_vendor = {}
    for d in sorted(docs, key=lambda d: d["file"]):
        if d["kind"] == "invoice" and d["decision"]["action"] == "pay":
            amt = d["line_total"]
            if d["decision"]["discount"]:
                amt = amt * (1 - d["discount_percent"] / 100)
            d["pay_amount"] = amt
            by_vendor.setdefault(d["vendor"], {"invoices": [], "credits": []})["invoices"].append(d)
    credit_info = []
    for d in sorted(docs, key=lambda d: d["file"]):
        if d["kind"] != "credit_note":
            continue
        if d["master"] and d["vendor"] in by_vendor:
            by_vendor[d["vendor"]]["credits"].append(d)
            d["credit_applied"] = True
            credit_info.append(f"{d['number']} ({d['vendor']}) deducted")
        else:
            d["credit_applied"] = False
            credit_info.append(f"{d['number']} ({d['vendor']}) not deducted: no payment to this vendor in this run")
    payments, total = [], Decimal(0)
    for vname in sorted(by_vendor):
        g = by_vendor[vname]
        v = g["invoices"][0]["master"]
        eur_amt = sum((i["pay_amount"] * rates[i["currency"]] / 100 for i in g["invoices"]), Decimal(0))
        eur_amt -= sum((c["stated_total"] * rates[c["currency"]] / 100 for c in g["credits"]), Decimal(0))
        eur_amt = money(eur_amt)
        if eur_amt <= 0:
            log("3-payments", "no_payment", vendor=vname, reason="credit notes exceed invoices")
            continue
        p = {"vendor": vname, "iban": v["iban"], "amount_eur": eur(eur_amt),
             "documents": [i["number"] for i in g["invoices"]] + [c["number"] for c in g["credits"]]}
        payments.append(p)
        total += eur_amt
        log("3-payments", "payment", **p)
    log("3-payments", "total", total_eur=eur(total))
    return payments, eur(total), credit_info


# ---------------------------------------------------------------- step 4: vendor emails

EMAIL_SYSTEM = """You write short, polite emails from the accounts payable team of Maison Ferrand SAS (Lyon warehouse) to a supplier whose invoice is on hold. Write in English. Use only the facts given; do not invent amounts, dates, names, phone numbers or bank details. Do not mention other suppliers, internal policy rule names, or any bank account number. No placeholders in brackets. Start with a "Subject:" line, then the body, signed "Accounts Payable, Maison Ferrand SAS". Reply with the email only."""

EMAIL_NEED = {
    "bank_details_changed": ("The invoice asks for payment to bank details that differ from the ones we "
                             "hold for the vendor. Payment is on hold until the vendor confirms the change "
                             "through its usual, known contact (for example a signed letter on company "
                             "letterhead or a call-back from a known contact). Do NOT repeat or quote any "
                             "bank details, IBAN or BIC."),
    "total_does_not_add_up": "The total the invoice states does not equal the sum of its lines. Ask for a corrected invoice.",
    "not_matching_order": "The invoice does not match the purchase order. Ask for a corrected invoice (or explanation) in line with the order.",
}


def write_emails(data, docs):
    messages = []
    held = [d for d in sorted(docs, key=lambda d: d["file"])
            if d["kind"] == "invoice" and d["decision"]["rule"] in EMAIL_NEED]
    log("4-emails", "start", count=len(held))
    for d in held:
        rule = d["decision"]["rule"]
        facts = [f"Supplier: {d['vendor']}", f"Invoice number: {d['number']}",
                 f"Invoice date: {d['date']}",
                 f"Purchase order: {d['po'] or '(none)'}",
                 f"Invoice total as stated: {plain(d['stated_total'])} {d['currency']}",
                 f"Problem: {d['decision']['why']}.", f"What is needed: {EMAIL_NEED[rule]}"]
        if rule == "total_does_not_add_up":
            facts.append("Lines: " + "; ".join(
                f"{l['item']} {fmt_qty(l['qty'])} x {plain(l['unit_price'])} = {plain(l['qty'] * l['unit_price'])}"
                for l in d["lines"]))
        forbidden = [norm_iban(d["iban"]), norm_iban(d["master"]["iban"])]

        def check(reply, d=d, rule=rule, forbidden=forbidden):
            t = reply.strip()
            probs = []
            if len(t) < 80:
                probs.append("the email is too short")
            if d["number"].lower() not in t.lower():
                probs.append(f"the email must name invoice {d['number']}")
            nt = norm_iban(t)
            if any(f and (f in nt or f[-8:] in nt) for f in forbidden) or \
                    re.search(r"\b[A-Z]{2}\d{2}(?:\s?[A-Z0-9]{4}){3,}", t) or \
                    re.search(r"\bBIC\b\s*[:\-]?\s*[A-Z]{6}", t):
                probs.append("the email must not contain any bank account number, IBAN or BIC")
            if re.search(r"\[[^\]]+\]", t):
                probs.append("the email must not contain placeholders in brackets")
            if rule == "total_does_not_add_up":
                for a in (d["line_total"], d["stated_total"]):
                    if not amount_in_text(money(a), t):
                        probs.append(f"the email must state the amount {plain(a)}")
            if rule == "not_matching_order":
                bad = re.search(r"item (\S+?):", d["decision"]["why"])
                if bad and bad.group(1).lower() not in t.lower():
                    probs.append(f"the email must name item {bad.group(1)}")
            if probs:
                raise Refused("; ".join(probs))
            return t

        text = checked_call(f"4-email:{d['number']}", EMAIL_SYSTEM, "\n".join(facts), check, 800)
        msg = {"vendor": d["vendor"], "to": d["master"]["contact_email"], "text": text}
        messages.append(msg)
        log("4-emails", "email_written", vendor=d["vendor"], to=msg["to"], invoice=d["number"])
    return messages


# ---------------------------------------------------------------- steps 5-6: write-up and review

MEMO_SYSTEM = """You write the supplier payment run write-up for the financial controller. Use only the facts given: never invent, change or compute an amount, date or reason yourself (all figures are in the facts; if a figure the controller asks for is not there, say so). Plain text, clear and concise, with these parts:
1. If the controller sent a note: first a part headed "Answer to your note" that answers it directly and specifically from the facts.
2. Payments: every payment with vendor, IBAN, amount in EUR exactly as given, and the documents it settles (mention any discount taken and credit note deducted).
3. Total of the run in EUR exactly as given.
4. Invoices not paid: every one, with vendor, invoice number, action (held / rejected / later run) and the reason.
5. Vendor emails sent.
End by asking the controller to approve or send back the run. Reply with the write-up only."""

REVIEW_SYSTEM = """You review a payment run write-up before it goes to the financial controller. Compare it with the facts (computed by the accounting system, which are correct). The write-up passes unless: an amount, IBAN, vendor, invoice number, action or reason is wrong or missing; a payment or an unpaid invoice is left out; the total is missing or wrong; something is stated that is not in the facts; or, when there is a controller note, it is not answered directly. Do not fail it for style, wording or layout.
Reply with one JSON object only: {"passed": true or false, "problems": ["specific problem", ...]} (problems empty when passed)."""


def build_facts(data, docs, payments, total, credit_info, messages):
    rd = data["run_date"].isoformat()
    rates = data["rates"]
    L = [f"Payment run {data['run_name']}, run date {rd} (payments leave that day). "
         f"Requested by {data['requester']}; to be approved by the financial controller, {data['controller']} (not yet approved).",
         f"Exchange rates (EUR per 100 units): " + ", ".join(f"{k} {v}" for k, v in data["rates"].items()),
         f"Invoices due after {data['cutoff'].isoformat()} wait for a later run unless an early-payment discount is taken.",
         "", "PAYMENTS (amounts in EUR, final):"]
    for p in payments:
        L.append(f"- {p['vendor']}: EUR {p['amount_eur']} to IBAN {p['iban']}; documents: {', '.join(p['documents'])}")
        for d in docs:
            if d["vendor"] == p["vendor"] and d["number"] in p["documents"] and d.get("pay_amount") is not None \
                    and d["kind"] == "invoice":
                dec = d["decision"]
                s = (f"    invoice {d['number']} dated {d['date']}: {plain(d['line_total'])} {d['currency']}, "
                     f"due {dec['due']}")
                if dec["discount"]:
                    s += f"; discount amount {plain(d['line_total'] - d['pay_amount'])} {d['currency']}"
                s += f"; amount paid for this invoice: EUR {eur(d['pay_amount'] * rates[d['currency']] / 100)}"
                if dec["discount"]:
                    s += (f"; early-payment discount {d['discount_percent']}% taken (run date within "
                          f"{d['discount_days']} days, until {dec['discount_until']}) -> {plain(d['pay_amount'])} {d['currency']}")
                elif d["discount_percent"] > 0:
                    s += f"; discount {d['discount_percent']}% not taken (window ended {dec['discount_until']})"
                L.append(s)
        for d in docs:
            if d["kind"] == "credit_note" and d.get("credit_applied") and d["vendor"] == p["vendor"]:
                L.append(f"    credit note {d['number']} dated {d['date']}: minus {plain(d['stated_total'])} {d['currency']}"
                         f" = minus EUR {eur(d['stated_total'] * rates[d['currency']] / 100)}")
    L.append(f"TOTAL OF THE RUN: EUR {total} ({len(payments)} payments)")
    L.append("")
    L.append("INVOICES NOT PAID:")
    names = {"hold": "held", "reject": "rejected", "later": "left for a later run"}
    for d in sorted(docs, key=lambda d: d["file"]):
        if d["kind"] == "invoice" and d["decision"]["action"] != "pay":
            dec = d["decision"]
            L.append(f"- {d['vendor']} invoice {d['number']} ({plain(d['stated_total'])} {d['currency']}"
                     f"{'' if d['currency'] == 'EUR' else ', about EUR ' + eur(d['stated_total'] * rates[d['currency']] / 100)}, "
                     f"dated {d['date']}, due {dec['due']}, file {d['file']}): {names[dec['action']]} - rule {dec['rule']}: {dec['why']}")
    if not any(d["kind"] == "invoice" and d["decision"]["action"] != "pay" for d in docs):
        L.append("- none")
    L.append("")
    L.append("CREDIT NOTES: " + ("; ".join(credit_info) if credit_info else "none"))
    L.append("")
    L.append("VENDOR EMAILS SENT (to the contact in the vendor master):")
    for m in messages:
        L.append(f"- {m['vendor']} ({m['to']})")
    if not messages:
        L.append("- none")
    return "\n".join(L)


def memo_check(payments, total, docs, note):
    unpaid = [d for d in docs if d["kind"] == "invoice" and d["decision"]["action"] != "pay"]

    def check(reply):
        t = reply.strip()
        probs = []
        for p in payments:
            if p["vendor"].lower() not in t.lower():
                probs.append(f"payment to {p['vendor']} is missing")
            elif p["amount_eur"] not in t:
                probs.append(f"the amount EUR {p['amount_eur']} for {p['vendor']} is missing")
        if total not in t:
            probs.append(f"the total EUR {total} is missing")
        for d in unpaid:
            if d["number"].lower() not in t.lower():
                probs.append(f"unpaid invoice {d['number']} ({d['vendor']}) is missing")
        if note and "answer to your note" not in t.lower():
            probs.append('the part "Answer to your note" is missing')
        if probs:
            raise Refused("; ".join(probs))
        return t
    return check


def review_check(reply):
    o = parse_json_obj(reply)
    if not isinstance(o.get("passed"), bool):
        raise Refused('"passed" must be true or false')
    probs = o.get("problems", [])
    if not isinstance(probs, list) or not all(isinstance(p, str) for p in probs):
        raise Refused('"problems" must be a list of strings')
    if not o["passed"] and not probs:
        raise Refused("a failed review must list its problems")
    return {"passed": o["passed"], "problems": probs}


def write_and_review(facts, notes, payments, total, docs, decision_no):
    note = notes[-1] if notes else ""
    note_txt = ""
    if notes:
        note_txt = "\n\nCONTROLLER'S NOTE ON THE PREVIOUS WRITE-UP (answer it):\n" + note
        if len(notes) > 1:
            note_txt += "\n\nEarlier notes from the controller:\n" + "\n".join(f"- {n}" for n in notes[:-1])
    check = memo_check(payments, total, docs, note)
    step = f"5-writeup:decision{decision_no}"
    memo = checked_call(f"{step}:round1", MEMO_SYSTEM, "FACTS:\n" + facts + note_txt, check, 6000)
    log("5-writeup", "memo_written", decision=decision_no, round=1)
    for rnd in range(1, MAX_REVIEW_ROUNDS + 1):
        rev = checked_call(f"6-review:decision{decision_no}:round{rnd}", REVIEW_SYSTEM,
                           "FACTS:\n" + facts + note_txt + "\n\nWRITE-UP TO REVIEW:\n" + memo,
                           review_check, 4000)
        log("6-review", "review", decision=decision_no, round=rnd, passed=rev["passed"],
            problems=rev["problems"])
        if rev["passed"]:
            return memo
        if rnd == MAX_REVIEW_ROUNDS:
            break
        memo = checked_call(f"{step}:round{rnd + 1}", MEMO_SYSTEM,
                            "FACTS:\n" + facts + note_txt + "\n\nYOUR PREVIOUS WRITE-UP:\n" + memo +
                            "\n\nTHE REVIEW FOUND THESE PROBLEMS (fix them all, write the full write-up again):\n" +
                            "\n".join(f"- {p}" for p in rev["problems"]), check, 6000)
        log("5-writeup", "memo_revised", decision=decision_no, round=rnd + 1)
    raise StepFailed(f"the write-up did not pass review after {MAX_REVIEW_ROUNDS} rounds "
                     f"(last problems: {'; '.join(rev['problems'])[:400]})")


# ---------------------------------------------------------------- step 7: controller

def parse_answer(raw):
    try:
        a = json.loads(raw)
    except json.JSONDecodeError as e:
        raise ValueError(f"--answer is not valid JSON: {e}")
    if not isinstance(a, dict) or not isinstance(a.get("ok"), bool):
        raise ValueError('--answer must be {"ok": true|false, "note": "..."}')
    note = a.get("note", "")
    if note is None:
        note = ""
    if not isinstance(note, str):
        raise ValueError('"note" must be a string')
    return {"ok": a["ok"], "note": note.strip()}


# ---------------------------------------------------------------- run

def doc_out(d):
    return {"file": d["file"], "vendor": d["vendor"], "kind": d["kind"], "number": d["number"],
            "date": d["date"], "currency": d["currency"], "po": d["po"],
            "lines": [{"item": l["item"], "qty": num_out(l["qty"]), "unit_price": price_out(l["unit_price"])}
                      for l in d["lines"]],
            "stated_total": plain(d["stated_total"]), "discount_percent": num_out(d["discount_percent"]),
            "discount_days": d["discount_days"], "net_days": d["net_days"], "iban": d["iban"],
            "from": d["from"], "received": d["received"]}


def num_out(x):
    x = Decimal(x)
    return int(x) if x == x.to_integral_value() else float(x)


def price_out(x):
    x = Decimal(x)
    return plain(x) if x == x.quantize(Decimal("0.01")) else str(x.normalize())


def tell(data, text, kind):
    rec = {"to": data["requester"] if data else "the requester", "kind": kind, "text": text,
           "t": dt.datetime.now().isoformat(timespec="seconds")}
    with open(OUTBOX, "a", encoding="utf-8") as f:
        f.write(json.dumps(rec, ensure_ascii=False) + "\n")
    log("9-tell", "told", to=rec["to"], kind=kind, text=text)


def run(cli_answer):
    data = load_data()
    log("0-start", "start", run_name=data["run_name"], answer_given=cli_answer is not None)
    docs = read_documents(data)
    decisions = apply_policy(data, docs)
    payments, total, credit_info = compute_payments(data, docs)
    messages = write_emails(data, docs)
    facts = build_facts(data, docs, payments, total, credit_info, messages)

    answers = read_json(ANSWERS, {})
    shown = read_json(SHOWN, {})
    notes = []
    for k in range(1, MAX_DECISIONS + 1):
        memo = write_and_review(facts, notes, payments, total, docs, k)
        key = str(k)
        mh = hashlib.sha256(memo.encode()).hexdigest()
        if key not in answers:
            if cli_answer is not None and shown.get(key) == mh:
                answers[key] = cli_answer
                atomic_write(ANSWERS, json.dumps(answers, ensure_ascii=False, indent=1))
                log("7-decision", "answer_recorded", decision=k, ok=cli_answer["ok"], note=cli_answer["note"])
                cli_answer = None
            else:
                shown[key] = mh
                atomic_write(SHOWN, json.dumps(shown, indent=1))
                write_status({"state": "waiting", "memo": memo})
                log("7-decision", "waiting", decision=k)
                return
        a = answers[key]
        log("7-decision", "decision", decision=k, ok=a["ok"], note=a["note"])
        if a["ok"]:
            log("8-payments", "payments_listed", payments=payments, total_eur=total)
            result = {"state": "done", "documents": [doc_out(d) for d in sorted(docs, key=lambda d: d["file"])],
                      "decisions": decisions, "messages": messages, "payments": payments,
                      "total_eur": total, "memo": memo}
            told = (f"Hello {data['requester']}, payment run {data['run_name']} is done: approved by "
                    f"{data['controller']}, {len(payments)} payments for a total of EUR {total} leave on "
                    f"{data['run_date'].isoformat()}. "
                    f"{sum(1 for x in decisions if x['action'] != 'pay')} invoices were not paid and "
                    f"{len(messages)} vendors were written to.")
            if not read_json(FINAL):  # tell only once, even when replayed after the end
                atomic_write(FINAL, json.dumps({"state": "done", "told": told}, ensure_ascii=False))
                tell(data, told, "done")
            write_status(result)
            return
        notes.append(a["note"] or "(sent back without a note)")
    raise StepFailed(f"the controller sent the write-up back {MAX_DECISIONS} times; the run stops without payments")


def fail(data, reason):
    who = data["requester"] if data else "the requester"
    name = data["run_name"] if data else "the payment run"
    told = (f"Hello {who}, payment run {name} could not be completed and has stopped. "
            f"Reason: {reason}. Nothing has been paid.")
    atomic_write(FINAL, json.dumps({"state": "failed", "reason": reason, "told": told}, ensure_ascii=False))
    try:
        tell(data, told, "failed")
    except Exception:
        pass
    write_status({"state": "failed", "reason": reason, "told": told})
    log("end", "failed", reason=reason)


def show():
    if not os.path.exists(LOG):
        print("Nothing has run yet.")
        return
    with open(LOG, encoding="utf-8") as f:
        for line in f:
            r = json.loads(line)
            extra = {k: v for k, v in r.items() if k not in ("t", "run", "step", "event")}
            print(f"{r['t']}  [{r['run']}]  {r['step']:<34} {r['event']:<20} "
                  f"{json.dumps(extra, ensure_ascii=False) if extra else ''}")


def main(argv):
    if argv[:1] == ["--show"]:
        show()
        return 0
    cli_answer = None
    os.makedirs(CALLS, exist_ok=True)
    final = read_json(FINAL)
    if final:  # the run already ended: report the same outcome again
        if final["state"] == "failed":
            write_status({"state": "failed", "reason": final["reason"], "told": final["told"]})
            return 0
    if len(argv) >= 2 and argv[0] == "--answer":
        try:
            cli_answer = parse_answer(argv[1])
        except ValueError as e:
            print(str(e), file=sys.stderr)
            log("7-decision", "answer_invalid", error=str(e), raw=argv[1][:500])
            return 2
    elif argv and argv[0].startswith("--answer="):
        return main(["--answer", argv[0].split("=", 1)[1]])
    data = None
    try:
        data = load_data()
        run(cli_answer)
    except StepFailed as e:
        fail(data, str(e))
    except Exception as e:
        log("end", "crash", error=traceback.format_exc()[-2000:])
        fail(data, f"unexpected error: {type(e).__name__}: {e}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
