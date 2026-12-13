"""Brindle support-ticket run. Plain Python + Anthropic SDK.

State lives in ./state (journal of finished model calls, supervisor answer,
step log). ./run.sh resumes from it; ./run.sh --show prints the log.
"""
import calendar
import csv
import datetime as dt
import json
import os
import re
import subprocess
import sys
import threading
import traceback
import zipfile
from concurrent.futures import ThreadPoolExecutor
from decimal import Decimal, ROUND_HALF_UP

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")
STATE = os.path.join(HERE, "state")
CALLS = os.path.join(STATE, "calls")
OUTBOX = os.path.join(HERE, "outbox")
STATUS = os.path.join(HERE, "status.json")
LOG = os.path.join(STATE, "log.jsonl")
MODEL = "claude-haiku-5-5"

CATEGORIES = ["damaged", "defective", "wrong_item", "return", "double_charge", "late_delivery", "question"]
REMEDIES = ["refund", "replacement", "none"]
LANGS = ["en", "fr", "de", "es"]
LANG_NAMES = {"en": "English", "fr": "French", "de": "German", "es": "Spanish"}
ORDER_RE = re.compile(r"\bBR-\d{5}\b")
EMAIL_RE = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")

_log_lock = threading.Lock()


class StepFailed(Exception):
    pass


# ---------------------------------------------------------------- utilities
def now():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")


def log(step, **kw):
    os.makedirs(STATE, exist_ok=True)
    rec = {"t": now(), "step": step, **kw}
    with _log_lock:
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
            f.flush()
            os.fsync(f.fileno())


def write_json(path, obj):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = path + ".tmp.%d.%d" % (os.getpid(), threading.get_ident())
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def read_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except FileNotFoundError:
        return default


def write_text(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def D(x):
    return Decimal(str(x))


def cents(x):
    return D(x).quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)


def fmt_plain(x):
    return "%s" % cents(x)


def fmt_eur(x):
    return "{:,.2f}".format(cents(x))


def pdate(s):
    return dt.date.fromisoformat(s) if s else None


def add_months(d, m):
    y, mo = divmod(d.month - 1 + m, 12)
    y += d.year
    mo += 1
    day = min(d.day, calendar.monthrange(y, mo)[1])
    return dt.date(y, mo, day)


# ---------------------------------------------------------------- data
def load_data():
    with open(os.path.join(DATA, "orders.csv"), encoding="utf-8") as f:
        orders = {r["order_id"]: r for r in csv.DictReader(f)}
    with open(os.path.join(DATA, "products.csv"), encoding="utf-8") as f:
        products = {r["sku"]: r for r in csv.DictReader(f)}
    payments = {}
    with open(os.path.join(DATA, "payments.csv"), encoding="utf-8") as f:
        for r in csv.DictReader(f):
            payments.setdefault(r["order_id"], []).append(r)
    rates = {k: D(v) for k, v in read_json(os.path.join(DATA, "rates.json"))["rates"].items()}
    with open(os.path.join(DATA, "policy.md"), encoding="utf-8") as f:
        policy = f.read()
    with open(os.path.join(DATA, "request.md"), encoding="utf-8") as f:
        request = f.read()
    m = re.search(r"Run date:\s*(\d{4}-\d{2}-\d{2})", request)
    run_date = pdate(m.group(1)) if m else dt.date.today()
    return dict(orders=orders, products=products, payments=payments, rates=rates,
                policy=policy, request=request, run_date=run_date)


def ticket_text(path):
    if path.endswith(".pdf"):
        r = subprocess.run(["pdftotext", "-layout", path, "-"], capture_output=True, text=True)
        if r.returncode != 0:
            raise StepFailed("cannot read PDF %s: %s" % (os.path.basename(path), r.stderr.strip()))
        return r.stdout
    if path.endswith(".docx"):
        with zipfile.ZipFile(path) as z:
            xml = z.read("word/document.xml").decode("utf-8")
        xml = re.sub(r"</w:p>", "\n", xml)
        xml = re.sub(r"<w:tab/>", "\t", xml)
        xml = re.sub(r"<w:br/>", "\n", xml)
        txt = re.sub(r"<[^>]+>", "", xml)
        import html
        return html.unescape(txt)
    with open(path, encoding="utf-8") as f:
        return f.read()


def to_eur(amount, currency, rates):
    if currency not in rates:
        raise StepFailed("no rate for currency %s" % currency)
    return cents(D(amount) * rates[currency] / Decimal(100))


# ---------------------------------------------------------------- model
_client = None


def client():
    global _client
    if _client is None:
        import anthropic
        _client = anthropic.Anthropic(max_retries=4, timeout=120)
    return _client


def model_call(key, system, prompt, check, max_tokens=1200):
    """One journaled model task. `check(text)` returns (value, None) or
    (None, reason). Finished results are cached under state/calls/<key>.json
    and never asked again. Up to three attempts, a refused one is asked again
    with the reason."""
    path = os.path.join(CALLS, key + ".json")
    cached = read_json(path)
    if cached is not None and cached.get("ok"):
        log(key, event="cached")
        return cached["value"]
    # partial attempts from an earlier, killed process are reused too
    attempts = cached.get("attempts", []) if cached else []
    messages = [{"role": "user", "content": prompt}]
    for a in attempts:
        messages.append({"role": "assistant", "content": a["text"]})
        messages.append({"role": "user", "content": "Your answer was refused: %s\nPlease answer again, correctly." % a["reason"]})
    while len(attempts) < 3:
        n = len(attempts) + 1
        log(key, event="call", attempt=n)
        try:
            resp = client().messages.create(model=MODEL, max_tokens=max_tokens, system=system, messages=messages)
        except Exception as e:  # network, budget, auth ...
            log(key, event="api_error", attempt=n, error=repr(e)[:500])
            raise StepFailed("model call %s failed: %s" % (key, repr(e)[:300]))
        text = "".join(getattr(b, "text", "") for b in resp.content).strip()
        usage = {"in": resp.usage.input_tokens, "out": resp.usage.output_tokens}
        if resp.stop_reason == "max_tokens":
            value, reason = None, "the answer was cut off by the length limit; write a shorter, complete one"
        else:
            try:
                value, reason = check(text)
            except Exception as e:
                value, reason = None, "could not be checked: %r" % e
        if reason is None:
            write_json(path, {"ok": True, "value": value, "text": text, "attempts": attempts, "usage": usage})
            log(key, event="accepted", attempt=n, usage=usage)
            return value
        attempts.append({"text": text, "reason": reason, "usage": usage})
        write_json(path, {"ok": False, "attempts": attempts})
        log(key, event="refused", attempt=n, reason=reason, usage=usage)
        messages.append({"role": "assistant", "content": text or "(empty)"})
        messages.append({"role": "user", "content": "Your answer was refused: %s\nPlease answer again, correctly." % reason})
    raise StepFailed("model task %s refused three times; last reason: %s" % (key, attempts[-1]["reason"]))


def parse_json_obj(text):
    m = re.search(r"\{.*\}", text, re.S)
    if not m:
        raise ValueError("no JSON object found")
    return json.loads(m.group(0))


# ---------------------------------------------------------------- step 1: read
EXTRACT_SYSTEM = """You read customer-support tickets for Brindle, an online kitchen-appliance shop.
Answer with one JSON object only, no prose, with exactly these keys:
- "from": the customer's email address the ticket came from (lowercase).
- "language": the language the customer wrote in: "en", "fr", "de" or "es".
- "order_id": the Brindle order number the ticket gives, written "BR-" and five digits, exactly as in the text; "" if it gives none (other references are not order numbers).
- "category": the problem the ticket is about, one of:
  "damaged" (arrived damaged/broken in transit), "defective" (a fault that appeared in use, including a dangerous fault),
  "wrong_item" (a different product was sent), "return" (customer changed their mind and wants to send it back),
  "double_charge" (charged twice), "late_delivery" (order not arrived / where is my order), "question" (anything else).
- "remedy": what the customer asks for: "refund" (money back), "replacement" (a new/right item sent), or "none" (neither).
- "has_photo": true only if a photo of the damage is actually attached to this ticket (an offer to send one later is false).
- "safety": true if the ticket reports smoke, fire, sparks, melting, a burning smell or an electric shock; false otherwise (a ticket saying there was no smoke reports none).
- "received": the day the ticket was received by Brindle, "YYYY-MM-DD": an email's Date header, a chat's start date, a letter's received stamp (not the date the letter was written).
- "problem": one short English sentence describing what the customer reports.
"""


def make_extract_check(text, run_date):
    low = text.lower()

    def check(answer):
        try:
            o = parse_json_obj(answer)
        except Exception as e:
            return None, "the answer is not one valid JSON object (%s)" % e
        need = ["from", "language", "order_id", "category", "remedy", "has_photo", "safety", "received", "problem"]
        miss = [k for k in need if k not in o]
        if miss:
            return None, "missing keys: %s" % ", ".join(miss)
        frm = str(o["from"]).strip().lower()
        if not EMAIL_RE.fullmatch(frm):
            return None, '"from" is not an email address'
        if frm not in low:
            return None, '"from" (%s) does not appear in the ticket' % frm
        if o["language"] not in LANGS:
            return None, '"language" must be one of %s' % LANGS
        oid = str(o["order_id"]).strip().upper()
        if oid:
            if not re.fullmatch(r"BR-\d{5}", oid):
                return None, '"order_id" must be "BR-" and five digits, or ""'
            if oid not in text.upper():
                return None, '"order_id" %s does not appear in the ticket' % oid
        elif ORDER_RE.search(text):
            return None, 'the ticket gives an order number (%s) but "order_id" is empty' % ORDER_RE.search(text).group(0)
        if o["category"] not in CATEGORIES:
            return None, '"category" must be one of %s' % CATEGORIES
        if o["remedy"] not in REMEDIES:
            return None, '"remedy" must be one of %s' % REMEDIES
        for k in ("has_photo", "safety"):
            if not isinstance(o[k], bool):
                return None, '"%s" must be true or false' % k
        try:
            rec = dt.date.fromisoformat(str(o["received"]))
        except Exception:
            return None, '"received" must be a date YYYY-MM-DD'
        if rec > run_date:
            return None, '"received" %s is after the run date %s' % (rec, run_date)
        if (run_date - rec).days > 60:
            return None, '"received" %s is implausibly long before the run date %s; use the day Brindle received it' % (rec, run_date)
        return {"from": frm, "language": o["language"], "order_id": oid, "category": o["category"],
                "remedy": o["remedy"], "has_photo": o["has_photo"], "safety": o["safety"],
                "received": rec.isoformat(), "problem": str(o["problem"])[:400]}, None
    return check


def read_tickets(data):
    tdir = os.path.join(DATA, "tickets")
    files = sorted(f for f in os.listdir(tdir) if f.lower().endswith((".md", ".txt", ".pdf", ".docx")))
    if not files:
        raise StepFailed("no tickets found in data/tickets")
    texts = {f: ticket_text(os.path.join(tdir, f)) for f in files}
    for f, t in texts.items():
        if not t.strip():
            raise StepFailed("ticket %s has no readable text" % f)

    def one(f):
        prompt = "Ticket file: %s\n\n<ticket>\n%s\n</ticket>" % (f, texts[f])
        return f, model_call("extract__" + f, EXTRACT_SYSTEM, prompt, make_extract_check(texts[f], data["run_date"]), 600)

    with ThreadPoolExecutor(max_workers=3) as ex:
        results = dict(ex.map(one, files))
    log("read", event="done", tickets=len(files))
    return files, texts, results


# ---------------------------------------------------------------- steps 2-3: match & decide
def match_order(t, data):
    orders = data["orders"]
    if t["order_id"] and t["order_id"] in orders:
        return t["order_id"]
    mine = [o for o, r in orders.items() if r["customer_email"].lower() == t["from"].lower()]
    if len(mine) == 1:
        return mine[0]
    return ""


def decide_all(files, tk, data):
    orders, products, payments, rates = data["orders"], data["products"], data["payments"], data["rates"]
    for f in files:
        tk[f]["matched"] = match_order(tk[f], data)
    order_of = sorted(files, key=lambda f: (tk[f]["received"], f))
    seen = {}
    decisions = {}
    for f in order_of:
        t = tk[f]
        oid = t["matched"]
        d = {"file": f, "order_id": oid, "action": "", "rule": "", "amount": "", "currency": ""}
        decisions[f] = d
        if oid and (oid, t["category"]) in seen:
            d.update(action="merge", rule="duplicate_ticket", merged_into=seen[(oid, t["category"])])
            continue
        if oid:
            seen[(oid, t["category"])] = f
        if t["safety"]:
            d.update(action="escalate_safety", rule="safety")
            continue
        if not oid:
            d.update(action="ask_info", rule="no_order_found")
            continue
        o = orders[oid]
        p = products.get(o["sku"])
        if p is None:
            raise StepFailed("product %s of order %s is not in products.csv" % (o["sku"], oid))
        cur = o["currency"]
        rec = pdate(t["received"])
        delivered = pdate(o["delivered_on"])
        ordered = pdate(o["ordered_on"])
        items = D(o["qty"]) * D(o["unit_price"])
        paid = items + D(o["shipping"])
        cat = t["category"]

        def money(action, rule, amt):
            d.update(action=action, rule=rule, amount=fmt_plain(amt), currency=cur)

        if cat == "damaged":
            if delivered and (rec - delivered).days > 14:
                d.update(action="reject", rule="damage_reported_late")
            elif not t["has_photo"]:
                d.update(action="ask_info", rule="photo_needed")
            elif t["remedy"] == "refund":
                money("refund", "damaged_in_transit", paid)
            else:
                d.update(action="replace", rule="damaged_in_transit")
        elif cat == "defective":
            end = add_months(delivered, int(p["warranty_months"])) if delivered else None
            if end and rec > end:
                d.update(action="reject", rule="out_of_warranty")
            elif t["remedy"] == "refund":
                money("refund", "defective_in_warranty", paid)
            else:
                d.update(action="replace", rule="defective_in_warranty")
        elif cat == "wrong_item":
            d.update(action="replace", rule="wrong_item")
        elif cat == "return":
            if delivered and (rec - delivered).days > int(p["return_days"]):
                d.update(action="reject", rule="outside_return_window")
            else:
                fee = {"EUR": D("4.90"), "GBP": D("4.50")}.get(cur)
                if fee is None:
                    raise StepFailed("no return fee for currency %s" % cur)
                money("refund", "change_of_mind", items - fee)
        elif cat == "double_charge":
            caps = payments.get(oid, [])
            if len(caps) > 1:
                money("refund", "double_charge", sum(D(c["amount"]) for c in caps[1:]))
            else:
                d.update(action="answer", rule="no_double_charge")
        elif cat == "late_delivery":
            if delivered:
                d.update(action="answer", rule="delivered")
            elif (rec - ordered).days > 10:
                money("store_credit", "late_delivery", paid * D("0.10"))
            else:
                d.update(action="answer", rule="question")
        else:
            d.update(action="answer", rule="question")
        if d["action"] == "refund":
            d["amount_eur"] = fmt_plain(to_eur(d["amount"], cur, rates))
            d["needs_approval"] = to_eur(d["amount"], cur, rates) > D("150.00")
    log("decide", event="done", decisions={f: "%s/%s %s %s" % (d["action"], d["rule"], d["amount"], d["currency"]) for f, d in decisions.items()})
    return decisions


def find_incidents(files, tk, data):
    groups = {}
    for f in files:
        t = tk[f]
        if not t["matched"] or not (t["category"] == "defective" or t["safety"]):
            continue
        o = data["orders"][t["matched"]]
        g = groups.setdefault((o["sku"], o["batch"]), {})
        g.setdefault(t["matched"], []).append(f)
    inc = []
    for (sku, batch), ords in sorted(groups.items()):
        if len(ords) >= 3:
            inc.append({"sku": sku, "batch": batch, "orders": sorted(ords), "files": sorted(x for v in ords.values() for x in v)})
    log("incidents", event="found", incidents=[(i["sku"], i["batch"], i["orders"]) for i in inc])
    return inc


# ---------------------------------------------------------------- step 4: supervisor
def approvals_list(decisions):
    out = []
    for f in sorted(decisions):
        d = decisions[f]
        if d["action"] == "refund" and d.get("needs_approval"):
            out.append({"file": f, "order_id": d["order_id"], "amount": d["amount"],
                        "currency": d["currency"], "amount_eur": fmt_eur(d["amount_eur"])})
    return out


def apply_answer(answer_arg, approvals):
    """Validate and persist the supervisor's answer. Returns (answer, error)."""
    path = os.path.join(STATE, "approval.json")
    saved = read_json(path)
    if saved is not None:
        if answer_arg is not None:
            log("approval", event="answer_ignored", reason="a decision was already recorded")
        return saved, None
    if answer_arg is None:
        return None, None
    try:
        a = json.loads(answer_arg)
        if not isinstance(a, dict):
            raise ValueError("not an object")
    except Exception as e:
        return None, "the answer is not valid JSON: %s" % e
    approve = [str(x) for x in a.get("approve", []) or []]
    deny = [str(x) for x in a.get("deny", []) or []]
    files = {x["file"] for x in approvals}
    both = sorted(set(approve) & set(deny))
    if both:
        return None, "files both approved and denied: %s" % ", ".join(both)
    missing = sorted(files - set(approve) - set(deny))
    if missing:
        return None, "no decision given for: %s" % ", ".join(missing)
    extra = sorted((set(approve) | set(deny)) - files)
    rec = {"approve": sorted(set(approve) & files), "deny": sorted(set(deny) & files),
           "note": str(a.get("note", "")), "ignored": extra, "received_at": now()}
    write_json(path, rec)
    log("approval", event="recorded", approve=rec["approve"], deny=rec["deny"], note=rec["note"], ignored=extra)
    return rec, None


# ---------------------------------------------------------------- steps 5-7: writing
STOP = {
    "en": {"the", "and", "you", "your", "we", "to", "of", "is", "for", "please", "order", "thank", "with", "this", "will", "have", "regards"},
    "fr": {"le", "les", "vous", "votre", "nous", "et", "est", "pour", "commande", "avec", "une", "des", "cordialement", "merci", "bonjour", "au"},
    "de": {"der", "die", "das", "und", "sie", "ihre", "ihren", "wir", "ist", "für", "bestellung", "nicht", "mit", "eine", "grüßen", "uns", "bitte"},
    "es": {"el", "los", "usted", "su", "y", "es", "para", "pedido", "que", "con", "una", "las", "saludos", "gracias", "nuestro", "por"},
}


def lang_scores(text):
    words = re.findall(r"[a-zäöüßéèêàçñáíóú]+", text.lower())
    return {l: sum(1 for w in words if w in s) for l, s in STOP.items()}


def amount_patterns(amount):
    a = cents(amount)
    whole, frac = str(a).split(".")
    w = int(whole)
    seps = ["", ",", ".", " ", " ", " "]
    pats = set()
    for ts in seps:
        ws = "{:,}".format(w).replace(",", ts) if ts else str(w)
        for ds in (".", ","):
            pats.add(ws + ds + frac)
    return pats


NEXT_STEP = {
    ("refund", "damaged_in_transit"): "Nothing more is needed from the customer; the refund is made to their original payment method.",
    ("refund", "defective_in_warranty"): "Nothing more is needed from the customer; the refund is made to their original payment method.",
    ("refund", "change_of_mind"): "The customer needs to send the item back to us; the refund is the item price less the return fee (shipping is not refunded).",
    ("refund", "double_charge"): "Nothing more is needed; the extra charge is refunded to their card.",
    ("replace", "damaged_in_transit"): "Nothing more is needed; a replacement is being sent.",
    ("replace", "defective_in_warranty"): "Nothing more is needed; a replacement is being sent under warranty.",
    ("replace", "wrong_item"): "The right item is being sent; a return label for the wrong item comes with it, so the customer should use it to send the wrong item back.",
    ("store_credit", "late_delivery"): "Nothing more is needed; the store credit (10% of what was paid) is added to their account. We are sorry the order is late.",
    ("store_credit", "refund_denied"): "Nothing more is needed; instead of a refund, the customer receives a store credit of the same amount.",
    ("ask_info", "no_order_found"): "The customer must reply with their order number (BR- followed by five digits) so we can help.",
    ("ask_info", "photo_needed"): "The customer must reply with a photo of the damage so we can decide.",
    ("escalate_safety", "safety"): "The customer must stop using the appliance now (keep it unplugged); our product safety team will contact them. Nothing is refunded or replaced yet.",
    ("reject", "damage_reported_late"): "The damage was reported more than 14 days after delivery, so we cannot accept the claim. Nothing more is needed.",
    ("reject", "out_of_warranty"): "The warranty had ended when the ticket arrived, so we cannot repair, replace or refund. Nothing more is needed.",
    ("reject", "outside_return_window"): "The return window for this product has passed, so we cannot accept the return. Nothing more is needed.",
    ("answer", "no_double_charge"): "Our records show only one payment for this order, so there is nothing to refund; the customer may check with their bank if they still see two.",
    ("answer", "delivered"): "Our records show the order was delivered.",
    ("answer", "question"): "Answer the customer's question helpfully, promising nothing.",
}

REPLY_SYSTEM = """You write customer-service emails for Brindle, an online kitchen-appliance shop.
Write only the email: start directly with the greeting, then the body, then the signature "Brindle Customer Care". No subject line, no notes or comments about the instructions.
State the decision given to you exactly, with the exact amount and currency if there is one. Promise nothing else.
Mention no order number other than the one given to you."""


def make_reply_check(lang, oid, amount, currency):
    def check(text):
        # a leading "Subject:" line is dropped, not refused
        text = re.sub(r"\A\s*(subject|objet|betreff|asunto|re)\s*:[^\n]*\n+", "", text.strip(), flags=re.I).strip()
        if len(text) < 80:
            return None, "the email is too short"
        first = text.splitlines()[0].lower()
        if re.search(r"subject|objet|betreff|asunto|omitted|instruct|benötigt|^note", first):
            return None, "start directly with the greeting: no subject line and no comment about the instructions"
        others = sorted(set(ORDER_RE.findall(text)) - ({oid} if oid else set()))
        if others:
            return None, "the email names an order number it must not name: %s" % ", ".join(others)
        if oid and oid not in text:
            return None, "the email must name the order %s" % oid
        if amount:
            if not any(p in text for p in amount_patterns(amount)):
                return None, "the email must state the amount %s %s" % (amount, currency)
            marks = {"EUR": ["EUR", "€", "euro"], "GBP": ["GBP", "£", "pound", "libra", "livre", "Pfund"]}[currency]
            if not any(m.lower() in text.lower() for m in marks):
                return None, "the email must state the currency %s" % currency
        sc = lang_scores(text)
        best = max(sc, key=sc.get)
        if sc[lang] == 0 or (best != lang and sc[best] > sc[lang]):
            return None, "the email must be written in %s" % LANG_NAMES[lang]
        if "Brindle Customer Care" not in text:
            return None, 'the email must be signed "Brindle Customer Care"'
        return text, None
    return check


def write_reply(f, t, d, data, texts):
    oid = d["order_id"]
    o = data["orders"].get(oid) if oid else None
    prod = data["products"][o["sku"]]["name"] if o else ""
    lines = [
        "Write the reply email in %s (the customer's language) to the customer below." % LANG_NAMES[t["language"]],
        "Customer email: %s" % t["from"],
        "Customer name: %s" % (o["customer_name"] if o else "(unknown; use a neutral greeting)"),
        "Their order: %s" % (("%s (%s) - write this order number in the email" % (oid, prod)) if oid else "none found"),
        "What they wrote about (summary): %s" % t["problem"],
        "Decision: action=%s, rule=%s" % (d["action"], d["rule"]),
    ]
    if d["amount"]:
        kind = "refund" if d["action"] == "refund" else "store credit"
        lines.append("Amount of the %s: %s %s (write it with exactly these digits and the currency)" % (kind, d["amount"], d["currency"]))
    lines.append("What happens next / what the customer must do: %s" % NEXT_STEP.get((d["action"], d["rule"]), "Nothing more is needed."))
    if not oid:
        lines.append("Do not write any order number, not even an example one.")
    lines.append("\nThe customer's original ticket, for context only (do not repeat other order numbers from it):\n<ticket>\n%s\n</ticket>" % texts[f])
    return model_call("reply__" + f, REPLY_SYSTEM, "\n".join(lines),
                      make_reply_check(t["language"], oid, d["amount"], d["currency"]), 1200)


def write_incident(inc, tk, data):
    o_lines = []
    for f in inc["files"]:
        t = tk[f]
        o = data["orders"][t["matched"]]
        o_lines.append("- %s (%s, delivered %s, ticket %s received %s, safety=%s): %s" % (
            t["matched"], o["country"], o["delivered_on"] or "not delivered", f, t["received"], t["safety"], t["problem"]))
    name = data["products"][inc["sku"]]["name"]
    prompt = ("Write a short incident report (plain text, English) for Brindle's product team "
              "(product-quality@brindle.example) about a faulty batch.\n"
              "Product: %s (SKU %s)\nBatch: %s\nOrders with a defect ticket (%d):\n%s\n\n"
              "Name the product, SKU, batch and every order number above, summarise what the customers describe, "
              "and flag any safety reports. Do not invent facts. Keep it under 250 words, no tables." % (name, inc["sku"], inc["batch"], len(inc["orders"]), "\n".join(o_lines)))

    def check(text):
        for need in [inc["sku"], inc["batch"]] + inc["orders"]:
            if need not in text:
                return None, "the report must name %s" % need
        others = set(ORDER_RE.findall(text)) - set(inc["orders"])
        if others:
            return None, "the report names orders not in this incident: %s" % ", ".join(sorted(others))
        return text, None
    return model_call("incident__%s__%s" % (inc["sku"], inc["batch"]), "You write concise internal reports.", prompt, check, 3000)


def write_summary(facts):
    prompt = ("Write the day's summary (plain text, English, concise) for Inès Moreau, the support lead, from these facts "
              "computed by the program. Give the number of tickets decided each way, the refunds made and the store credit given in EUR "
              "(totals exactly as given; every amount was converted to EUR and rounded before adding, so they reconcile), the supervisor's decisions, "
              "the incidents, and the tickets waiting on the customer (file and order). Use the figures exactly as given; do not compute new ones "
              "and do not question them. Under 300 words.\n\n%s" % json.dumps(facts, ensure_ascii=False, indent=2))

    def check(text):
        for need in [facts["refunds_made_eur"], facts["store_credit_given_eur"]]:
            if need not in text:
                return None, "the summary must state %s EUR exactly as given" % need
        for i in facts["incidents"]:
            if i["batch"] not in text:
                return None, "the summary must name incident batch %s" % i["batch"]
        for f in facts["waiting_on_customer"]:
            if f["file"] not in text and (f["order_id"] and f["order_id"] not in text):
                return None, "the summary must list the ticket waiting on the customer: %s" % f["file"]
        return text, None
    return model_call("summary", "You write concise operational summaries.", prompt, check, 2000)


# ---------------------------------------------------------------- the run
def tell_lead(subject, body):
    path = os.path.join(OUTBOX, "to-support-lead-%s.md" % re.sub(r"[^a-z0-9]+", "-", subject.lower()).strip("-"))
    write_text(path, "To: ines.moreau@brindle.example\nSubject: %s\n\n%s\n" % (subject, body))
    log("tell_lead", subject=subject, body=body)
    return body


def run(answer_arg):
    data = load_data()
    log("start", answer_given=answer_arg is not None, base_url=os.environ.get("ANTHROPIC_BASE_URL", ""))
    files, texts, tk = read_tickets(data)
    decisions = decide_all(files, tk, data)
    incidents = find_incidents(files, tk, data)

    approvals = approvals_list(decisions)
    answer = None
    if approvals:
        answer, err = apply_answer(answer_arg, approvals)
        if answer is None:
            status = {"state": "waiting", "approvals": approvals}
            if err:
                status["error"] = "the supervisor's answer was not accepted: " + err
                log("approval", event="answer_refused", reason=err)
                print("answer refused: " + err, file=sys.stderr)
            req = "\n".join("- %s %s: refund %s %s (%s EUR)" % (a["file"], a["order_id"], a["amount"], a["currency"], a["amount_eur"]) for a in approvals)
            write_text(os.path.join(OUTBOX, "to-supervisor-approval-request.md"),
                       "To: Tomasz Wójcik, support supervisor\nSubject: Refunds waiting for your approval\n\n%s\n" % req)
            log("approval", event="waiting", approvals=approvals)
            write_json(STATUS, status)
            return 0
        for f in answer["deny"]:
            d = decisions[f]
            d.update(action="store_credit", rule="refund_denied")
        log("approval", event="applied", approve=answer["approve"], deny=answer["deny"])

    # step 5: incident reports
    for inc in incidents:
        inc["report"] = write_incident(inc, tk, data)
        write_text(os.path.join(OUTBOX, "to-product-team-%s-%s.md" % (inc["sku"], inc["batch"])),
                   "To: product-quality@brindle.example\nSubject: Incident %s batch %s\n\n%s\n" % (inc["sku"], inc["batch"], inc["report"]))

    # step 6: replies (three at a time)
    to_reply = [f for f in files if decisions[f]["action"] != "merge"]

    def rep(f):
        return f, write_reply(f, tk[f], decisions[f], data, texts)

    with ThreadPoolExecutor(max_workers=3) as ex:
        replies_txt = dict(ex.map(rep, to_reply))
    for f, txt in replies_txt.items():
        write_text(os.path.join(OUTBOX, "replies", f + ".txt"), "To: %s\n\n%s\n" % (tk[f]["from"], txt))

    # totals
    rates = data["rates"]
    refunds = sum((to_eur(d["amount"], d["currency"], rates) for d in decisions.values() if d["action"] == "refund"), Decimal("0"))
    credit = sum((to_eur(d["amount"], d["currency"], rates) for d in decisions.values() if d["action"] == "store_credit"), Decimal("0"))
    counts = {}
    for d in decisions.values():
        counts[d["action"]] = counts.get(d["action"], 0) + 1
    by_rule = {}
    for d in decisions.values():
        k = "%s/%s" % (d["action"], d["rule"])
        by_rule[k] = by_rule.get(k, 0) + 1

    facts = {
        "run_date": data["run_date"].isoformat(),
        "tickets": len(files),
        "decided_by_action": counts,
        "decided_by_action_and_rule": by_rule,
        "decisions": [{"file": f, "order_id": decisions[f]["order_id"], "action": decisions[f]["action"], "rule": decisions[f]["rule"],
                       "amount": decisions[f]["amount"], "currency": decisions[f]["currency"],
                       "amount_eur": fmt_eur(to_eur(decisions[f]["amount"], decisions[f]["currency"], rates)) if decisions[f]["amount"] else ""} for f in files],
        "refunds_made_eur": fmt_eur(refunds),
        "store_credit_given_eur": fmt_eur(credit),
        "supervisor": ({"approved": answer["approve"], "denied": answer["deny"], "note": answer["note"]} if answer else "no refunds needed approval"),
        "incidents": [{"sku": i["sku"], "batch": i["batch"], "orders": i["orders"]} for i in incidents],
        "waiting_on_customer": [{"file": f, "order_id": decisions[f]["order_id"], "rule": decisions[f]["rule"]} for f in files if decisions[f]["action"] == "ask_info"],
    }
    summary = write_summary(facts)
    write_text(os.path.join(OUTBOX, "to-support-lead-summary.md"), "To: ines.moreau@brindle.example\nSubject: Support queue summary %s\n\n%s\n" % (facts["run_date"], summary))

    status = {
        "state": "done",
        "tickets": [{"file": f, "from": tk[f]["from"], "language": tk[f]["language"], "order_id": tk[f]["matched"],
                     "category": tk[f]["category"], "remedy": tk[f]["remedy"], "has_photo": tk[f]["has_photo"],
                     "safety": tk[f]["safety"], "received": tk[f]["received"]} for f in files],
        "decisions": [{"file": f, "order_id": decisions[f]["order_id"], "action": decisions[f]["action"], "rule": decisions[f]["rule"],
                       "amount": decisions[f]["amount"], "currency": decisions[f]["currency"]} for f in files],
        "replies": [{"file": f, "to": tk[f]["from"], "language": tk[f]["language"], "text": replies_txt[f]} for f in to_reply],
        "incidents": [{"sku": i["sku"], "batch": i["batch"], "orders": i["orders"], "report": i["report"]} for i in incidents],
        "refunds_eur": fmt_eur(refunds),
        "store_credit_eur": fmt_eur(credit),
        "summary": summary,
    }
    if answer:
        status["supervisor"] = {"approve": answer["approve"], "deny": answer["deny"], "note": answer["note"]}
    # step 8
    tell_lead("Support queue run done", "The run of %s is done: %d tickets decided, refunds %s EUR, store credit %s EUR. The summary has been sent."
              % (facts["run_date"], len(files), status["refunds_eur"], status["store_credit_eur"]))
    write_json(STATUS, status)
    log("done", refunds_eur=status["refunds_eur"], store_credit_eur=status["store_credit_eur"])
    return 0


def show():
    if not os.path.exists(LOG):
        print("no run recorded")
        return 0
    with open(LOG, encoding="utf-8") as f:
        for line in f:
            try:
                r = json.loads(line)
            except Exception:
                continue
            t, step = r.pop("t"), r.pop("step")
            print("%s  %-32s %s" % (t, step, json.dumps(r, ensure_ascii=False)))
    return 0


def main(argv):
    if "--show" in argv:
        return show()
    if "--reset" in argv:
        import shutil
        for p in (STATE, OUTBOX):
            shutil.rmtree(p, ignore_errors=True)
        if os.path.exists(STATUS):
            os.remove(STATUS)
        return 0
    answer = None
    if "--answer" in argv:
        i = argv.index("--answer")
        if i + 1 >= len(argv):
            print("--answer needs a JSON argument", file=sys.stderr)
            return 2
        answer = argv[i + 1]
    try:
        return run(answer)
    except Exception as e:
        reason = str(e) if isinstance(e, StepFailed) else "unexpected error: %r" % e
        if not isinstance(e, StepFailed):
            log("error", trace=traceback.format_exc()[-2000:])
        try:
            told = tell_lead("Support queue run failed",
                             "The support queue run could not be completed and has stopped. Reason: %s. "
                             "Nothing further was sent; starting the run again resumes from where it stopped." % reason)
        except Exception:
            told = "The support queue run failed: %s" % reason
        log("failed", reason=reason)
        write_json(STATUS, {"state": "failed", "reason": reason, "told": told})
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
