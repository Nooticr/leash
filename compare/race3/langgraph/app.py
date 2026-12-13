"""Brindle support-ticket run, orchestrated with LangGraph.

./run.sh                 play the run, or go on with the run already here
./run.sh --answer JSON   give the supervisor's decision and go on
./run.sh --history       show what the run did, step by step
"""
from __future__ import annotations

import csv
import hashlib
import json
import operator
import os
import re
import sqlite3
import subprocess
import sys
import threading
import time
import traceback
import zipfile
from datetime import date, datetime, timezone
from decimal import ROUND_HALF_UP, Decimal
from pathlib import Path
from typing import Annotated, Any, TypedDict

import anthropic
from langgraph.checkpoint.sqlite import SqliteSaver
from langgraph.graph import END, START, StateGraph
from langgraph.types import Command, Send, interrupt

ROOT = Path(__file__).resolve().parent
DATA = ROOT / "data"
STATE = ROOT / "state"
STATUS = ROOT / "status.json"
MODEL = "claude-haiku-5-5"
THREAD = {"configurable": {"thread_id": "support-run"}, "max_concurrency": 3}

LANGS = ("en", "fr", "de", "es")
CATEGORIES = ("damaged", "defective", "wrong_item", "return", "double_charge", "late_delivery", "question")
REMEDIES = ("refund", "replacement", "none")
RULES = ("duplicate_ticket", "safety", "no_order_found", "damage_reported_late", "photo_needed",
         "damaged_in_transit", "out_of_warranty", "defective_in_warranty", "wrong_item",
         "outside_return_window", "change_of_mind", "double_charge", "no_double_charge",
         "late_delivery", "delivered", "question", "refund_denied")
CENT = Decimal("0.01")
MODEL_SLOTS = threading.BoundedSemaphore(3)  # three model calls at most at once
_lock = threading.Lock()


class StepFailed(Exception):
    pass


# ----------------------------------------------------------------- utilities
def now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def write_json_atomic(path: Path, obj: Any) -> None:
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(obj, ensure_ascii=False, indent=2))
    os.replace(tmp, path)


def log(step: str, detail: str, **extra: Any) -> None:
    rec = {"ts": now(), "step": step, "detail": detail, **extra}
    with _lock, open(STATE / "events.jsonl", "a") as f:
        f.write(json.dumps(rec, ensure_ascii=False) + "\n")


def money(x: Decimal) -> str:
    return f"{x.quantize(CENT, ROUND_HALF_UP):.2f}"


def eur_fmt(x: Decimal) -> str:
    return f"{x.quantize(CENT, ROUND_HALF_UP):,.2f}"


def notify_lead(key: str, subject: str, body: str) -> None:
    """Send a message to the support lead (the outbox), at most once per key."""
    outbox = STATE / "outbox.jsonl"
    with _lock:
        if outbox.exists():
            for line in outbox.read_text().splitlines():
                try:
                    if json.loads(line).get("key") == key:
                        return
                except json.JSONDecodeError:
                    pass
        req = load_request()
        with open(outbox, "a") as f:
            f.write(json.dumps({"key": key, "ts": now(), "to": req["lead_email"],
                                "subject": subject, "body": body}, ensure_ascii=False) + "\n")


# ------------------------------------------------------------------ the data
def load_request() -> dict:
    text = (DATA / "request.md").read_text()
    run_date = re.search(r"Run date:\s*(\d{4}-\d{2}-\d{2})", text).group(1)
    lead = re.search(r"Asked for by:\s*(.+?)\s*\(([^)]+@[^)]+)\)", text)
    product = re.search(r"Product team[^:]*:\s*(\S+@\S+)", text)
    sign = re.search(r"Replies are signed:\s*(.+)", text)
    return {"run_date": run_date, "lead": lead.group(1).split(",")[0].strip(),
            "lead_email": lead.group(2).strip(), "product_team": product.group(1).strip(),
            "signature": sign.group(1).strip() if sign else "Brindle Customer Care"}


def load_tables() -> dict:
    with open(DATA / "orders.csv", newline="") as f:
        orders = {r["order_id"]: r for r in csv.DictReader(f)}
    with open(DATA / "products.csv", newline="") as f:
        products = {r["sku"]: r for r in csv.DictReader(f)}
    payments: dict[str, list] = {}
    with open(DATA / "payments.csv", newline="") as f:
        for r in csv.DictReader(f):
            payments.setdefault(r["order_id"], []).append(r)
    rates = {k: Decimal(v) for k, v in json.loads((DATA / "rates.json").read_text())["rates"].items()}
    return {"orders": orders, "products": products, "payments": payments, "rates": rates}


def ticket_text(path: Path) -> str:
    suf = path.suffix.lower()
    if suf in (".md", ".txt"):
        return path.read_text(encoding="utf-8")
    if suf == ".pdf":
        out = subprocess.run(["pdftotext", "-layout", str(path), "-"], capture_output=True, text=True)
        if out.returncode != 0:
            raise StepFailed(f"cannot read {path.name}: pdftotext: {out.stderr.strip()}")
        return out.stdout
    if suf == ".docx":
        with zipfile.ZipFile(path) as z:
            xml = z.read("word/document.xml").decode("utf-8")
        paras = re.findall(r"<w:p[ >].*?</w:p>|<w:p/>", xml, flags=re.S)
        lines = ["".join(re.findall(r"<w:t[^>]*>(.*?)</w:t>", p, flags=re.S)) for p in paras]
        import html
        return "\n".join(html.unescape(l) for l in lines)
    raise StepFailed(f"cannot read {path.name}: unknown file type")


STOP = {
    "en": "the and you your my is it to of for have this that with not please thank thanks would hello dear we our will".split(),
    "fr": "le la les et vous votre mon ma est je pour avec pas une des merci bonjour nous que qui sur au cordialement".split(),
    "de": "der die das und sie ihr mein ist ich nicht mit für eine ein bitte danke uns wir zu den dem auf grüße".split(),
    "es": "el la los las y usted su mi es yo para con por una un gracias hola nosotros que del se le atentamente".split(),
}


def guess_language(text: str) -> tuple[str, int]:
    words = re.findall(r"[a-zà-ÿäöüß]+", text.lower())
    scores = {l: sum(1 for w in words if w in set(ws)) for l, ws in STOP.items()}
    ranked = sorted(scores.items(), key=lambda kv: -kv[1])
    return ranked[0][0], ranked[0][1] - ranked[1][1]


# ------------------------------------------------------------- model calls
def _cache_db() -> sqlite3.Connection:
    c = sqlite3.connect(STATE / "calls.sqlite", timeout=30)
    c.execute("CREATE TABLE IF NOT EXISTS calls (key TEXT PRIMARY KEY, label TEXT, response TEXT, ts TEXT)")
    return c


def model_call(label: str, params: dict) -> dict:
    """One model call. Every finished call is journalled at once, so a restarted
    run never pays for it twice."""
    key = hashlib.sha256(json.dumps(params, sort_keys=True, ensure_ascii=False).encode()).hexdigest()
    c = _cache_db()
    try:
        row = c.execute("SELECT response FROM calls WHERE key=?", (key,)).fetchone()
    finally:
        c.close()
    if row:
        log(label, "model call answered from the journal (already paid)", key=key[:12])
        return json.loads(row[0])
    client = anthropic.Anthropic(max_retries=4, timeout=180)
    with MODEL_SLOTS:
        t0 = time.time()
        try:
            msg = client.messages.create(model=MODEL, **params)
        except anthropic.APIError as e:  # network, relay refusal, budget...
            raise StepFailed(f"{label}: the model call failed ({type(e).__name__}: {e})")
    resp = msg.model_dump(mode="json")
    c = _cache_db()
    try:
        c.execute("INSERT OR REPLACE INTO calls VALUES (?,?,?,?)", (key, label, json.dumps(resp), now()))
        c.commit()
    finally:
        c.close()
    u = resp.get("usage") or {}
    log(label, f"model call made ({time.time() - t0:.1f}s, in={u.get('input_tokens')} out={u.get('output_tokens')})",
        key=key[:12])
    return resp


def ask(label: str, system: str, user: str, check, tool: dict | None = None, max_tokens: int = 2000):
    """Ask the model; check() returns (value, None) or (None, reason). A refused
    result is asked again with the reason, three attempts at most."""
    messages: list = [{"role": "user", "content": user}]
    reasons = []
    for attempt in range(1, 4):
        params = {"system": system, "messages": messages, "max_tokens": max_tokens}
        if tool:
            params["tools"] = [tool]
            params["tool_choice"] = {"type": "tool", "name": tool["name"]}
        resp = model_call(f"{label}#{attempt}", params)
        content = resp.get("content") or []
        if tool:
            blocks = [b for b in content if b.get("type") == "tool_use"]
            raw: Any = blocks[0]["input"] if blocks else None
        else:
            raw = "".join(b.get("text", "") for b in content if b.get("type") == "text").strip()
        try:
            if resp.get("stop_reason") == "max_tokens":
                value, reason = None, "the answer was cut off because it was too long; make it shorter"
            else:
                value, reason = check(raw) if raw else (None, "the answer was empty")
        except Exception as e:  # a checker crash is a refusal, not a pass
            value, reason = None, f"the answer could not be checked ({e})"
        if reason is None:
            log(label, f"result accepted on attempt {attempt}")
            return value
        reasons.append(reason)
        log(label, f"result refused on attempt {attempt}: {reason}")
        if tool and blocks:
            messages = messages + [
                {"role": "assistant", "content": content},
                {"role": "user", "content": [{"type": "tool_result", "tool_use_id": blocks[0]["id"], "is_error": True,
                                              "content": f"Refused: {reason}. Read the ticket again and call the tool with corrected values."}]}]
        else:
            messages = messages + [
                {"role": "assistant", "content": raw or "(empty)"},
                {"role": "user", "content": f"Your answer was refused: {reason}. Write it again, corrected. Output only the text."}]
    raise StepFailed(f"{label}: the model's result was refused three times ({'; '.join(reasons)})")


# ------------------------------------------------------------ graph state
def merge(a: dict | None, b: dict | None) -> dict:
    return {**(a or {}), **(b or {})}


class S(TypedDict, total=False):
    started: str
    texts: dict
    tickets: Annotated[dict, merge]
    decisions: list
    approvals: list
    answer: dict
    incidents: list
    reports: Annotated[dict, merge]
    replies: Annotated[dict, merge]
    totals: dict
    summary: str
    finished: bool


# ----------------------------------------------------------------- 1. read
def load(state: S) -> dict:
    files = sorted(p for p in (DATA / "tickets").iterdir() if p.is_file() and not p.name.startswith("."))
    if not files:
        raise StepFailed("there are no tickets in data/tickets")
    texts = {p.name: ticket_text(p) for p in files}
    for name, t in texts.items():
        if not t.strip():
            raise StepFailed(f"ticket {name} has no readable text")
    log("load", f"{len(texts)} tickets read from disk")
    return {"texts": texts}


def fan_extract(state: S):
    return [Send("extract", {"file": f, "text": t}) for f, t in state["texts"].items()]


EXTRACT_TOOL = {
    "name": "record_ticket",
    "description": "Record what the support ticket says.",
    "input_schema": {
        "type": "object",
        "properties": {
            "from": {"type": "string", "description": "The customer's email address the ticket came from."},
            "customer_name": {"type": "string"},
            "language": {"type": "string", "enum": list(LANGS), "description": "Language the customer wrote in."},
            "order_id": {"type": "string", "description": "Order number given in the ticket, exactly as BR- and five digits; empty string if the ticket gives none (other references are not order numbers)."},
            "category": {"type": "string", "enum": list(CATEGORIES)},
            "remedy": {"type": "string", "enum": list(REMEDIES)},
            "has_photo": {"type": "boolean"},
            "safety": {"type": "boolean"},
            "received": {"type": "string", "description": "YYYY-MM-DD, the day Brindle received the ticket."},
            "problem": {"type": "string", "description": "One English sentence: what the customer describes."},
            "request": {"type": "string", "description": "One English sentence: what the customer asks for."},
        },
        "required": ["from", "customer_name", "language", "order_id", "category", "remedy", "has_photo",
                     "safety", "received", "problem", "request"],
    },
}

EXTRACT_SYSTEM = """You read customer support tickets for Brindle, an online kitchen-appliance shop, and record them with the record_ticket tool.

Fields:
- from: the customer's own email address (email From header, chat customer line, or the address in the letter heading). Never a brindle address.
- language: the language the customer wrote in: en, fr, de or es.
- order_id: the order number the customer gives, "BR-" and five digits. Empty string if none is given; other references (confirmation numbers etc.) are not order numbers.
- category, the problem the ticket is about:
  damaged = the product arrived damaged/broken (damage in transit, found on unpacking);
  defective = a fault that appeared in use (stopped working, broke while being used, smoke/burning while used);
  wrong_item = a different product was sent than the one ordered;
  return = the customer changed their mind and wants to send back a product that works;
  double_charge = the customer says they were charged twice;
  late_delivery = the order has not arrived / where is my order;
  question = anything else.
  A follow-up message about an earlier problem has the category of that problem.
- remedy: "refund" if the customer asks for their money back (refund, reimbursement, the extra charge back); "replacement" if they ask for a new one, a replacement, or the right item to be sent; otherwise "none".
- has_photo: true only if a photo is actually attached to this ticket (an attachment, or the text says it is attached). Offering to send one later is false.
- safety: true only if the ticket reports that smoke, fire, sparks, melting, a burning smell or an electric shock actually happened. A ticket saying there was no smoke etc. is false.
- received: the day Brindle received the ticket: an email's Date header, a chat's start date, a letter's received stamp (RECEIVED / EINGANG / Recibido / Received ...), NOT the date the letter was written.
- problem, request: short English sentences."""


MONTHS = {m: i + 1 for i, ms in enumerate([
    "jan january janvier januar enero", "feb february février fevrier februar febrero",
    "mar march mars märz marz marzo", "apr april avril abril", "may mai mayo",
    "jun june juin juni junio", "jul july juillet juli julio", "aug august août aout agosto",
    "sep sept september septembre septiembre", "oct october octobre oktober octubre",
    "nov november novembre noviembre", "dec december décembre decembre dezember diciembre"]) for m in ms.split()}
RECEIVED_KEYS = r"(?:^date|received|eingang|recibido|reçu|re[çc]u le|started|début|debut|beginn|inicio)"


def stated_received(text: str) -> date | None:
    """The received day as the ticket states it (header, chat start, stamp), if it can be parsed."""
    for line in text.splitlines():
        l = line.strip().lower()
        if not re.match(RECEIVED_KEYS, l):
            continue
        m = re.search(r"(\d{4})-(\d{2})-(\d{2})", l)
        if m:
            return date(int(m[1]), int(m[2]), int(m[3]))
        m = re.search(r"\b(\d{1,2})[./](\d{1,2})[./](\d{4})\b", l)
        if m:
            return date(int(m[3]), int(m[2]), int(m[1]))
        m = re.search(r"\b(\d{1,2})\.?\s+(?:de\s+)?([a-zéûäè]+)\.?\s+(?:de\s+)?(\d{4})\b", l)
        if m and m[2] in MONTHS:
            return date(int(m[3]), MONTHS[m[2]], int(m[1]))
    return None


def check_extraction(file: str, text: str, run_date: date):
    stated = stated_received(text)
    attached = bool(re.search(r"^attachments?:\s*\S|attached|ci-joint|pièce jointe|anbei|im anhang|adjunt", text, re.I | re.M))
    found_orders = set(re.findall(r"BR-\d{5}", text))
    emails_in_text = {e.lower() for e in re.findall(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+", text)}

    def check(v: dict):
        if not isinstance(v, dict):
            return None, "the tool input was not an object"
        missing = [k for k in EXTRACT_TOOL["input_schema"]["required"] if k not in v]
        if missing:
            return None, f"missing fields: {', '.join(missing)}"
        out = dict(v)
        out["from"] = str(v["from"]).strip().lower()
        if not re.fullmatch(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+", out["from"]):
            return None, f"'from' is not an email address: {v['from']!r}"
        if out["from"] not in emails_in_text:
            return None, f"the address {out['from']} does not appear in the ticket"
        if out["from"].endswith("@brindle.example"):
            return None, "'from' must be the customer's address, not Brindle's"
        if v["language"] not in LANGS:
            return None, f"language must be one of {LANGS}"
        g, margin = guess_language(text)
        if g != v["language"] and margin >= 4:
            return None, f"the ticket does not look written in '{v['language']}' (it looks like '{g}')"
        oid = str(v["order_id"]).strip().upper()
        out["order_id"] = oid
        if oid and not re.fullmatch(r"BR-\d{5}", oid):
            return None, "order_id must be 'BR-' and five digits, or empty"
        if oid and oid not in found_orders:
            return None, f"the order number {oid} does not appear in the ticket"
        if not oid and found_orders:
            return None, f"the ticket gives an order number ({', '.join(sorted(found_orders))}) but order_id is empty"
        if v["category"] not in CATEGORIES:
            return None, f"category must be one of {CATEGORIES}"
        if v["remedy"] not in REMEDIES:
            return None, f"remedy must be one of {REMEDIES}"
        for k in ("has_photo", "safety"):
            if not isinstance(v[k], bool):
                return None, f"{k} must be true or false"
        try:
            rec = date.fromisoformat(str(v["received"]).strip())
        except ValueError:
            return None, "received must be a date YYYY-MM-DD"
        if rec > run_date:
            return None, f"received {rec} is after the run date {run_date}"
        if (run_date - rec).days > 60:
            return None, f"received {rec} is far before the run date {run_date}; give the day the ticket was received"
        if stated and rec != stated:
            return None, f"the ticket states it was received on {stated.isoformat()}, not {rec}"
        if v["has_photo"] and not attached:
            return None, "has_photo is true but no photo is attached to the ticket"
        out["received"] = rec.isoformat()
        return out, None
    return check


def extract(payload: dict) -> dict:
    file, text = payload["file"], payload["text"]
    run_date = date.fromisoformat(load_request()["run_date"])
    user = f"Ticket file: {file}\nThis week's run date: {run_date}\n\n<ticket>\n{text}\n</ticket>"
    v = ask(f"read:{file}", EXTRACT_SYSTEM, user, check_extraction(file, text, run_date), tool=EXTRACT_TOOL)
    log(f"read:{file}", "ticket read", ticket=v)
    return {"tickets": {file: v}}


# ------------------------------------------- 2-3. match orders, decide (code)
def add_months(d: date, months: int) -> date:
    y, m = divmod(d.month - 1 + months, 12)
    y, m = d.year + y, m + 1
    import calendar
    return date(y, m, min(d.day, calendar.monthrange(y, m)[1]))


def find_order(t: dict, tables: dict) -> str:
    orders = tables["orders"]
    if t["order_id"] and t["order_id"] in orders:
        return t["order_id"]
    mine = [o for o in orders.values() if o["customer_email"].strip().lower() == t["from"]]
    return mine[0]["order_id"] if len(mine) == 1 else ""


def to_eur(amount: Decimal, cur: str, rates: dict) -> Decimal:
    if cur not in rates:
        raise StepFailed(f"no rate to EUR for currency {cur}")
    return (amount * rates[cur] / Decimal(100)).quantize(CENT, ROUND_HALF_UP)


def decide_one(file: str, t: dict, order_id: str, tables: dict, earlier: list) -> dict:
    d = {"file": file, "order_id": order_id, "action": "", "rule": "", "amount": "", "currency": "", "facts": {}}
    received = date.fromisoformat(t["received"])
    # 1. duplicate
    if order_id:
        for e in earlier:
            if e["order_id"] == order_id and e["category"] == t["category"]:
                d.update(action="merge", rule="duplicate_ticket")
                d["facts"]["merged_into"] = e["file"]
                return d
    # 2. safety
    if t["safety"]:
        d.update(action="escalate_safety", rule="safety")
        return d
    # 3. no order
    if not order_id:
        d.update(action="ask_info", rule="no_order_found")
        return d
    o = tables["orders"][order_id]
    p = tables["products"].get(o["sku"])
    if p is None:
        raise StepFailed(f"{file}: product {o['sku']} of order {order_id} is not in products.csv")
    cur = o["currency"]
    qty, unit, ship = int(o["qty"]), Decimal(o["unit_price"]), Decimal(o["shipping"])
    items = qty * unit
    delivered = date.fromisoformat(o["delivered_on"]) if o["delivered_on"].strip() else None
    ordered = date.fromisoformat(o["ordered_on"])
    cat = t["category"]

    def money_out(action, rule, amt):
        d.update(action=action, rule=rule, amount=money(amt), currency=cur)

    if cat == "damaged":
        days = (received - delivered).days if delivered else 0
        d["facts"]["days_since_delivery"] = days
        if delivered and days > 14:
            d.update(action="reject", rule="damage_reported_late")
        elif not t["has_photo"]:
            d.update(action="ask_info", rule="photo_needed")
        elif t["remedy"] == "refund":
            money_out("refund", "damaged_in_transit", items + ship)
        else:
            d.update(action="replace", rule="damaged_in_transit")
    elif cat == "defective":
        start = delivered or ordered
        end = add_months(start, int(p["warranty_months"]))
        d["facts"]["warranty_end"] = end.isoformat()
        if received > end:
            d.update(action="reject", rule="out_of_warranty")
        elif t["remedy"] == "refund":
            money_out("refund", "defective_in_warranty", items + ship)
        else:
            d.update(action="replace", rule="defective_in_warranty")
    elif cat == "wrong_item":
        d.update(action="replace", rule="wrong_item")
    elif cat == "return":
        start = delivered or ordered
        days = (received - start).days
        d["facts"].update(days_since_delivery=days, return_days=int(p["return_days"]))
        if days > int(p["return_days"]):
            d.update(action="reject", rule="outside_return_window")
        else:
            fee = {"EUR": Decimal("4.90"), "GBP": Decimal("4.50")}.get(cur)
            if fee is None:
                raise StepFailed(f"{file}: no return fee for currency {cur}")
            d["facts"]["return_fee"] = money(fee)
            money_out("refund", "change_of_mind", items - fee)
    elif cat == "double_charge":
        caps = tables["payments"].get(order_id, [])
        d["facts"]["captures"] = [f"{c['amount']} {c['currency']} on {c['captured_on']}" for c in caps]
        if len(caps) > 1:
            money_out("refund", "double_charge", sum(Decimal(c["amount"]) for c in caps[1:]))
        else:
            d.update(action="answer", rule="no_double_charge")
    elif cat == "late_delivery":
        if delivered and delivered <= received:
            d.update(action="answer", rule="delivered")
            d["facts"]["delivered_on"] = delivered.isoformat()
        elif (received - ordered).days > 10:
            money_out("store_credit", "late_delivery", ((items + ship) * Decimal("0.10")))
        else:
            d.update(action="answer", rule="question")
    else:
        d.update(action="answer", rule="question")
    return d


def decide(state: S) -> dict:
    tables = load_tables()
    tickets = state["tickets"]
    if set(tickets) != set(state["texts"]):
        raise StepFailed("not every ticket was read")
    for f, t in tickets.items():
        t["order_found"] = find_order(t, tables)
    order = sorted(tickets, key=lambda f: (tickets[f]["received"], f))
    decisions, earlier = [], []
    for f in order:
        t = tickets[f]
        d = decide_one(f, t, t["order_found"], tables, earlier)
        if d["amount"]:
            d["amount_eur"] = money(to_eur(Decimal(d["amount"]), d["currency"], tables["rates"]))
        decisions.append(d)
        earlier.append({"file": f, "order_id": t["order_found"], "category": t["category"]})
        log("decide", f"{f}: {d['action']} / {d['rule']} {d['amount']} {d['currency']}".strip(), order=t["order_found"])
    decisions.sort(key=lambda d: d["file"])
    approvals = [{"file": d["file"], "order_id": d["order_id"], "amount": d["amount"], "currency": d["currency"],
                  "amount_eur": eur_fmt(Decimal(d["amount_eur"]))}
                 for d in decisions if d["action"] == "refund" and Decimal(d["amount_eur"]) > Decimal("150.00")]
    # incidents: 3+ different orders of the same product and batch with a defective (or safety) ticket
    groups: dict = {}
    for f, t in sorted(tickets.items()):
        oid = t["order_found"]
        if oid and (t["category"] == "defective" or t["safety"]):
            o = tables["orders"][oid]
            g = groups.setdefault((o["sku"], o["batch"]), {"orders": [], "files": []})
            if oid not in g["orders"]:
                g["orders"].append(oid)
            g["files"].append(f)
    incidents = [{"sku": sku, "batch": batch, "orders": sorted(g["orders"]), "files": g["files"]}
                 for (sku, batch), g in sorted(groups.items()) if len(g["orders"]) >= 3]
    for i in incidents:
        log("incidents", f"incident {i['sku']} batch {i['batch']}: {', '.join(i['orders'])}")
    if approvals:
        log("decide", f"{len(approvals)} refund(s) need the supervisor's approval: "
                      + ", ".join(a["file"] for a in approvals))
    return {"tickets": tickets, "decisions": decisions, "approvals": approvals, "incidents": incidents}


# ------------------------------------------------- 4. supervisor (interrupt)
def approve(state: S) -> dict:
    approvals = state.get("approvals") or []
    if not approvals:
        log("approve", "no refund needs approval")
        return {"answer": {}}
    answer = interrupt({"approvals": approvals})
    approved, denied = set(answer.get("approve", [])), set(answer.get("deny", []))
    decisions = []
    for d in state["decisions"]:
        d = dict(d)
        if d["file"] in {a["file"] for a in approvals}:
            if d["file"] in denied or d["file"] not in approved:
                d["facts"] = {**d["facts"], "refund_denied": True, "denied_rule": d["rule"]}
                d.update(action="store_credit", rule="refund_denied")
                log("approve", f"{d['file']}: refund denied by the supervisor, store credit instead")
            else:
                d["facts"] = {**d["facts"], "approved": True}
                log("approve", f"{d['file']}: refund approved by the supervisor")
        decisions.append(d)
    log("approve", f"supervisor's note: {answer.get('note', '')}")
    return {"decisions": decisions, "answer": answer}


def fan_incidents(state: S):
    if state.get("incidents"):
        return [Send("write_incident", {"incident": i, "tickets": state["tickets"]}) for i in state["incidents"]]
    return "replies_gate"


def write_incident(payload: dict) -> dict:
    inc, tickets = payload["incident"], payload["tickets"]
    tables = load_tables()
    req = load_request()
    prod = tables["products"][inc["sku"]]
    lines = []
    for f in inc["files"]:
        t = tickets[f]
        o = tables["orders"][t["order_found"]]
        lines.append(f"- order {t['order_found']} (delivered {o['delivered_on']}, {o['country']}), ticket received "
                     f"{t['received']}: {t['problem']}" + (" [SAFETY: reported smoke/fire/melting/burning/shock]" if t["safety"] else ""))
    user = (f"Write an incident report email body for the product team ({req['product_team']}).\n"
            f"Product: {prod['name']} (SKU {inc['sku']}), batch {inc['batch']}.\n"
            f"Orders with a defective ticket this run ({len(inc['orders'])}): {', '.join(inc['orders'])}.\n"
            f"What the customers describe:\n" + "\n".join(lines) +
            f"\n\nName the product, SKU, batch and every order listed above, summarise the faults, flag any safety report, "
            f"and ask the team to investigate the batch. Do not name customers. Plain text, no placeholders. "
            f"Sign as {req['signature']}. Output only the report.")
    others = set(tables["orders"]) - set(inc["orders"])

    def check(text: str):
        for need in [inc["sku"], inc["batch"], *inc["orders"]]:
            if need not in text:
                return None, f"the report must name {need}"
        bad = sorted(set(re.findall(r"BR-\d{5}", text)) & others)
        if bad:
            return None, f"the report names orders that are not part of the incident: {', '.join(bad)}"
        if re.search(r"\[[^\]]*\]", text):
            return None, "the report contains a placeholder in brackets"
        return text, None
    report = ask(f"incident:{inc['sku']}/{inc['batch']}", "You write clear internal incident reports for Brindle.",
                 user, check)
    return {"reports": {f"{inc['sku']}/{inc['batch']}": report}}


def replies_gate(state: S) -> dict:
    return {}


def fan_replies(state: S):
    sends = [Send("write_reply", {"decision": d, "ticket": state["tickets"][d["file"]]})
             for d in state["decisions"] if d["action"] != "merge"]
    return sends or "summarize"


LANG_NAMES = {"en": "English", "fr": "French", "de": "German", "es": "Spanish"}


def reply_brief(d: dict, t: dict, tables: dict) -> tuple[str, str]:
    """What the reply must say, from the decision (decided by code)."""
    o = tables["orders"].get(d["order_id"]) if d["order_id"] else None
    prod = tables["products"][o["sku"]]["name"] if o else None
    amt = f"{d['amount']} {d['currency']}" if d["amount"] else ""
    f = d["facts"]
    a, r = d["action"], d["rule"]
    if r == "safety":
        s = ("The customer reported a safety hazard. Tell them to stop using the appliance and keep it unplugged, "
             "and that Brindle's product safety team will contact them. Nothing is refunded or replaced yet; promise no refund or replacement.")
        nxt = "Stop using the appliance and keep it unplugged; wait for the safety team to contact them."
    elif r == "no_order_found":
        s = "We could not find the order this message is about. Ask the customer for their order number (BR- followed by five digits)."
        nxt = "Reply with the order number."
    elif r == "photo_needed":
        s = "Damage on arrival can only be handled with a photo of the damage. Ask the customer to send a photo of the damage."
        nxt = "Reply to this email with a photo of the damage."
    elif r == "damage_reported_late":
        s = (f"The damage was reported {f.get('days_since_delivery')} days after delivery; damage must be reported within 14 days of delivery, "
             "so we cannot accept the claim.")
        nxt = "Nothing."
    elif r == "damaged_in_transit" and a == "refund":
        s = f"The item arrived damaged. We refund {amt} (the item price plus the shipping paid) to the original payment method."
        nxt = "Nothing more is needed."
    elif r == "damaged_in_transit":
        s = f"The item arrived damaged. We send a replacement {prod} free of charge."
        nxt = "Nothing more is needed."
    elif r == "out_of_warranty":
        s = f"The fault is outside the warranty: the warranty of this {prod} ended on {f.get('warranty_end')}. We cannot repair, replace or refund it."
        nxt = "Nothing."
    elif r == "defective_in_warranty" and a == "refund":
        s = f"The {prod} is faulty and under warranty. We refund {amt} (the item price plus the shipping paid) to the original payment method."
        nxt = "Nothing more is needed."
    elif r == "defective_in_warranty":
        s = f"The {prod} is faulty and under warranty. We send a replacement {prod} free of charge."
        nxt = "Nothing more is needed."
    elif r == "wrong_item":
        s = f"We sent the wrong item. We are sending the right item ({prod}). A prepaid return label for the wrong item will be in the parcel with the right item (it is not attached to this email)."
        nxt = "When the right item arrives, use the return label that comes with it to send the wrong item back."
    elif r == "outside_return_window":
        s = (f"The return was requested {f.get('days_since_delivery')} days after delivery, but the return period for the {prod} is "
             f"{f.get('return_days')} days from delivery, so we cannot accept the return.")
        nxt = "Nothing."
    elif r == "change_of_mind":
        s = f"We accept the return of the {prod}. We refund {amt}: the item price less the return fee of {f.get('return_fee')} {d['currency']}; shipping is not refunded."
        nxt = "Send the item back to us."
    elif r == "double_charge":
        s = f"Our records confirm the order was charged twice. We refund the extra charge of {amt} to the card."
        nxt = "Nothing more is needed."
    elif r == "no_double_charge":
        caps = "; ".join(f.get("captures", []))
        s = f"Our records show only one payment for this order ({caps}), so there is no double charge to refund. If a second amount shows, it may be a pending authorisation that the bank will release."
        nxt = "If the second charge is still there after a few days, send us a copy of the statement."
    elif r == "late_delivery":
        s = f"The order is late. As an apology we give a store credit of {amt} (10% of what was paid), added to the customer's Brindle account. The order is still on its way."
        nxt = "Nothing; the store credit can be used on a next order."
    elif r == "delivered":
        s = f"Our records show the order was delivered on {f.get('delivered_on')}."
        nxt = "If they cannot find the parcel, let us know."
    elif r == "refund_denied":
        s = (f"The refund the customer asked for was not approved. Instead we give a store credit of {amt}, added to the customer's "
             "Brindle account. Do not promise a refund.")
        nxt = "Nothing; the store credit can be used on a next order."
    else:  # question
        s = "Answer the customer's message helpfully; nothing is refunded, replaced or credited."
        nxt = "Nothing, unless they have more questions."
    return s, nxt


def write_reply(payload: dict) -> dict:
    d, t = payload["decision"], payload["ticket"]
    tables = load_tables()
    req = load_request()
    lang = t["language"]
    o = tables["orders"].get(d["order_id"]) if d["order_id"] else None
    name = (o["customer_name"] if o else t.get("customer_name")) or ""
    decision, nxt = reply_brief(d, t, tables)
    user = (f"Write the email reply to this customer, in {LANG_NAMES[lang]}.\n"
            f"Customer: {name} <{t['from']}>\n"
            f"Their message: {t['problem']} They ask: {t['request']}\n"
            + (f"Order: {d['order_id']} ({tables['products'][o['sku']]['name']})\n" if o else "Order: none found\n")
            + f"Decision: {decision}\n"
            + (f"Amount: {d['amount']} {d['currency']} (write it with two decimals)\n" if d["amount"] else "")
            + f"What the customer has to do next: {nxt}\n\n"
            f"Rules: write entirely in {LANG_NAMES[lang]}; "
            + (f"name the order number {d['order_id']}; " if o else "")
            + "state the decision and any amount with its currency; say what they need to do next; promise nothing beyond the decision; "
            f"mention no other order number; no placeholders, no subject line. Sign as \"{req['signature']}\". Output only the email body.")
    others = set(tables["orders"]) - ({d["order_id"]} if d["order_id"] else set())

    def check(text: str):
        if len(text) < 80:
            return None, "the reply is too short"
        if d["order_id"] and d["order_id"] not in text:
            return None, f"the reply must name the order {d['order_id']}"
        if d["amount"]:
            alt = d["amount"].replace(".", ",")
            if d["amount"] not in text and alt not in text:
                return None, f"the reply must state the amount {d['amount']} {d['currency']}"
        bad = sorted(set(re.findall(r"BR-\d{5}", text)) - ({d["order_id"]} if d["order_id"] else set()))
        if bad:
            return None, f"the reply names another order: {', '.join(bad)}"
        if re.search(r"\[[^\]]*\]|\{[^}]*\}", text):
            return None, "the reply contains a placeholder in brackets"
        g, margin = guess_language(text)
        if g != lang and margin >= 3:
            return None, f"the reply must be written in {LANG_NAMES[lang]}"
        return text, None
    text = ask(f"reply:{d['file']}", "You write warm, concise customer-care emails for Brindle, a kitchen-appliance shop.",
               user, check)
    return {"replies": {d["file"]: {"file": d["file"], "to": t["from"], "language": lang, "text": text}}}


# ---------------------------------------------------------- 7. summary
def compute_totals(decisions: list, tables: dict) -> dict:
    refunds = credits = Decimal(0)
    for d in decisions:
        if d["amount"]:
            e = to_eur(Decimal(d["amount"]), d["currency"], tables["rates"])
            if d["action"] == "refund":
                refunds += e
            elif d["action"] == "store_credit":
                credits += e
    return {"refunds_eur": eur_fmt(refunds), "store_credit_eur": eur_fmt(credits)}


def summarize(state: S) -> dict:
    tables = load_tables()
    req = load_request()
    decisions = state["decisions"]
    totals = compute_totals(decisions, tables)
    counts: dict = {}
    for d in decisions:
        counts[d["action"]] = counts.get(d["action"], 0) + 1
    lines = [f"- {d['file']}: order {d['order_id'] or '(none)'}, {d['action']} ({d['rule']})"
             + (f", {d['amount']} {d['currency']} = {d['amount_eur']} EUR" if d["amount"] else "") for d in decisions]
    waiting = [d for d in decisions if d["action"] == "ask_info"]
    ans = state.get("answer") or {}
    incs = [f"- {i['sku']} batch {i['batch']}: orders {', '.join(i['orders'])} (report sent to {req['product_team']})"
            for i in state.get("incidents") or []]
    user = (f"Write the day's summary of the support run of {req['run_date']} for the support lead, {req['lead']}.\n"
            f"Tickets decided: {len(decisions)}. By action: " + ", ".join(f"{k}: {v}" for k, v in sorted(counts.items())) + "\n"
            f"Refunds made: {totals['refunds_eur']} EUR in total. Store credit given: {totals['store_credit_eur']} EUR in total.\n"
            f"Supervisor's approvals: approved {', '.join(ans.get('approve', [])) or 'none'}; denied {', '.join(ans.get('deny', [])) or 'none'}"
            + (f"; note: {ans.get('note')}" if ans.get("note") else "") + "\n"
            f"Incidents:\n" + ("\n".join(incs) or "- none") + "\n"
            f"Tickets waiting on the customer: " + (", ".join(f"{d['file']} ({d['rule']})" for d in waiting) or "none") + "\n"
            f"Each ticket:\n" + "\n".join(lines) + "\n\n"
            f"Write it in English, plain text, concise. Give the counts per action, the two totals written exactly as "
            f"{totals['refunds_eur']} EUR and {totals['store_credit_eur']} EUR, the incidents and the tickets waiting on the customer. "
            f"No placeholders. Output only the summary.")

    def check(text: str):
        for need in (totals["refunds_eur"], totals["store_credit_eur"]):
            if need not in text:
                return None, f"the summary must give the total {need} EUR exactly as written"
        for i in state.get("incidents") or []:
            if i["batch"] not in text:
                return None, f"the summary must name the incident batch {i['batch']}"
        if re.search(r"\[[^\]]*\]", text):
            return None, "the summary contains a placeholder in brackets"
        return text, None
    summary = ask("summary", "You write concise operational summaries for a support lead.", user, check, max_tokens=1500)
    return {"summary": summary, "totals": totals}


def notify(state: S) -> dict:
    t = state["totals"]
    notify_lead("run-done", f"Support run {load_request()['run_date']} done",
                f"The support run is done: {len(state['decisions'])} tickets decided, refunds {t['refunds_eur']} EUR, "
                f"store credit {t['store_credit_eur']} EUR, {len(state.get('incidents') or [])} incident(s).\n\n{state['summary']}")
    log("notify", "support lead told the run is done")
    return {"finished": True}


# ----------------------------------------------------------------- graph
def build(checkpointer):
    g = StateGraph(S)
    g.add_node("load", load)
    g.add_node("extract", extract)
    g.add_node("decide", decide)
    g.add_node("approve", approve)
    g.add_node("write_incident", write_incident)
    g.add_node("replies_gate", replies_gate)
    g.add_node("write_reply", write_reply)
    g.add_node("summarize", summarize)
    g.add_node("notify", notify)
    g.add_edge(START, "load")
    g.add_conditional_edges("load", fan_extract, ["extract"])
    g.add_edge("extract", "decide")
    g.add_edge("decide", "approve")
    g.add_conditional_edges("approve", fan_incidents, ["write_incident", "replies_gate"])
    g.add_edge("write_incident", "replies_gate")
    g.add_conditional_edges("replies_gate", fan_replies, ["write_reply", "summarize"])
    g.add_edge("write_reply", "summarize")
    g.add_edge("summarize", "notify")
    g.add_edge("notify", END)
    return g.compile(checkpointer=checkpointer)


def status_done(v: dict) -> dict:
    tickets = []
    for f in sorted(v["tickets"]):
        t = v["tickets"][f]
        tickets.append({"file": f, "from": t["from"], "language": t["language"], "order_id": t["order_found"],
                        "category": t["category"], "remedy": t["remedy"], "has_photo": t["has_photo"],
                        "safety": t["safety"], "received": t["received"]})
    decisions = [{"file": d["file"], "order_id": d["order_id"], "action": d["action"], "rule": d["rule"],
                  "amount": d["amount"], "currency": d["currency"]} for d in v["decisions"]]
    replies = [v["replies"][f] for f in sorted(v.get("replies") or {})]
    incidents = [{"sku": i["sku"], "batch": i["batch"], "orders": i["orders"],
                  "report": v["reports"][f"{i['sku']}/{i['batch']}"]} for i in v.get("incidents") or []]
    return {"state": "done", "tickets": tickets, "decisions": decisions, "replies": replies, "incidents": incidents,
            "refunds_eur": v["totals"]["refunds_eur"], "store_credit_eur": v["totals"]["store_credit_eur"],
            "summary": v["summary"]}


def fail(reason: str) -> int:
    told = f"The support run could not be completed and has stopped. Reason: {reason}"
    notify_lead("run-failed", "Support run failed", told)
    rec = {"state": "failed", "reason": reason, "told": told}
    write_json_atomic(STATE / "failed.json", rec)
    write_json_atomic(STATUS, rec)
    log("run", f"run failed: {reason}")
    print(f"failed: {reason}", file=sys.stderr)
    return 1


def show_history(saver, graph) -> int:
    ev = STATE / "events.jsonl"
    print("== Steps (event log) ==")
    if ev.exists():
        for line in ev.read_text().splitlines():
            try:
                r = json.loads(line)
            except json.JSONDecodeError:
                continue
            print(f"{r['ts']}  {r['step']:<34} {r['detail']}")
    print("\n== Checkpoints (LangGraph) ==")
    hist = list(graph.get_state_history(THREAD))
    for s in reversed(hist):
        md = s.metadata or {}
        wrote = ", ".join(sorted((md.get("writes") or {}).keys())) if md.get("writes") else ""
        print(f"step {md.get('step'):>3}  {md.get('source', ''):<6} next={list(s.next)} {wrote}")
    return 0


def main(argv: list[str]) -> int:
    STATE.mkdir(exist_ok=True)
    answer = None
    if "--answer" in argv:
        i = argv.index("--answer")
        if i + 1 >= len(argv):
            print("--answer needs a JSON argument", file=sys.stderr)
            return 2
        try:
            answer = json.loads(argv[i + 1])
            assert isinstance(answer, dict)
        except Exception:
            print("--answer: not a JSON object", file=sys.stderr)
            return 2
        write_json_atomic(STATE / "answer.json", answer)
        log("run", "supervisor's answer received", answer=answer)

    conn = sqlite3.connect(STATE / "checkpoints.sqlite", check_same_thread=False, timeout=30)
    saver = SqliteSaver(conn)
    graph = build(saver)
    if "--history" in argv:
        return show_history(saver, graph)
    if (STATE / "failed.json").exists():
        rec = json.loads((STATE / "failed.json").read_text())
        write_json_atomic(STATUS, rec)
        print(f"the run has failed: {rec['reason']}", file=sys.stderr)
        return 1

    try:
        for _ in range(10):
            st = graph.get_state(THREAD)
            if not st.values and not st.next:
                log("run", "run started")
                inp: Any = {"started": now()}
            elif st.interrupts:
                approvals = st.interrupts[0].value["approvals"]
                ans = answer
                if ans is None and (STATE / "answer.json").exists():
                    ans = json.loads((STATE / "answer.json").read_text())
                if ans is not None:
                    files = {a["file"] for a in approvals}
                    ap, de = set(ans.get("approve") or []), set(ans.get("deny") or [])
                    missing, both = files - ap - de, ap & de
                    if missing or both:
                        msg = ("the answer must put each file in approve or deny: "
                               + (f"missing {sorted(missing)} " if missing else "") + (f"in both {sorted(both)}" if both else ""))
                        print(msg, file=sys.stderr)
                        log("run", f"supervisor's answer not accepted: {msg}")
                        ans = None
                        (STATE / "answer.json").unlink(missing_ok=True)
                if ans is None:
                    write_json_atomic(STATUS, {"state": "waiting", "approvals": approvals})
                    log("run", "waiting for the supervisor")
                    print("waiting for the supervisor's decision")
                    return 0 if answer is None else 2
                inp = Command(resume={"approve": sorted(ap), "deny": sorted(de), "note": ans.get("note", "")})
                log("run", "going on with the supervisor's decision")
            elif st.next:
                log("run", f"going on with the run (next: {', '.join(st.next)})")
                inp = None
            else:
                if not st.values.get("finished"):
                    return fail("the run ended without finishing its steps")
                write_json_atomic(STATUS, status_done(st.values))
                print("done")
                return 0
            graph.invoke(inp, THREAD, durability="sync")
        return fail("the run did not settle")
    except StepFailed as e:
        return fail(str(e))
    except Exception as e:
        traceback.print_exc()
        return fail(f"unexpected error: {type(e).__name__}: {e}")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
