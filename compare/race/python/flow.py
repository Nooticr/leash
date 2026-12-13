"""Supplier-choice workflow, durable by replay.

Every model call is stored in state/calls/<key>.json as soon as it returns; on a
restart the whole flow is replayed and stored results are used instead of new
calls.  The manager's decisions are stored in state/decisions/<n>.json.
"""
import concurrent.futures as cf
import datetime as dt
import fcntl
import json
import os
import re
import sys
import threading
import time
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"
STATE = HERE / "state"
CALLS = STATE / "calls"
DECISIONS = STATE / "decisions"
SHOWN = STATE / "shown"
JOURNAL = STATE / "journal.jsonl"
STATUS = HERE / "status.json"
MODEL = "claude-haiku-5-5"
MAX_ATTEMPTS = 3
REASONS = ["blocked", "iso", "lead", "warranty", "expired"]
REASON_TEXT = {
    "blocked": "on the treasury's blocked list (policy rule 5)",
    "iso": "no current ISO 9001 certificate (policy rule 1)",
    "lead": "lead time over 30 days (policy rule 2)",
    "warranty": "warranty under 2 years or not stated (policy rule 3)",
    "expired": "quote no longer valid on the order date (policy rule 4)",
}


class StepFailed(Exception):
    pass


# ---------------------------------------------------------------- storage

_lock = threading.Lock()


def write_atomic(path: Path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + f".tmp{os.getpid()}.{threading.get_ident()}")
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)
    dfd = os.open(path.parent, os.O_RDONLY)
    try:
        os.fsync(dfd)
    finally:
        os.close(dfd)


def read_json(path: Path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError):
        return None


_logged = set()


def load_journal():
    if JOURNAL.exists():
        for line in JOURNAL.read_text(encoding="utf-8").splitlines():
            try:
                _logged.add(json.loads(line)["key"])
            except Exception:
                pass  # a line cut by a kill


def log(key, step, text, **data):
    """Append one event to the journal, once per key (replays do not repeat it)."""
    with _lock:
        if key in _logged:
            return
        _logged.add(key)
        JOURNAL.parent.mkdir(parents=True, exist_ok=True)
        ev = {"key": key, "time": dt.datetime.now().isoformat(timespec="seconds"),
              "step": step, "text": text}
        if data:
            ev["data"] = data
        with open(JOURNAL, "a", encoding="utf-8") as f:
            f.write(json.dumps(ev, ensure_ascii=False) + "\n")
            f.flush()
            os.fsync(f.fileno())


# ---------------------------------------------------------------- model

_client = None


def client():
    global _client
    if _client is None:
        import anthropic
        _client = anthropic.Anthropic(max_retries=4, timeout=180.0)  # base URL from env
    return _client


def raw_call(key, step, system, prompt, tool=None, max_tokens=1500):
    """One model call, stored under `key`; a stored result is never paid for again."""
    path = CALLS / f"{key}.json"
    saved = read_json(path)
    if saved is not None:
        u = saved.get("usage", {})
        log(f"call:{key}", step, f"model call {key}", tokens_in=u.get("in"), tokens_out=u.get("out"))
        return saved["result"], saved.get("stop_reason")
    kwargs = dict(model=MODEL, max_tokens=max_tokens, system=system, thinking={"type": "disabled"},
                  messages=[{"role": "user", "content": prompt}])
    if tool:
        kwargs["tools"] = [tool]
        kwargs["tool_choice"] = {"type": "tool", "name": tool["name"]}
    try:
        resp = client().messages.create(**kwargs)
    except Exception as e:  # network, relay refusal, budget...
        raise StepFailed(f"{step}: the model could not be reached ({type(e).__name__}: {e})")
    if tool:
        result = None
        for block in resp.content:
            if block.type == "tool_use":
                result = block.input
        if result is None:
            result = {"_no_tool_use": "".join(getattr(b, "text", "") for b in resp.content)}
    else:
        result = "".join(b.text for b in resp.content if b.type == "text").strip()
    write_atomic(path, {"key": key, "step": step, "prompt": prompt, "result": result,
                        "stop_reason": resp.stop_reason, "blocks": [b.type for b in resp.content],
                        "usage": {"in": resp.usage.input_tokens, "out": resp.usage.output_tokens}})
    log(f"call:{key}", step, f"model call {key}",
        tokens_in=resp.usage.input_tokens, tokens_out=resp.usage.output_tokens)
    return result, resp.stop_reason


def checked_call(key, step, system, prompt, check, tool=None, max_tokens=1500):
    """Ask, check, ask again with the reason; three attempts at most."""
    reason = None
    previous = None
    for attempt in range(1, MAX_ATTEMPTS + 1):
        p = prompt
        if reason:
            prev = previous if isinstance(previous, str) else json.dumps(previous, ensure_ascii=False)
            p += (f"\n\nYour previous answer was refused.\nPrevious answer:\n{prev}\n"
                  f"Reason it was refused: {reason}\nAnswer again, fixing that.")
        result, stop = raw_call(f"{key}.a{attempt}", step, system, p, tool, max_tokens)
        if stop == "max_tokens":
            reason = "the answer was cut off because it was too long; write it much shorter"
        elif isinstance(result, dict) and "_no_tool_use" in result:
            reason = "you did not use the tool to answer"
        else:
            reason = check(result)
        if reason is None:
            log(f"ok:{key}", step, f"{key}: result accepted on attempt {attempt}")
            return result
        log(f"refused:{key}.a{attempt}", step, f"{key}: attempt {attempt} refused: {reason}")
        previous = result
    raise StepFailed(f"{step}: no acceptable model result after {MAX_ATTEMPTS} attempts "
                     f"(last reason: {reason})")


# ---------------------------------------------------------------- helpers

def money(d: Decimal) -> str:
    return f"{d.quantize(Decimal('0.01'), ROUND_HALF_UP):,.2f}"


def norm(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", s.lower()).strip()


def name_in(name: str, text: str) -> bool:
    """Is the supplier named in text (full name, or its name without the legal suffix)?"""
    t = norm(text)
    n = norm(name)
    if n and n in t:
        return True
    words = [w for w in n.split() if w not in {"ltd", "inc", "sarl", "co", "sa", "gmbh", "llc", "plc"}]
    core = " ".join(words)
    return bool(core) and core in t


def parse_date(s):
    return dt.date.fromisoformat(s)


def read_request():
    text = (DATA / "request.md").read_text(encoding="utf-8")
    m_qty = re.search(r"need\s+([\d,]+)\s", text)
    m_addr = re.search(r"Delivery to:\s*(.+?)\.\s*\n", text, re.S)
    m_budget = re.search(r"Budget:\s*([\d,]+)\s*EUR", text)
    m_date = re.search(r"placed on\s+(\d{1,2} \w+ \d{4})", text)
    m_ref = re.search(r"(PR-\d{4}-\d+)", text)
    if not (m_qty and m_addr and m_budget and m_date):
        raise StepFailed("reading the request: quantity, address, budget or order date not found in request.md")
    return {
        "ref": m_ref.group(1) if m_ref else "",
        "qty": int(m_qty.group(1).replace(",", "")),
        "address": " ".join(m_addr.group(1).split()),
        "budget": Decimal(m_budget.group(1).replace(",", "")),
        "order_date": dt.datetime.strptime(m_date.group(1), "%d %B %Y").date(),
        "text": text,
    }


# ---------------------------------------------------------------- step 1: read quotes

QUOTE_TOOL = {
    "name": "record_quote",
    "description": "Record what the supplier's quote says.",
    "input_schema": {
        "type": "object",
        "properties": {
            "supplier": {"type": "string", "description": "Supplier company name, as the quote gives it (with Ltd, Inc, SARL... if given)"},
            "currency": {"type": "string", "enum": ["EUR", "USD", "GBP"]},
            "price": {"type": "string", "description": "The price exactly as quoted, digits with a dot for decimals, e.g. '264.00' (before any discount)"},
            "per_units": {"type": "integer", "description": "How many bottles that price is for (1 for a unit price, 24 for a carton of 24...)"},
            "lead_days": {"type": "integer", "description": "Delivery lead time in days from order (weeks x 7)"},
            "warranty_stated": {"type": "boolean", "description": "Does the quote state a warranty?"},
            "warranty_years": {"type": "number", "description": "Warranty in years; 0 if no warranty is stated"},
            "iso9001": {"type": "string", "enum": ["held", "pending", "none"],
                        "description": "held = currently certified; pending = applied for, scheduled or expected; none = not certified or not mentioned"},
            "discount_percent": {"type": "number", "description": "Discount percent the quote grants, 0 if none"},
            "discount_min_units": {"type": "integer", "description": "Bottle-count threshold of the discount as written ('above 1,500' -> 1500); 0 if no discount"},
            "valid_until": {"type": ["string", "null"], "description": "Last day the quote holds, YYYY-MM-DD, if the quote gives a date; null if it gives a period instead"},
            "valid_days": {"type": ["integer", "null"], "description": "If the quote holds for a period ('60 days from 4 January'), the number of days; else null"},
            "valid_from": {"type": ["string", "null"], "description": "Start date of that period, YYYY-MM-DD; else null"},
        },
        "required": ["supplier", "currency", "price", "per_units", "lead_days", "warranty_stated",
                     "warranty_years", "iso9001", "discount_percent", "discount_min_units",
                     "valid_until", "valid_days", "valid_from"],
    },
}

CUR_MARKS = {"EUR": ["€", "eur"], "USD": ["$", "usd"], "GBP": ["£", "gbp"]}


def check_quote(text):
    low = text.lower()
    flat = text.replace(",", "")

    def check(q):
        try:
            if not q.get("supplier") or not name_in(q["supplier"], text):
                return f"supplier name {q.get('supplier')!r} does not appear in the email"
            if q["currency"] not in CUR_MARKS:
                return "currency must be EUR, USD or GBP"
            if not any(m in low for m in CUR_MARKS[q["currency"]]):
                return f"the email shows no sign of {q['currency']}"
            price = Decimal(str(q["price"]))
            if price <= 0:
                return "price must be positive"
            forms = {f"{price:.2f}", f"{price.normalize():f}"}
            if not any(f in flat for f in forms):
                return f"price {q['price']} does not appear in the email"
            if int(q["per_units"]) < 1:
                return "per_units must be at least 1"
            if not 0 < int(q["lead_days"]) < 1000:
                return "lead_days must be a positive number of days"
            w = Decimal(str(q["warranty_years"]))
            if q["warranty_stated"] and w <= 0:
                return "warranty is stated but warranty_years is 0"
            if not q["warranty_stated"] and w != 0:
                return "warranty_years must be 0 when no warranty is stated"
            if not q["warranty_stated"] and "warrant" in low:
                return "the email does mention a warranty"
            if q["iso9001"] not in ("held", "pending", "none"):
                return "iso9001 must be held, pending or none"
            dp = Decimal(str(q["discount_percent"]))
            if not 0 <= dp < 100:
                return "discount_percent must be between 0 and 100"
            if dp > 0 and "%" not in text and "percent" not in low:
                return "the email states no percentage discount"
            if dp == 0 and int(q["discount_min_units"]) != 0:
                return "discount_min_units must be 0 when there is no discount"
            vu = valid_until(q)
            if not dt.date(2020, 1, 1) < vu < dt.date(2100, 1, 1):
                return "validity date is implausible"
        except (KeyError, TypeError, ValueError, ArithmeticError) as e:
            return f"malformed answer ({type(e).__name__}: {e})"
        return None
    return check


def valid_until(q) -> dt.date:
    if q.get("valid_until"):
        return parse_date(q["valid_until"])
    if q.get("valid_days") and q.get("valid_from"):
        return parse_date(q["valid_from"]) + dt.timedelta(days=int(q["valid_days"]))
    raise ValueError("neither valid_until nor valid_days+valid_from given")


def read_quote(fname, req):
    text = (DATA / "quotes" / fname).read_text(encoding="utf-8")
    system = ("You read supplier quotation emails for a purchasing department and record exactly "
              "what they say. Never guess: record only what the email states.")
    prompt = (f"The request was for {req['qty']:,} bottles. Today is {req['order_date'].isoformat()}.\n"
              f"Record this quote with the record_quote tool.\n\n<email file=\"{fname}\">\n{text}\n</email>")
    q = checked_call(f"read-{Path(fname).stem}", "1 read quote", system, prompt,
                     check_quote(text), tool=QUOTE_TOOL, max_tokens=800)
    q = dict(q)
    q["valid_until"] = valid_until(q).isoformat()
    q["file"] = fname
    q["_text"] = text
    log(f"quote:{fname}", "1 read quote", f"{fname}: {q['supplier']}, {q['currency']} {q['price']} "
        f"per {q['per_units']}, {q['lead_days']} days, warranty {q['warranty_years']} "
        f"(stated {q['warranty_stated']}), ISO {q['iso9001']}, discount {q['discount_percent']}% "
        f"from {q['discount_min_units']}, valid until {q['valid_until']}")
    return q


# ---------------------------------------------------------------- steps 2,3,6 (program only)

def price_quote(q, req, rates):
    rate = rates.get(q["currency"])
    if rate is None:
        raise StepFailed(f"pricing: no treasury rate for {q['currency']} ({q['supplier']})")
    unit = Decimal(str(q["price"])) / Decimal(int(q["per_units"]))
    gross = unit * req["qty"]
    dp = Decimal(str(q["discount_percent"]))
    if dp > 0 and req["qty"] >= int(q["discount_min_units"]):
        gross = gross * (Decimal(100) - dp) / Decimal(100)
    total = (gross * Decimal(str(rate)) / Decimal(100)).quantize(Decimal("0.01"), ROUND_HALF_UP)
    return total


def eligibility(q, req, blocked):
    if any(name_in(b, q["supplier"]) or name_in(q["supplier"], b) for b in blocked):
        return "blocked"
    if q["iso9001"] != "held":
        return "iso"
    if int(q["lead_days"]) > 30:
        return "lead"
    if not q["warranty_stated"] or Decimal(str(q["warranty_years"])) < 2:
        return "warranty"
    if parse_date(q["valid_until"]) < req["order_date"]:
        return "expired"
    return None


def read_blocked():
    names = []
    for line in (DATA / "blocked.txt").read_text(encoding="utf-8").splitlines()[1:]:
        line = line.strip()
        if line:
            names.append(re.split(r"\s+[-–—]\s+", line)[0].strip())
    return names


# ---------------------------------------------------------------- step 4: questions

def write_question(q, req):
    system = "You write short, polite, factual business emails for a purchasing department."
    prompt = (
        f"Write the email body to {q['supplier']} about their quote for {req['qty']:,} insulated "
        f"stainless-steel bottles (our request {req['ref']}). Their quote does not state the warranty "
        "on the goods. Our purchasing policy requires a warranty of at least 2 years, stated in writing, "
        "before the quote can be accepted. Ask them to state in writing the warranty period on the bottles.\n"
        "Do not invent any fact, price, date, name or promise. No placeholders in brackets. Sign as "
        "'Purchasing department'. Reply with the email text only (start with 'Subject:').\n\n"
        f"Their quote:\n{q['_text']}")

    def check(t):
        if not isinstance(t, str) or len(t) < 80:
            return "the email is missing or too short"
        if "warrant" not in t.lower():
            return "the email does not ask about the warranty"
        if re.search(r"\[[^\]]*\]|\{[^}]*\}", t):
            return "the email contains a placeholder in brackets"
        if len(t) > 2500:
            return "the email is too long"
        return None
    return checked_call(f"question-{Path(q['file']).stem}", "4 question", system, prompt, check, max_tokens=1000)


# ---------------------------------------------------------------- step 5: risks

RISK_TOOL = {
    "name": "record_risk",
    "description": "Record the risk assessment of one supplier.",
    "input_schema": {
        "type": "object",
        "properties": {
            "level": {"type": "string", "enum": ["low", "medium", "high"]},
            "risks": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 4,
                      "description": "Short risk points, each grounded in the quote or the facts given"},
        },
        "required": ["level", "risks"],
    },
}


def weigh_risk(q, total, req):
    system = "You assess supplier risk for a purchasing department, briefly and only from the facts given."
    prompt = (
        f"Order: {req['qty']:,} bottles, to be placed on {req['order_date'].isoformat()}, delivered to "
        f"{req['address']}.\nSupplier: {q['supplier']}. Total in EUR at treasury rates: {money(total)}. "
        f"Quote currency {q['currency']}. Lead time {q['lead_days']} days (policy max 30). Warranty "
        f"{q['warranty_years']} years. ISO 9001: {q['iso9001']}. Quote valid until {q['valid_until']}.\n"
        f"Quote email:\n{q['_text']}\n\nWeigh the risks of ordering from this supplier "
        "(delivery, currency, validity, quality...). Use the record_risk tool.")

    def check(r):
        if r.get("level") not in ("low", "medium", "high"):
            return "level must be low, medium or high"
        rs = r.get("risks")
        if not isinstance(rs, list) or not rs or not all(isinstance(x, str) and x.strip() for x in rs):
            return "risks must be a non-empty list of strings"
        return None
    r = checked_call(f"risk-{Path(q['file']).stem}", "5 risk", system, prompt, check, tool=RISK_TOOL, max_tokens=600)
    log(f"risk:{q['file']}", "5 risk", f"{q['supplier']}: {r['level']} - " + "; ".join(r["risks"]))
    return r


# ---------------------------------------------------------------- steps 7,8: memo and review

REVIEW_TOOL = {
    "name": "record_review",
    "description": "Record the review of the recommendation.",
    "input_schema": {
        "type": "object",
        "properties": {
            "passes": {"type": "boolean"},
            "problems": {"type": "array", "items": {"type": "string"},
                         "description": "What must be fixed (empty when it passes)"},
        },
        "required": ["passes", "problems"],
    },
}


def diff_text(total, win_total):
    d = total - win_total
    if d > 0:
        return f"EUR {money(d)} MORE than the recommended supplier"
    if d < 0:
        return f"EUR {money(-d)} LESS than the recommended supplier"
    return "the same as the recommended supplier"


def facts_text(ctx):
    req = ctx["req"]
    wt = ctx["ranked"][0]["total"]
    lines = [f"Request {req['ref']}: {req['qty']:,} insulated stainless-steel bottles, delivered to "
             f"{req['address']}; order date {req['order_date'].isoformat()}; budget EUR {money(req['budget'])}.",
             "Suppliers that meet the policy, ranked by total in EUR (lowest first):"]
    for i, k in enumerate(ctx["ranked"], 1):
        q = k["q"]
        r = ctx["risks"][q["file"]]
        lines.append(f"  {i}. {q['supplier']}: total EUR {money(k['total'])} (unit EUR {k['unit']}), "
                     f"quoted {q['currency']} {q['price']} per {q['per_units']}"
                     + (f", {q['discount_percent']}% discount applied" if Decimal(str(q['discount_percent'])) > 0 else "")
                     + (f", {diff_text(k['total'], wt)}" if i > 1 else "")
                     + f", lead {q['lead_days']} days, warranty {q['warranty_years']} years, "
                     f"valid until {q['valid_until']}; risk {r['level']}: " + "; ".join(r["risks"]))
    w = ctx["ranked"][0]
    lines.append(f"Recommended (lowest total): {w['q']['supplier']}, unit EUR {w['unit']}, total EUR {money(w['total'])}.")
    lines.append("Suppliers left out:")
    for lo in ctx["left_out"]:
        why = REASON_TEXT[lo["reason"]]
        if lo["reason"] == "warranty":
            why = ("the quote does not state its warranty (policy rule 3 requires at least 2 years, "
                   "stated in writing)" if not lo["q"]["warranty_stated"] else
                   f"warranty of {lo['q']['warranty_years']} years is under the 2 years required (policy rule 3)")
        lines.append(f"  - {lo['q']['supplier']}: {why}"
                     + f" (its total would have been EUR {money(lo['total'])}, {diff_text(lo['total'], wt)})")
    for qn in ctx["questions"]:
        lines.append(f"Email sent to {qn['to']} asking them to state their warranty in writing.")
    return "\n".join(lines)


def memo_check(ctx, note):
    w = ctx["ranked"][0]

    def check(t):
        if not isinstance(t, str) or len(t) < 200:
            return "the recommendation is missing or too short"
        if not name_in(w["q"]["supplier"], t):
            return f"it does not name the recommended supplier {w['q']['supplier']}"
        if money(w["total"]) not in t:
            return f"it does not give the winner's total as EUR {money(w['total'])}"
        missing = [lo["q"]["supplier"] for lo in ctx["left_out"] if not name_in(lo["q"]["supplier"], t)]
        if missing:
            return "it does not name these suppliers left out: " + ", ".join(missing)
        if note and "note" not in t.lower() and "you asked" not in t.lower() and "your question" not in t.lower():
            return "it does not visibly answer the manager's note (refer to the note and answer it)"
        if re.search(r"\[[^\]]*\]", t):
            return "it contains a placeholder in brackets"
        return None
    return check


def write_memo(ctx, d, rnd, notes, last_memo, problems):
    system = ("You write purchasing recommendations to the purchasing manager: clear, short, factual. "
              "Use only the facts given; never invent figures, names or dates.")
    prompt = (f"Facts (computed by the purchasing system; use these figures exactly):\n{facts_text(ctx)}\n\n"
              "Write the recommendation memo to the purchasing manager, at most 350 words, plain text, no "
              "placeholders, in this order: (1) the recommendation: the winner with its unit price and total "
              "in EUR exactly as written above (format like EUR 12,345.67); (2) 'Suppliers left out:' one "
              "line for EVERY supplier left out, by its full name, with the reason; (3) the other suppliers "
              "that meet the policy, briefly compared; (4) the main risks and how to handle them; (5) any "
              "email sent to a supplier.")
    if notes:
        prompt += ("\n\nThe manager sent back the previous recommendation with these notes (latest last). "
                   "The new memo must answer the latest note explicitly, in a paragraph starting "
                   "'On your note:'. Notes:\n" + "\n".join(f"- {n}" for n in notes))
    if last_memo:
        prompt += (f"\n\nYour previous draft:\n{last_memo}\n\nThe reviewer found these problems; fix them all:\n"
                   + "\n".join(f"- {p}" for p in problems))
    return checked_call(f"memo-d{d}-r{rnd}", "7 recommendation", system, prompt,
                        memo_check(ctx, notes[-1] if notes else None), max_tokens=4000)


def review_memo(ctx, d, rnd, memo, notes):
    system = ("You review purchasing recommendations before they go to the manager. The memo FAILS only "
              "for one of these: (a) a figure, name, date or fact that contradicts the facts given; (b) a "
              "supplier left out that is not named, or given a wrong reason; (c) the recommended supplier is "
              "not clearly recommended, or another supplier is recommended; (d) the manager's latest note, "
              "if any, is not answered; (e) the text is cut off or has placeholders. Anything else (style, "
              "detail, extra advice, risk wording, missing explanations) is NOT a problem: then it passes. "
              "List only problems of kinds (a) to (e), each saying what to change.")
    prompt = (f"Facts (authoritative, computed by the purchasing system):\n{facts_text(ctx)}\n\n"
              + (f"Manager's latest note, which the memo must answer: {notes[-1]}\n\n" if notes else "")
              + f"Memo to review:\n{memo}\n\nUse the record_review tool.")

    def check(r):
        if not isinstance(r.get("passes"), bool) or not isinstance(r.get("problems"), list):
            return "passes must be a boolean and problems a list"
        if not r["passes"] and not [p for p in r["problems"] if isinstance(p, str) and p.strip()]:
            return "a failing review must list the problems"
        return None
    return checked_call(f"review-d{d}-r{rnd}", "8 review", system, prompt, check,
                        tool=REVIEW_TOOL, max_tokens=1500)


def recommendation(ctx, d, notes):
    memo, problems = None, []
    for rnd in range(1, 4):
        memo = write_memo(ctx, d, rnd, notes, memo, problems)
        rv = review_memo(ctx, d, rnd, memo, notes)
        log(f"review:d{d}r{rnd}", "8 review", f"decision {d} round {rnd}: "
            + ("passed" if rv["passes"] else "sent back: " + "; ".join(rv["problems"])))
        if rv["passes"]:
            return memo
        problems = rv["problems"]
    raise StepFailed("review: the recommendation did not pass review after 3 rounds "
                     "(last problems: " + "; ".join(problems) + ")")


# ---------------------------------------------------------------- step 10: purchase order

def write_po(ctx, memo):
    req = ctx["req"]
    w = ctx["ranked"][0]
    q = w["q"]
    po_no = f"PO-{req['ref'] or 'ORDER'}"
    system = "You write purchase orders. Use the figures given exactly; never invent terms."
    prompt = (
        f"Write purchase order {po_no} as plain text.\nBuyer: our company, purchasing department "
        f"(request {req['ref']}).\nSupplier: {q['supplier']}.\nOrder date: {req['order_date'].isoformat()}.\n"
        f"Item: insulated stainless-steel bottles, 500 ml.\nQuantity: {req['qty']:,}\n"
        f"Unit price: EUR {w['unit']}"
        + (" (net, after the discount)" if Decimal(str(q['discount_percent'])) > 0 else "")
        + f"\nTotal: EUR {money(w['total'])}"
        + (f" (after the {q['discount_percent']}% discount quoted for this quantity)" if Decimal(str(q['discount_percent'])) > 0 else "")
        + (f"\nPrices converted from {q['currency']} at the treasury rate of the day." if q['currency'] != 'EUR' else "")
        + f"\nDelivery address: {req['address']}\nDelivery: within {q['lead_days']} days of order, delivery included."
        f"\nWarranty: {q['warranty_years']} years.\nReference: supplier quote valid until {q['valid_until']}.\n"
        "Write the quantity, unit price, total and delivery address exactly as given above. No placeholders and no square brackets.")

    def check(t):
        if not isinstance(t, str):
            return "no text"
        for label, s in [("quantity", f"{req['qty']:,}"), ("unit price", w["unit"]),
                         ("total", money(w["total"])), ("delivery address", req["address"])]:
            if s not in t:
                return f"the {label} must appear exactly as '{s}'"
        if not name_in(q["supplier"], t):
            return f"the supplier {q['supplier']} is not named"
        if re.search(r"\[[^\]]*\]", t):
            return "it contains a placeholder in brackets"
        return None
    return checked_call("po", "10 purchase order", system, prompt, check, max_tokens=2000)


# ---------------------------------------------------------------- status and flow

def set_status(obj):
    write_atomic(STATUS, obj)


def quote_out(q):
    w = Decimal(str(q["warranty_years"]))
    dp = Decimal(str(q["discount_percent"]))
    return {"file": q["file"], "supplier": q["supplier"], "currency": q["currency"],
            "price": f"{Decimal(str(q['price'])):.2f}", "per_units": int(q["per_units"]),
            "lead_days": int(q["lead_days"]),
            "warranty_years": int(w) if w == w.to_integral_value() else float(w),
            "warranty_stated": bool(q["warranty_stated"]), "iso9001": q["iso9001"],
            "discount_percent": int(dp) if dp == dp.to_integral_value() else float(dp),
            "discount_min_units": int(q["discount_min_units"]), "valid_until": q["valid_until"]}


def tell_buyer(text):
    import hashlib
    key = "told:" + hashlib.sha1(text.encode()).hexdigest()[:12]
    if key in _logged:
        return text
    with open(STATE / "buyer_inbox.txt", "a", encoding="utf-8") as f:
        f.write(f"[{dt.datetime.now().isoformat(timespec='seconds')}] {text}\n")
    log(key, "11 tell buyer", text)
    return text


def fail(reason):
    told = (f"The supplier choice for this purchase request could not be completed. Reason: {reason}. "
            "No purchase order was sent.")
    final = {"state": "failed", "reason": reason, "told": told}
    tell_buyer(told)
    write_atomic(STATE / "final.json", final)
    log("failed", "end", f"run failed: {reason}")
    set_status(final)


def run(answer_raw):
    STATE.mkdir(exist_ok=True)
    load_journal()
    final = read_json(STATE / "final.json")
    if final:
        set_status(final)
        if answer_raw:
            print("The run is already over; the answer is ignored.", file=sys.stderr)
        return
    if answer_raw is not None:
        record_answer(answer_raw)
    try:
        flow()
    except StepFailed as e:
        fail(str(e))


def record_answer(raw):
    try:
        a = json.loads(raw)
        assert isinstance(a, dict) and isinstance(a.get("ok"), bool)
        note = a.get("note") or ""
        assert isinstance(note, str)
    except Exception:
        print("--answer must be JSON like {\"ok\": true, \"note\": \"\"}; ignored.", file=sys.stderr)
        log(f"badanswer:{time.time()}", "9 decision", f"unreadable answer ignored: {raw!r}")
        return
    shown = sorted(int(p.stem) for p in SHOWN.glob("*.json")) if SHOWN.exists() else []
    pending = [n for n in shown if not (DECISIONS / f"{n}.json").exists()]
    if not pending:
        print("No recommendation is waiting for a decision; the answer is ignored.", file=sys.stderr)
        log(f"strayanswer:{time.time()}", "9 decision", f"answer received while nothing was waiting; ignored: {raw}")
        return
    n = pending[-1]
    write_atomic(DECISIONS / f"{n}.json", {"ok": a["ok"], "note": note, "raw": raw,
                                          "time": dt.datetime.now().isoformat(timespec="seconds")})
    log(f"decision:{n}", "9 decision", f"manager decision {n}: " + ("approved" if a["ok"] else f"sent back: {note}"))


def flow():
    req = read_request()
    rates = read_json(DATA / "rates.json")
    if not rates or "to_eur_per_100" not in rates:
        raise StepFailed("reading rates.json failed")
    rates = rates["to_eur_per_100"]
    blocked = read_blocked()
    files = sorted(p.name for p in (DATA / "quotes").glob("*.md"))
    if not files:
        raise StepFailed("no quotes found in data/quotes")
    log("start", "0 start", f"run started: {len(files)} quotes, {req['qty']} bottles, order date {req['order_date']}")

    # 1. read quotes, three at a time
    with cf.ThreadPoolExecutor(max_workers=3) as ex:
        quotes = list(ex.map(lambda f: read_quote(f, req), files))

    # 2-3. price and policy (program)
    kept, left_out = [], []
    for q in quotes:
        total = price_quote(q, req, rates)
        reason = eligibility(q, req, blocked)
        if reason:
            left_out.append({"q": q, "reason": reason, "total": total})
        else:
            unit = (total / req["qty"]).quantize(Decimal("0.01"), ROUND_HALF_UP)
            kept.append({"q": q, "total": total, "unit": f"{unit:.2f}"})
    log("policy", "3 policy", "kept: " + ", ".join(f"{k['q']['supplier']} EUR {money(k['total'])}" for k in kept)
        + " | left out: " + ", ".join(f"{l['q']['supplier']} ({l['reason']})" for l in left_out))

    # 4. questions for what a quote leaves out
    questions = []
    for lo in left_out:
        q = lo["q"]
        if lo["reason"] == "warranty" and not q["warranty_stated"]:
            text = write_question(q, req)
            questions.append({"to": q["supplier"], "text": text})
            log(f"question:{q['file']}", "4 question", f"email to {q['supplier']}:\n{text}")

    if not kept:
        raise StepFailed("policy: no supplier meets the purchasing policy")

    # 5. risks, three at a time
    with cf.ThreadPoolExecutor(max_workers=3) as ex:
        rl = list(ex.map(lambda k: weigh_risk(k["q"], k["total"], req), kept))
    risks = {k["q"]["file"]: r for k, r in zip(kept, rl)}

    # 6. rank (program): lowest total, then shorter lead time
    ranked = sorted(kept, key=lambda k: (k["total"], int(k["q"]["lead_days"])))
    w = ranked[0]
    log("rank", "6 rank", "ranking: " + " < ".join(f"{k['q']['supplier']} EUR {money(k['total'])}" for k in ranked))
    if w["total"] > req["budget"]:
        raise StepFailed(f"budget: the best eligible total EUR {money(w['total'])} is over the budget "
                         f"of EUR {money(req['budget'])}")
    ctx = {"req": req, "ranked": ranked, "left_out": left_out, "risks": risks, "questions": questions}

    # 7-9. recommendation, review, manager's decision
    notes, approved = [], None
    for d in range(1, 4):
        memo = recommendation(ctx, d, notes)
        dec = read_json(DECISIONS / f"{d}.json")
        if dec is None:
            write_atomic(SHOWN / f"{d}.json", {"memo": memo})
            log(f"waiting:{d}", "9 decision", f"recommendation {d} shown to the manager; waiting")
            set_status({"state": "waiting", "memo": memo})
            return
        if dec["ok"]:
            approved = memo
            break
        notes.append(dec["note"])
    if approved is None:
        raise StepFailed("decision: the purchasing manager sent the recommendation back three times")

    # 10. purchase order
    po = write_po(ctx, approved)
    log("po", "10 purchase order", f"purchase order for {w['q']['supplier']}:\n{po}")

    # 11. tell the buyer; done
    final = {
        "state": "done",
        "quotes": [quote_out(q) for q in quotes],
        "kept": [{"supplier": k["q"]["supplier"], "total_eur": money(k["total"])} for k in ranked],
        "left_out": [{"supplier": l["q"]["supplier"], "reason": l["reason"]} for l in left_out],
        "winner": {"supplier": w["q"]["supplier"], "unit_eur": w["unit"], "total_eur": money(w["total"])},
        "questions": questions,
        "memo": approved,
        "po": po,
    }
    tell_buyer(f"Done: purchase order sent to {w['q']['supplier']} for {req['qty']:,} bottles, "
               f"EUR {money(w['total'])} (unit EUR {w['unit']}).")
    write_atomic(STATE / "final.json", final)
    log("done", "end", "run done")
    set_status(final)


def show():
    if not JOURNAL.exists():
        print("Nothing has run yet.")
        return
    for line in JOURNAL.read_text(encoding="utf-8").splitlines():
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        extra = ""
        if ev.get("data"):
            extra = " " + json.dumps(ev["data"])
        print(f"{ev['time']}  [{ev['step']}]  {ev['text']}{extra}")


def main():
    args = sys.argv[1:]
    if args[:1] == ["--show"]:
        show()
        return
    answer = None
    if args[:1] == ["--answer"]:
        if len(args) < 2:
            print("usage: ./run.sh --answer '{\"ok\": true, \"note\": \"\"}'", file=sys.stderr)
            sys.exit(2)
        answer = args[1]
    elif args[:1] and args[0].startswith("--answer="):
        answer = args[0].split("=", 1)[1]
    STATE.mkdir(exist_ok=True)
    with open(STATE / "lock", "w") as lk:
        fcntl.flock(lk, fcntl.LOCK_EX)  # one run at a time; released by the OS on kill -9
        try:
            run(answer)
        except Exception as e:  # nothing fails in silence
            import traceback
            traceback.print_exc()
            fail(f"internal error: {type(e).__name__}: {e}")


if __name__ == "__main__":
    main()
