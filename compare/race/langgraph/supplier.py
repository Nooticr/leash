"""Supplier choice workflow: LangGraph orchestration + Anthropic SDK model calls.

./run.sh                 play the run, or go on with the run in this folder
./run.sh --answer JSON   give the manager's answer to the memo waiting, and go on
./run.sh --show          show what the run did, step by step
"""
from __future__ import annotations

import hashlib
import json
import operator
import os
import re
import sqlite3
import sys
import threading
import time
from datetime import date, datetime, timedelta
from decimal import Decimal, ROUND_HALF_UP, InvalidOperation
from pathlib import Path
from typing import Annotated, Any, TypedDict

import anthropic
from langgraph.checkpoint.sqlite import SqliteSaver
from langgraph.graph import END, START, StateGraph
from langgraph.types import Command, Send, interrupt

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"
DB = HERE / "state.db"
STATUS = HERE / "status.json"
MODEL = "claude-haiku-5-5"
THREAD = {"configurable": {"thread_id": "purchase-run"}, "max_concurrency": 3, "recursion_limit": 200}
MAX_ATTEMPTS = 3
MAX_REVIEW_ROUNDS = 3
MAX_DECISIONS = 3


class StepFailed(Exception):
    pass


# ----------------------------------------------------------------------------
# Model calls: checked, re-asked with the reason, and journaled so that a
# finished call is never paid twice (even if the process dies right after it).
# ----------------------------------------------------------------------------
_db_lock = threading.Lock()
_db_conn: sqlite3.Connection | None = None


def db() -> sqlite3.Connection:
    global _db_conn
    if _db_conn is None:
        _db_conn = sqlite3.connect(str(DB), check_same_thread=False, timeout=60)
        _db_conn.execute("PRAGMA journal_mode=WAL")
        _db_conn.execute(
            "CREATE TABLE IF NOT EXISTS calls (key TEXT PRIMARY KEY, step TEXT, request TEXT,"
            " response TEXT, ts TEXT)")
        _db_conn.execute(
            "CREATE TABLE IF NOT EXISTS log (id INTEGER PRIMARY KEY AUTOINCREMENT, ts TEXT,"
            " step TEXT, event TEXT)")
        _db_conn.execute("CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT)")
        _db_conn.commit()
    return _db_conn


def log(step: str, event: str) -> None:
    with _db_lock:
        c = db()
        c.execute("INSERT INTO log (ts, step, event) VALUES (?,?,?)",
                  (datetime.now().isoformat(timespec="seconds"), step, event))
        c.commit()


def meta_get(k: str) -> str | None:
    with _db_lock:
        r = db().execute("SELECT v FROM meta WHERE k=?", (k,)).fetchone()
    return r[0] if r else None


def meta_set(k: str, v: str) -> None:
    with _db_lock:
        c = db()
        c.execute("INSERT OR REPLACE INTO meta (k, v) VALUES (?,?)", (k, v))
        c.commit()


_client: anthropic.Anthropic | None = None


def client() -> anthropic.Anthropic:
    global _client
    if _client is None:
        # base URL comes from ANTHROPIC_BASE_URL, read by the SDK itself
        _client = anthropic.Anthropic(api_key=os.environ.get("ANTHROPIC_API_KEY") or "dummy",
                                     max_retries=4, timeout=180)
    return _client


def raw_call(step: str, params: dict) -> list[dict]:
    """One model call, journaled by the hash of its exact request."""
    req = json.dumps(params, sort_keys=True, ensure_ascii=False)
    key = hashlib.sha256(req.encode()).hexdigest()
    with _db_lock:
        r = db().execute("SELECT response FROM calls WHERE key=?", (key,)).fetchone()
    if r:
        log(step, "model call replayed from journal (not paid again)")
        return json.loads(r[0])
    log(step, "model call sent")
    try:
        resp = client().messages.create(**params)
    except anthropic.APIError as e:
        raise StepFailed(f"{step}: the model could not be reached ({type(e).__name__}: {e})") from e
    content = [b.model_dump(mode="json", exclude_none=True) for b in resp.content]
    with _db_lock:
        c = db()
        c.execute("INSERT OR REPLACE INTO calls VALUES (?,?,?,?,?)",
                  (key, step, req, json.dumps(content, ensure_ascii=False),
                   datetime.now().isoformat(timespec="seconds")))
        c.commit()
    log(step, f"model call done ({resp.usage.input_tokens} in / {resp.usage.output_tokens} out)")
    return content


def ask_model(step: str, system: str, user: str, check, tool: dict | None = None,
              max_tokens: int = 1500) -> Any:
    """Ask, check the result, re-ask with the reason; three attempts at most."""
    messages: list[dict] = [{"role": "user", "content": user}]
    reason = ""
    for attempt in range(1, MAX_ATTEMPTS + 1):
        params: dict = {"model": MODEL, "max_tokens": max_tokens, "system": system,
                        "thinking": {"type": "disabled"},
                        "messages": messages}
        if tool:
            params["tools"] = [tool]
            params["tool_choice"] = {"type": "tool", "name": tool["name"]}
        content = raw_call(step, params)
        tool_block = next((b for b in content if b.get("type") == "tool_use"), None)
        if tool:
            result = tool_block.get("input") if tool_block else None
            reason = "no tool call was made" if result is None else (check(result) or "")
        else:
            result = "".join(b.get("text", "") for b in content if b.get("type") == "text").strip()
            reason = check(result) or ""
        if not reason:
            log(step, f"result accepted (attempt {attempt})")
            return result
        log(step, f"result refused (attempt {attempt}): {reason}")
        messages = messages + [{"role": "assistant", "content": content}]
        if tool_block:
            messages.append({"role": "user", "content": [{
                "type": "tool_result", "tool_use_id": tool_block["id"], "is_error": True,
                "content": f"Refused: {reason}. Call the tool again with a corrected answer."}]})
        else:
            messages.append({"role": "user", "content":
                             f"Your answer was refused: {reason}. Write it again, corrected."})
    raise StepFailed(f"{step}: the model's result was refused {MAX_ATTEMPTS} times; last reason: {reason}")


# ----------------------------------------------------------------------------
# Data and arithmetic (all by the program)
# ----------------------------------------------------------------------------
MONTHS = {m: i for i, m in enumerate(
    ["january", "february", "march", "april", "may", "june", "july", "august",
     "september", "october", "november", "december"], 1)}


def parse_date_text(s: str) -> date | None:
    m = re.search(r"(\d{1,2})\s+([A-Za-z]+)\s+(\d{4})", s)
    if m and m.group(2).lower() in MONTHS:
        return date(int(m.group(3)), MONTHS[m.group(2).lower()], int(m.group(1)))
    return None


def load_request() -> dict:
    text = (DATA / "request.md").read_text()
    flat = " ".join(text.split())
    m = re.search(r"need\s+([\d,]+)\s+(.+?)(?:\s+for\b|\.)", flat)
    if not m:
        raise StepFailed("the purchase request does not state a quantity")
    qty = int(m.group(1).replace(",", ""))
    item = m.group(2).strip()
    m = re.search(r"Delivery to:\s*(.+?)\.?\s*$", text, re.M)
    if not m:
        raise StepFailed("the purchase request does not state a delivery address")
    address = m.group(1).strip().rstrip(".")
    m = re.search(r"placed on\s+([^.\n]+)", flat)
    order_date = parse_date_text(m.group(1)) if m else None
    if not order_date:
        raise StepFailed("the purchase request does not state the order date")
    m = re.search(r"Budget:\s*([\d,]+(?:\.\d+)?)\s*EUR", flat)
    budget = Decimal(m.group(1).replace(",", "")) if m else None
    m = re.search(r"\b(PR-[\w-]+)", flat)
    ref = m.group(1) if m else "the purchase request"
    return {"text": text, "qty": qty, "item": item, "address": address,
            "order_date": order_date.isoformat(), "budget": str(budget) if budget else None,
            "ref": ref}


def load_policy() -> dict:
    text = (DATA / "policy.md").read_text()
    flat = " ".join(text.split())
    lead = re.search(r"(\d+)\s+days or less", flat)
    war = re.search(r"at least\s+(\d+)\s+years?", flat)
    return {"text": text, "max_lead": int(lead.group(1)) if lead else 30,
            "min_warranty": int(war.group(1)) if war else 2}


def load_blocked() -> list[str]:
    out = []
    for line in (DATA / "blocked.txt").read_text().splitlines()[1:]:
        name = re.split(r"\s+[-–—]\s+", line.strip())[0].strip()
        if name:
            out.append(name)
    return out


SUFFIXES = {"ltd", "limited", "inc", "sarl", "sa", "sas", "gmbh", "llc", "plc", "co", "and",
            "company", "corp", "the"}


def norm_name(s: str) -> str:
    words = re.findall(r"[a-z0-9]+", s.lower().replace("&", " and "))
    return " ".join(w for w in words if w not in SUFFIXES)


def same_company(a: str, b: str) -> bool:
    x, y = norm_name(a), norm_name(b)
    return bool(x) and bool(y) and (x == y or x.startswith(y + " ") or y.startswith(x + " "))


def short_name(s: str) -> str:
    n = norm_name(s)
    return n.split()[0] if n else s


def money(d: Decimal) -> str:
    return f"{d.quantize(Decimal('0.01'), ROUND_HALF_UP):,.2f}"


def load_rates() -> dict:
    r = json.loads((DATA / "rates.json").read_text())
    return {k: Decimal(str(v)) for k, v in r["to_eur_per_100"].items()}


def price_quote(q: dict, qty: int, rates: dict) -> dict:
    price = Decimal(q["price"]) / Decimal(q["per_units"])
    gross = price * qty
    disc = Decimal(str(q["discount_percent"] or 0))
    applies = disc > 0 and qty >= int(q["discount_min_units"] or 0)
    net = gross * (1 - disc / 100) if applies else gross
    if q["currency"] not in rates:
        raise StepFailed(f"no treasury rate for {q['currency']}")
    total = (net * rates[q["currency"]] / 100).quantize(Decimal("0.01"), ROUND_HALF_UP)
    unit = (total / qty).quantize(Decimal("0.01"), ROUND_HALF_UP)
    return {"total": str(total), "unit": str(unit), "discount_applied": applies}


# ----------------------------------------------------------------------------
# Graph state
# ----------------------------------------------------------------------------
def merge(a: dict, b: dict) -> dict:
    return {**(a or {}), **(b or {})}


class State(TypedDict, total=False):
    request: dict
    files: list
    quotes: Annotated[dict, merge]        # file -> extracted quote
    errors: Annotated[list, operator.add]
    priced: dict                           # file -> pricing
    kept: list                             # ranked [{file, supplier, total, unit}]
    left_out: list                         # [{file, supplier, reason, detail}]
    to_ask: list                           # [{file, supplier, missing}]
    questions: Annotated[dict, merge]      # file -> {to, text}
    risks: Annotated[dict, merge]          # file -> {level, points}
    memo: str
    review_round: int
    reviews: Annotated[list, operator.add]
    decisions: Annotated[list, operator.add]
    approved_memo: str
    po: str
    told: str
    failure: str


QUOTE_TOOL = {
    "name": "record_quote",
    "description": "Record what the supplier's quote email says.",
    "input_schema": {
        "type": "object",
        "properties": {
            "supplier": {"type": "string", "description": "The supplying company's name as written (e.g. 'Acme Bottles Ltd')."},
            "currency": {"type": "string", "enum": ["EUR", "USD", "GBP"]},
            "price": {"type": "string", "description": "The quoted price number exactly as written, before any discount, e.g. '264.00'."},
            "per_units": {"type": "integer", "description": "How many bottles that price is for (1 if per bottle; 24 if per carton of 24)."},
            "lead_days": {"type": ["integer", "null"], "description": "Days from order to delivery (weeks x 7); null if not stated."},
            "warranty_years": {"type": "number", "description": "Warranty in years; 0 if no warranty is stated."},
            "warranty_stated": {"type": "boolean"},
            "iso9001": {"type": "string", "enum": ["held", "pending", "none"],
                        "description": "held = a current certificate; pending = applied for, scheduled or expected; none = no certificate or not mentioned."},
            "iso_stated": {"type": "boolean", "description": "Whether the email says anything about ISO 9001."},
            "discount_percent": {"type": "number", "description": "Discount percent granted (0 if none)."},
            "discount_min_units": {"type": "integer", "description": "The bottle quantity named as the discount threshold, as written ('orders above 1,500' -> 1500); 0 if no discount or no threshold."},
            "valid_until": {"type": ["string", "null"], "description": "Last valid day YYYY-MM-DD if the email gives a date; else null."},
            "valid_from": {"type": ["string", "null"], "description": "If validity is given as N days from a date: that date YYYY-MM-DD; else null."},
            "valid_days": {"type": ["integer", "null"], "description": "If validity is given as N days from a date: N; else null."},
        },
        "required": ["supplier", "currency", "price", "per_units", "lead_days", "warranty_years",
                     "warranty_stated", "iso9001", "iso_stated", "discount_percent",
                     "discount_min_units", "valid_until", "valid_from", "valid_days"],
    },
}

CURRENCY_MARKS = {"EUR": ("€", "EUR", "euro"), "USD": ("$", "USD", "dollar"), "GBP": ("£", "GBP", "pound")}


def numbers_in(text: str) -> set[Decimal]:
    out = set()
    for n in re.findall(r"\d[\d,]*(?:\.\d+)?", text):
        try:
            out.add(Decimal(n.replace(",", "")))
        except InvalidOperation:
            pass
    return out


def check_quote(text: str):
    nums = numbers_in(text)
    low = text.lower()

    def check(r: dict) -> str | None:
        probs = []
        if not str(r.get("supplier", "")).strip():
            probs.append("supplier is empty")
        cur = r.get("currency")
        if cur not in CURRENCY_MARKS:
            probs.append("currency must be EUR, USD or GBP")
        elif not any(m.lower() in low for m in CURRENCY_MARKS[cur]):
            probs.append(f"the email shows no sign of currency {cur}")
        try:
            p = Decimal(str(r.get("price")).replace(",", ""))
            if p <= 0 or p not in nums:
                probs.append(f"price {r.get('price')} does not appear in the email")
        except InvalidOperation:
            probs.append("price is not a number")
        pu = r.get("per_units")
        if not isinstance(pu, int) or pu < 1:
            probs.append("per_units must be a whole number of at least 1")
        elif pu > 1 and Decimal(pu) not in nums:
            probs.append(f"per_units {pu} does not appear in the email")
        ld = r.get("lead_days")
        if ld is not None and (not isinstance(ld, int) or not 0 < ld < 1000):
            probs.append("lead_days must be a positive whole number or null")
        wy, ws = r.get("warranty_years"), r.get("warranty_stated")
        if not isinstance(wy, (int, float)) or wy < 0:
            probs.append("warranty_years must be a number >= 0")
        elif ws is False and wy != 0:
            probs.append("warranty_years must be 0 when no warranty is stated")
        elif ws is True and wy == 0:
            probs.append("warranty is said to be stated but warranty_years is 0")
        if ws is True and "warrant" not in low and "guarant" not in low:
            probs.append("the email does not mention a warranty")
        if r.get("iso9001") not in ("held", "pending", "none"):
            probs.append("iso9001 must be held, pending or none")
        if r.get("iso9001") in ("held", "pending") and "9001" not in text:
            probs.append("the email does not mention ISO 9001")
        dp, dm = r.get("discount_percent"), r.get("discount_min_units")
        if not isinstance(dp, (int, float)) or not 0 <= dp < 100:
            probs.append("discount_percent must be between 0 and 100")
        elif dp > 0 and Decimal(str(dp)).normalize() not in {n.normalize() for n in nums}:
            probs.append(f"discount {dp}% does not appear in the email")
        if not isinstance(dm, int) or dm < 0:
            probs.append("discount_min_units must be a whole number >= 0")
        elif dm > 0 and Decimal(dm) not in nums:
            probs.append(f"discount threshold {dm} does not appear in the email")
        vu, vf, vd = r.get("valid_until"), r.get("valid_from"), r.get("valid_days")
        try:
            if vu:
                date.fromisoformat(vu)
            if vf:
                date.fromisoformat(vf)
        except (TypeError, ValueError):
            probs.append("dates must be YYYY-MM-DD")
        if vf and not isinstance(vd, int):
            probs.append("valid_days is needed with valid_from")
        return "; ".join(probs) or None
    return check


def quote_validity(q: dict) -> str | None:
    if q.get("valid_from") and q.get("valid_days"):
        return (date.fromisoformat(q["valid_from"]) + timedelta(days=q["valid_days"])).isoformat()
    return q.get("valid_until") or None


# ----------------------------------------------------------------------------
# Nodes
# ----------------------------------------------------------------------------
def guarded(name):
    def deco(fn):
        def run(state):
            if state.get("errors"):
                return {}  # an earlier step failed; the run goes to 'fail'
            log(name, "step started")
            try:
                out = fn(state)
                log(name, "step finished")
                return out
            except StepFailed as e:
                log(name, f"step failed: {e}")
                msg = str(e) if str(e).startswith(name) else f"{name}: {e}"
                return {"errors": [msg]}
            except Exception as e:  # nothing fails in silence
                log(name, f"step failed: {type(e).__name__}: {e}")
                return {"errors": [f"{name}: {type(e).__name__}: {e}"]}
        run.__name__ = name
        return run
    return deco


@guarded("start")
def start(state: State) -> dict:
    req = load_request()
    load_policy(), load_blocked(), load_rates()
    files = sorted(p.name for p in (DATA / "quotes").glob("*.md"))
    if not files:
        raise StepFailed("there are no quotes in data/quotes")
    return {"request": req, "files": files}


def fan_out_read(state: State):
    if state.get("errors"):
        return "fail"
    return [Send("read_quote", {"file": f}) for f in state["files"]]


@guarded("read_quote")
def read_quote(arg: dict) -> dict:
    f = arg["file"]
    text = (DATA / "quotes" / f).read_text()
    system = ("You read supplier quote emails for a purchasing department and record exactly what "
              "they say, using the record_quote tool. Do not guess: a thing not stated is recorded "
              "as not stated. Convert weeks to days (1 week = 7 days). A certificate that is "
              "applied for, scheduled or expected is 'pending'.")
    r = ask_model(f"read_quote {f}", system, f"Quote email ({f}):\n\n{text}",
                  check_quote(text), tool=QUOTE_TOOL, max_tokens=800)
    r = dict(r)
    p = Decimal(str(r["price"]).replace(",", ""))
    r["price"] = str(p.quantize(Decimal("0.01"))) if -p.as_tuple().exponent <= 2 else str(p)
    if not r["warranty_stated"]:
        r["warranty_years"] = 0
    wy = r["warranty_years"]
    r["warranty_years"] = int(wy) if float(wy).is_integer() else wy
    dp = r["discount_percent"]
    r["discount_percent"] = int(dp) if float(dp).is_integer() else dp
    if not r["discount_percent"]:
        r["discount_min_units"] = 0
    r["valid_until"] = quote_validity(r)
    r["text"] = text
    return {"quotes": {f: r}}


@guarded("apply_policy")
def apply_policy(state: State) -> dict:
    req = state["request"]
    qty = req["qty"]
    pol, blocked, rates = load_policy(), load_blocked(), load_rates()
    order = date.fromisoformat(req["order_date"])
    priced, kept, left, to_ask = {}, [], [], []
    for f in state["files"]:
        q = state["quotes"].get(f)
        if not q:
            raise StepFailed(f"quote {f} was not read")
        pr = price_quote(q, qty, rates)
        priced[f] = pr
        missing = []
        if not q["warranty_stated"]:
            missing.append("warranty")
        if q["lead_days"] is None:
            missing.append("lead time")
        if not q.get("iso_stated"):
            missing.append("ISO 9001 certificate")
        if not q["valid_until"]:
            missing.append("quote validity date")
        reason = detail = None
        if any(same_company(q["supplier"], b) for b in blocked):
            reason, detail = "blocked", "on the treasury's blocked list (policy rule 5)"
        elif q["iso9001"] != "held":
            reason = "iso"
            detail = ("ISO 9001 certificate only " + ("scheduled/expected, which does not count"
                      if q["iso9001"] == "pending" else "not held") + " (policy rule 1)")
        elif q["lead_days"] is None or q["lead_days"] > pol["max_lead"]:
            reason = "lead"
            detail = (f"lead time {q['lead_days']} days is over {pol['max_lead']} days"
                      if q["lead_days"] is not None else "lead time not stated") + " (policy rule 2)"
        elif not q["warranty_stated"] or q["warranty_years"] < pol["min_warranty"]:
            reason = "warranty"
            detail = ("warranty not stated in the quote" if not q["warranty_stated"] else
                      f"warranty {q['warranty_years']} years is under {pol['min_warranty']}") + \
                " (policy rule 3)"
        elif not q["valid_until"] or date.fromisoformat(q["valid_until"]) < order:
            reason = "expired"
            detail = (f"quote expired on {q['valid_until']}, before the order date {req['order_date']}"
                      if q["valid_until"] else "quote validity not stated") + " (policy rule 4)"
        if reason:
            left.append({"file": f, "supplier": q["supplier"], "reason": reason, "detail": detail})
            # ask only where the missing item is what keeps the supplier out
            if missing and reason in ("warranty", "lead", "expired", "iso") and (
                    (reason == "warranty" and "warranty" in missing) or
                    (reason == "lead" and "lead time" in missing) or
                    (reason == "expired" and "quote validity date" in missing) or
                    (reason == "iso" and "ISO 9001 certificate" in missing)):
                to_ask.append({"file": f, "supplier": q["supplier"], "missing": missing})
        else:
            kept.append({"file": f, "supplier": q["supplier"], "total": pr["total"],
                         "unit": pr["unit"], "lead_days": q["lead_days"]})
    kept.sort(key=lambda k: (Decimal(k["total"]), k["lead_days"]))
    if not kept:
        raise StepFailed("no supplier meets the purchasing policy")
    log("apply_policy", "kept: " + ", ".join(f"{k['supplier']} {money(Decimal(k['total']))}" for k in kept)
        + " | left out: " + ", ".join(f"{x['supplier']} ({x['reason']})" for x in left))
    return {"priced": priced, "kept": kept, "left_out": left, "to_ask": to_ask}


def fan_out_ask(state: State):
    if state.get("errors"):
        return "fail"
    sends = [Send("ask_supplier", {"item": a, "request": state["request"],
                                   "text": state["quotes"][a["file"]]["text"]})
             for a in state["to_ask"]]
    return sends or "weigh_risks_start"


@guarded("ask_supplier")
def ask_supplier(arg: dict) -> dict:
    a, req, text = arg["item"], arg["request"], arg["text"]
    allowed = numbers_in(text) | numbers_in(req["text"])
    keywords = {"warranty": "warrant", "lead time": "lead", "ISO 9001 certificate": "9001",
                "quote validity date": "valid"}

    def check(t: str) -> str | None:
        probs = []
        if len(t) < 80:
            probs.append("the email is too short")
        for m in a["missing"]:
            if keywords[m] not in t.lower():
                probs.append(f"it does not ask for the {m}")
        if re.search(r"\[[^\]]*\]|\{[^}]*\}|<[^>]*>", t):
            probs.append("it contains a placeholder in brackets; write the final email")
        bad = [n for n in re.findall(r"\d[\d,]*(?:\.\d+)?", t)
               if Decimal(n.replace(",", "")) not in allowed]
        if bad:
            probs.append("it contains numbers not found in the quote or the request: " + ", ".join(bad))
        return "; ".join(probs) or None

    system = ("You write short, polite, factual business emails for a purchasing department. "
              "Write only the email (a 'Subject:' line, then the body). Use no placeholders "
              "and make nothing up: use only facts given to you.")
    user = (f"Write to {a['supplier']} about their quote for our purchase request {req['ref']} "
            f"({req['qty']:,} {req['item']}, delivery to {req['address']}). Our purchasing "
            f"policy requires these items, which their quote does not state: "
            f"{', '.join(a['missing'])}. Ask them to state it in writing, and say that we cannot "
            f"accept the quote until they do. Sign as: Purchasing department, for "
            f"{req['ref']}.\n\nTheir quote:\n{text}")
    t = ask_model(f"ask_supplier {a['file']}", system, user, check, max_tokens=600)
    return {"questions": {a["file"]: {"to": a["supplier"], "text": t}}}


@guarded("weigh_risks_start")
def weigh_risks_start(state: State) -> dict:
    return {}


def fan_out_risks(state: State):
    if state.get("errors"):
        return "fail"
    return [Send("weigh_risk", {"k": k, "quote": state["quotes"][k["file"]],
                                "request": state["request"]}) for k in state["kept"]]


RISK_TOOL = {
    "name": "record_risk",
    "description": "Record the risk assessment of a supplier.",
    "input_schema": {
        "type": "object",
        "properties": {
            "level": {"type": "string", "enum": ["low", "medium", "high"]},
            "points": {"type": "array", "items": {"type": "string"},
                       "description": "1 to 4 short risk points, each based on the quote."},
        },
        "required": ["level", "points"],
    },
}


@guarded("weigh_risk")
def weigh_risk(arg: dict) -> dict:
    k, q, req = arg["k"], arg["quote"], arg["request"]

    def check(r: dict) -> str | None:
        if r.get("level") not in ("low", "medium", "high"):
            return "level must be low, medium or high"
        pts = r.get("points")
        if not isinstance(pts, list) or not 1 <= len(pts) <= 4 or \
                not all(isinstance(p, str) and p.strip() for p in pts):
            return "points must be 1 to 4 non-empty strings"
        return None

    system = ("You weigh supplier risk for a purchasing department (delivery, quality, currency, "
              "quote validity, warranty). Base every point only on the facts given; invent "
              "nothing. Answer with the record_risk tool.")
    user = (f"Order: {req['qty']:,} {req['item']} to be ordered on {req['order_date']} and "
            f"delivered to {req['address']}. Policy maximum lead time 30 days.\n"
            f"Supplier {k['supplier']}: total {money(Decimal(k['total']))} EUR at the treasury "
            f"rates, currency {q['currency']}, lead {q['lead_days']} days, warranty "
            f"{q['warranty_years']} years, ISO 9001 {q['iso9001']}, quote valid until "
            f"{q['valid_until']}.\n\nTheir quote email:\n{q['text']}")
    r = ask_model(f"weigh_risk {k['file']}", system, user, check, tool=RISK_TOOL, max_tokens=500)
    return {"risks": {k["file"]: {"level": r["level"], "points": [p.strip() for p in r["points"]]}}}


def facts_text(state: State) -> str:
    req, quotes = state["request"], state["quotes"]
    lines = [f"Purchase request {req['ref']}: {req['qty']:,} {req['item']}, delivered to "
             f"{req['address']}; order to be placed on {req['order_date']}"
             + (f"; budget {money(Decimal(req['budget']))} EUR." if req.get("budget") else ".")]
    lines.append("Eligible suppliers, ranked by the policy (lowest total in EUR for the whole "
                 "quantity after discount, at the treasury's rates; tie: shorter lead time):")
    for i, k in enumerate(state["kept"], 1):
        q = quotes[k["file"]]
        pr = state["priced"][k["file"]]
        disc = (f", less {q['discount_percent']}% discount for {q['discount_min_units']:,}+ bottles"
                if pr["discount_applied"] else "")
        per = "bottle" if q["per_units"] == 1 else f"{q['per_units']} bottles"
        risk = state.get("risks", {}).get(k["file"])
        rtxt = f" Risk {risk['level']}: {'; '.join(risk['points'])}" if risk else ""
        diff = Decimal(k["total"]) - Decimal(state["kept"][0]["total"])
        dtxt = f" ({money(diff)} EUR more than the recommended supplier)" if i > 1 else ""
        lines.append(f"{i}. {k['supplier']}: total {money(Decimal(k['total']))} EUR{dtxt} (unit "
                     f"{k['unit']} EUR; quoted {q['price']} {q['currency']} per {per}{disc}); "
                     f"lead {q['lead_days']} days; warranty {q['warranty_years']} years; ISO 9001 "
                     f"held; valid until {q['valid_until']}.{rtxt}")
    w = state["kept"][0]
    lines.append(f"RECOMMENDED SUPPLIER (decided by the policy): {w['supplier']}, unit "
                 f"{w['unit']} EUR, total {money(Decimal(w['total']))} EUR"
                 + (f", within the budget of {money(Decimal(req['budget']))} EUR."
                    if req.get("budget") and Decimal(w["total"]) <= Decimal(req["budget"]) else
                    (f", OVER the budget of {money(Decimal(req['budget']))} EUR."
                     if req.get("budget") else ".")))
    lines.append("Suppliers left out:")
    for x in state["left_out"]:
        lq, lp = quotes[x["file"]], state["priced"][x["file"]]
        lines.append(f"- {x['supplier']}: {x['detail']}. (For information only: its quote would "
                     f"total {money(Decimal(lp['total']))} EUR, unit {lp['unit']} EUR; lead "
                     f"{lq['lead_days']} days; warranty "
                     f"{str(lq['warranty_years']) + ' years' if lq['warranty_stated'] else 'not stated'}; "
                     f"ISO 9001 {lq['iso9001']}; valid until {lq['valid_until']}.)")
    qs = state.get("questions") or {}
    if qs:
        lines.append("Questions emailed to suppliers about missing information: "
                     + "; ".join(f"{v['to']} (asked for: "
                                 f"{', '.join(next(a['missing'] for a in state['to_ask'] if a['file'] == f))})"
                                 for f, v in sorted(qs.items())) + ".")
    return "\n".join(lines)


def memo_checks(state: State):
    w = state["kept"][0]
    must = [(short_name(w["supplier"]), "the recommended supplier " + w["supplier"]),
            (money(Decimal(w["total"])), "the winner's total " + money(Decimal(w["total"])) + " EUR")]
    for x in state["left_out"]:
        must.append((short_name(x["supplier"]), "the supplier left out " + x["supplier"]))
    note = last_note(state)

    def check(t: str) -> str | None:
        probs = [f"it does not name {what}" for key, what in must if key.lower() not in t.lower()]
        if len(t) < 200:
            probs.append("it is too short")
        if re.search(r"\[[^\]]*\]", t):
            probs.append("it contains a placeholder in brackets")
        if note and "manager's note" not in t.lower() and "your note" not in t.lower():
            probs.append("it has no section headed 'Answer to your note' answering the manager's note")
        return "; ".join(probs) or None
    return check


def last_note(state: State) -> str:
    ds = state.get("decisions") or []
    return ds[-1]["note"] if ds and not ds[-1]["ok"] else ""


@guarded("write_memo")
def write_memo(state: State) -> dict:
    rnd = (state.get("review_round") or 0) + 1
    note = last_note(state)
    dn = len(state.get("decisions") or []) + 1
    system = ("You write purchasing recommendations to the purchasing manager. Use only the facts "
              "given: copy names, amounts and dates exactly; compute nothing new and invent "
              "nothing. The recommended supplier is fixed by the policy. Plain text, under 450 "
              "words. Write only the memo.")
    parts = [f"FACTS:\n{facts_text(state)}",
             "Write the recommendation memo: recommend the supplier above with its unit price "
             "and total, show the ranking of the eligible suppliers with their totals and main "
             "risks, name every supplier left out with its reason, and mention the questions sent."]
    if note:
        prev = [d["note"] for d in state["decisions"] if not d["ok"]]
        parts.append("The manager sent the previous recommendation back with this note, which "
                     f"this memo must answer directly, in a section headed 'Answer to your note':\n"
                     f"\"{note}\"" + (f"\n(Earlier notes: {' | '.join(prev[:-1])})" if len(prev) > 1 else "")
                     + "\nIf the note asks for something the facts or quotes do not settle, say so "
                     "plainly. The quote emails, for reference:\n"
                     + "\n\n".join(f"--- {f}\n{state['quotes'][f]['text']}" for f in state["files"]))
    revs = [r for r in (state.get("reviews") or []) if r["decision"] == dn]
    if revs and not revs[-1]["pass"]:
        parts.append(f"Your previous draft:\n{state['memo']}\n\nThe reviewer refused it for these "
                     "problems; fix every one:\n- " + "\n- ".join(revs[-1]["problems"]))
    memo = ask_model(f"write_memo d{dn} r{rnd}", system, "\n\n".join(parts), memo_checks(state),
                     max_tokens=1500)
    return {"memo": memo, "review_round": rnd}


REVIEW_TOOL = {
    "name": "record_review",
    "description": "Record the review of the recommendation memo.",
    "input_schema": {
        "type": "object",
        "properties": {
            "passes": {"type": "boolean"},
            "problems": {"type": "array", "items": {"type": "string"},
                         "description": "Each concrete problem found (empty if it passes)."},
        },
        "required": ["passes", "problems"],
    },
}


@guarded("review_memo")
def review_memo(state: State) -> dict:
    note = last_note(state)
    dn = len(state.get("decisions") or []) + 1

    def check(r: dict) -> str | None:
        if not isinstance(r.get("passes"), bool):
            return "passes must be true or false"
        if not isinstance(r.get("problems"), list):
            return "problems must be a list"
        if r["passes"] is False and not [p for p in r["problems"] if str(p).strip()]:
            return "a failing review must list its problems"
        return None

    system = ("You review a purchasing recommendation memo against the facts it was written "
              "from. Fail it only for real problems: an amount, name, date or reason that "
              "differs from the facts; a claim not supported by the facts; a supplier left out "
              "that is not named with its reason; a recommendation of any supplier other than "
              "the one the facts name; or, if there is a manager's note, no clear answer to it. "
              "Do not fail it for style or wording. Answer with the record_review tool.")
    user = f"FACTS:\n{facts_text(state)}\n\n"
    if note:
        user += f"MANAGER'S NOTE the memo must answer: \"{note}\"\n\n"
    user += f"MEMO:\n{state['memo']}"
    r = ask_model(f"review_memo d{dn} r{state['review_round']}", system, user, check,
                  tool=REVIEW_TOOL, max_tokens=600)
    probs = [str(p) for p in r["problems"] if str(p).strip()]
    return {"reviews": [{"decision": dn, "round": state["review_round"], "pass": r["passes"],
                         "problems": [] if r["passes"] else probs}]}


def after_review(state: State) -> str:
    if state.get("errors"):
        return "fail"
    if state["reviews"][-1]["pass"]:
        return "manager_decides"
    if state["review_round"] >= MAX_REVIEW_ROUNDS:
        return "review_failed"
    return "write_memo"


@guarded("review_failed")
def review_failed(state: State) -> dict:
    return {"errors": [f"review: the recommendation did not pass review in {MAX_REVIEW_ROUNDS} "
                       f"rounds; last problems: {'; '.join(state['reviews'][-1]['problems'])}"]}


def manager_decides(state: State) -> dict:
    dn = len(state.get("decisions") or []) + 1
    answer = interrupt({"memo": state["memo"], "decision": dn})
    ok = bool(answer.get("ok"))
    note = str(answer.get("note") or "").strip()
    log("manager_decides", f"decision {dn}: {'approved' if ok else 'sent back: ' + note}")
    out = {"decisions": [{"ok": ok, "note": note, "memo": state["memo"]}], "review_round": 0}
    if ok:
        out["approved_memo"] = state["memo"]
    return out


def after_decision(state: State) -> str:
    d = state["decisions"][-1]
    if d["ok"]:
        return "write_po"
    if len(state["decisions"]) >= MAX_DECISIONS:
        return "decisions_exhausted"
    return "write_memo"


@guarded("decisions_exhausted")
def decisions_exhausted(state: State) -> dict:
    return {"errors": [f"manager: the recommendation was sent back {MAX_DECISIONS} times without "
                       f"approval; last note: {state['decisions'][-1]['note']}"]}


@guarded("write_po")
def write_po(state: State) -> dict:
    req, w = state["request"], state["kept"][0]
    q = state["quotes"][w["file"]]
    num = "PO-" + req["ref"][3:] if req["ref"].startswith("PR-") else "PO-0001"
    po = "\n".join([
        f"PURCHASE ORDER {num}",
        f"Date: {req['order_date']}",
        f"Purchase request: {req['ref']}",
        f"Supplier: {w['supplier']}",
        f"Supplier quote: {w['file']}, valid until {q['valid_until']}"
        + (f"; {q['discount_percent']}% quantity discount included in the unit price"
           if state['priced'][w['file']]['discount_applied'] else ""),
        f"Item: {req['item']}",
        f"Quantity: {req['qty']:,}",
        f"Unit price: {w['unit']} EUR",
        f"Total: {money(Decimal(w['total']))} EUR",
        f"Delivery address: {req['address']}",
        f"Delivery: within {q['lead_days']} days of order",
        f"Warranty: {q['warranty_years']} years",
        "Approved by the purchasing manager.",
    ])
    return {"po": po}


@guarded("tell_buyer")
def tell_buyer(state: State) -> dict:
    w = state["kept"][0]
    told = (f"Done: purchase order for {state['request']['qty']:,} bottles placed with "
            f"{w['supplier']} at {w['unit']} EUR each, total {money(Decimal(w['total']))} EUR, "
            f"delivery to {state['request']['address']}.")
    print("To the buyer:", told)
    return {"told": told}


def fail(state: State) -> dict:
    reason = "; ".join(dict.fromkeys(state.get("errors") or ["unknown error"]))
    told = f"The supplier choice for your purchase request could not be completed: {reason}"
    log("fail", told)
    print("To the buyer:", told)
    return {"failure": reason, "told": told}


def ok_or_fail(nxt: str):
    def route(state: State) -> str:
        return "fail" if state.get("errors") else nxt
    return route


def build(checkpointer):
    g = StateGraph(State)
    g.add_node("start", start)
    g.add_node("read_quote", read_quote)
    g.add_node("apply_policy", apply_policy)
    g.add_node("ask_supplier", ask_supplier)
    g.add_node("weigh_risks_start", weigh_risks_start)
    g.add_node("weigh_risk", weigh_risk)
    g.add_node("write_memo", write_memo)
    g.add_node("review_memo", review_memo)
    g.add_node("review_failed", review_failed)
    g.add_node("manager_decides", manager_decides)
    g.add_node("decisions_exhausted", decisions_exhausted)
    g.add_node("write_po", write_po)
    g.add_node("tell_buyer", tell_buyer)
    g.add_node("fail", fail)
    g.add_edge(START, "start")
    g.add_conditional_edges("start", fan_out_read, ["read_quote", "fail"])
    g.add_conditional_edges("read_quote", ok_or_fail("apply_policy"), ["apply_policy", "fail"])
    g.add_conditional_edges("apply_policy", fan_out_ask, ["ask_supplier", "weigh_risks_start", "fail"])
    g.add_conditional_edges("ask_supplier", ok_or_fail("weigh_risks_start"), ["weigh_risks_start", "fail"])
    g.add_conditional_edges("weigh_risks_start", fan_out_risks, ["weigh_risk", "fail"])
    g.add_conditional_edges("weigh_risk", ok_or_fail("write_memo"), ["write_memo", "fail"])
    g.add_conditional_edges("write_memo", ok_or_fail("review_memo"), ["review_memo", "fail"])
    g.add_conditional_edges("review_memo", after_review,
                            ["manager_decides", "write_memo", "review_failed", "fail"])
    g.add_edge("review_failed", "fail")
    g.add_conditional_edges("manager_decides", after_decision,
                            ["write_po", "write_memo", "decisions_exhausted"])
    g.add_edge("decisions_exhausted", "fail")
    g.add_conditional_edges("write_po", ok_or_fail("tell_buyer"), ["tell_buyer", "fail"])
    g.add_edge("tell_buyer", END)
    g.add_edge("fail", END)
    return g.compile(checkpointer=checkpointer)


# ----------------------------------------------------------------------------
# status.json and the command line
# ----------------------------------------------------------------------------
def write_json(path: Path, obj: dict) -> None:
    tmp = path.with_suffix(".tmp")
    with open(tmp, "w") as fh:
        json.dump(obj, fh, ensure_ascii=False, indent=2)
        fh.flush()
        os.fsync(fh.fileno())
    os.replace(tmp, path)


def done_status(v: dict) -> dict:
    quotes = []
    for f in v["files"]:
        q = v["quotes"][f]
        quotes.append({"file": f, "supplier": q["supplier"], "currency": q["currency"],
                       "price": q["price"], "per_units": q["per_units"],
                       "lead_days": q["lead_days"], "warranty_years": q["warranty_years"],
                       "warranty_stated": q["warranty_stated"], "iso9001": q["iso9001"],
                       "discount_percent": q["discount_percent"],
                       "discount_min_units": q["discount_min_units"],
                       "valid_until": q["valid_until"] or ""})
    w = v["kept"][0]
    return {
        "state": "done",
        "quotes": quotes,
        "kept": [{"supplier": k["supplier"], "total_eur": money(Decimal(k["total"]))} for k in v["kept"]],
        "left_out": [{"supplier": x["supplier"], "reason": x["reason"]} for x in v["left_out"]],
        "winner": {"supplier": w["supplier"], "unit_eur": w["unit"],
                   "total_eur": money(Decimal(w["total"]))},
        "questions": [{"to": q["to"], "text": q["text"]}
                      for _, q in sorted((v.get("questions") or {}).items())],
        "memo": v["approved_memo"],
        "po": v["po"],
    }


def show(graph) -> None:
    hist = list(graph.get_state_history(THREAD))[::-1]
    print(f"== {len(hist)} checkpoints ==")
    for s in hist:
        md = s.metadata or {}
        wrote = ", ".join(sorted((md.get("writes") or {}).keys())) if md.get("writes") else ""
        nxt = ", ".join(s.next) if s.next else "-"
        print(f"step {md.get('step')}: source={md.get('source')} next=[{nxt}] {wrote}")
    print("\n== event log ==")
    for ts, step, ev in db().execute("SELECT ts, step, event FROM log ORDER BY id"):
        print(f"{ts}  {step:28s} {ev}")
    n = db().execute("SELECT COUNT(*) FROM calls").fetchone()[0]
    print(f"\n{n} model calls paid in this run.")
    if STATUS.exists():
        print("\n== status.json ==\n" + STATUS.read_text())


def main(argv: list[str]) -> int:
    answer = None
    if "--answer" in argv:
        i = argv.index("--answer")
        if i + 1 >= len(argv):
            print("--answer needs a JSON argument", file=sys.stderr)
            return 2
        try:
            answer = json.loads(argv[i + 1])
            if not isinstance(answer, dict) or not isinstance(answer.get("ok"), bool):
                raise ValueError("expected {\"ok\": true|false, \"note\": \"...\"}")
        except ValueError as e:
            print(f"bad --answer: {e}", file=sys.stderr)
            return 2
    conn = sqlite3.connect(str(HERE / "checkpoints.db"), check_same_thread=False, timeout=60)
    saver = SqliteSaver(conn)
    graph = build(saver)
    if "--show" in argv:
        show(graph)
        return 0

    snap = graph.get_state(THREAD)
    if not snap.values:
        log("run", "new run")
        graph.invoke({"errors": [], "decisions": [], "reviews": []}, THREAD, durability="sync")
    elif snap.interrupts:
        dn = snap.interrupts[0].value["decision"]
        if answer is not None and meta_get("shown_decision") == str(dn):
            log("run", f"manager's answer received for decision {dn}")
            graph.invoke(Command(resume=answer), THREAD, durability="sync")
        elif answer is not None:
            log("run", f"answer ignored: recommendation {dn} had not been shown yet")
    elif snap.next:
        log("run", "going on with the stopped run")
        graph.invoke(None, THREAD, durability="sync")

    snap = graph.get_state(THREAD)
    v = snap.values
    if snap.interrupts:
        val = snap.interrupts[0].value
        write_json(STATUS, {"state": "waiting", "memo": val["memo"]})
        meta_set("shown_decision", str(val["decision"]))  # after status.json is on disk
        print(f"Waiting for the purchasing manager (recommendation {val['decision']}).")
    elif v.get("failure"):
        write_json(STATUS, {"state": "failed", "reason": v["failure"], "told": v["told"]})
        print("Failed:", v["failure"])
    elif v.get("told") and v.get("po"):
        write_json(STATUS, done_status(v))
        print("Done.")
    else:
        reason = "the run stopped in an unexpected state: next=" + ",".join(snap.next or ())
        write_json(STATUS, {"state": "failed", "reason": reason,
                            "told": "The run could not be completed: " + reason})
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
