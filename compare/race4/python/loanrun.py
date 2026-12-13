#!/usr/bin/env python3
"""Calder Bank: a day of small-business loan applications.

Plain Python + Anthropic SDK. Every side effect (model call, registry lookup,
credit report, answer received) is journaled under state/ before it is used,
so a run can be killed at any point and started again: it replays the
journal and goes on from where it stopped.
"""
import csv
import fcntl
import glob
import hashlib
import html
import io
import json
import os
import random
import re
import subprocess
import sys
import threading
import time
import traceback
import urllib.error
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timezone
from decimal import Decimal, ROUND_HALF_UP, ROUND_FLOOR, getcontext
from pathlib import Path

getcontext().prec = 50

BASE = Path(__file__).resolve().parent
DATA = BASE / "data"
APPS = DATA / "applications"
STATE = BASE / "state"
CALLS = STATE / "calls"
BUREAU_DIR = STATE / "bureau"
ANSWERS = STATE / "answers"
OUTBOX = BASE / "outbox"
STATUS = BASE / "status.json"
LOG = STATE / "log.jsonl"

MODEL = "claude-haiku-5-5"
COUNTRIES = {"GB", "FR", "DE", "ES", "IT", "CH"}
LANGS = {"en", "fr", "de", "es", "it"}
CATEGORIES = ["revenue", "payroll", "rent", "supplies", "tax", "loan_repayment",
              "financing", "internal_transfer", "other"]
DOCS = ["application", "statement", "tax_return"]
CENT = Decimal("0.01")


class Fail(Exception):
    pass


# ---------------------------------------------------------------- utilities

_log_lock = threading.Lock()


def now():
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def log(event, **kw):
    rec = {"t": now(), "event": event, **kw}
    with _log_lock:
        STATE.mkdir(parents=True, exist_ok=True)
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
            f.flush()
            os.fsync(f.fileno())


def write_json(path, obj):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + f".tmp{os.getpid()}.{threading.get_ident()}")
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def read_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (FileNotFoundError, json.JSONDecodeError):
        return default


def write_text(path, text):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + f".tmp{os.getpid()}")
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(text)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def d2(x):
    return Decimal(x).quantize(CENT, rounding=ROUND_HALF_UP)


def s2(x):
    return str(d2(x))


def commas(x):
    return f"{d2(x):,.2f}"


def alnum(s):
    return re.sub(r"[^0-9A-Za-z]", "", s or "").upper()


def digits(s):
    return re.sub(r"\D", "", s or "")


def parse_number(s):
    """Parse a bank/locale formatted number: 2 800,00 / -9.500,00 / 4'100.00 / -3200.00."""
    s = (s or "").strip().replace(" ", "").replace(" ", "").replace(" ", "").replace("'", "").replace("’", "")
    s = s.replace("€", "").replace("EUR", "").replace("CHF", "").replace("£", "").strip()
    if not s:
        return None
    neg = False
    if s.startswith("(") and s.endswith(")"):
        neg, s = True, s[1:-1]
    if s.endswith("-"):
        neg, s = True, s[:-1]
    if s.startswith("-"):
        neg, s = True, s[1:]
    elif s.startswith("+"):
        s = s[1:]
    if "," in s and "." in s:
        if s.rfind(",") > s.rfind("."):
            s = s.replace(".", "").replace(",", ".")
        else:
            s = s.replace(",", "")
    elif "," in s:
        parts = s.split(",")
        if len(parts) == 2 and len(parts[1]) in (1, 2):
            s = s.replace(",", ".")
        else:
            s = s.replace(",", "")
    elif "." in s:
        parts = s.split(".")
        if not (len(parts) == 2 and len(parts[1]) in (1, 2)):
            s = s.replace(".", "")
    if not re.fullmatch(r"\d+(\.\d+)?", s):
        return None
    v = Decimal(s)
    return -v if neg else v


def numbers_in(text):
    vals = set()
    for m in re.finditer(r"\d{1,3}(?:[ .,'  ’]\d{3})+(?:[.,]\d{1,2})?|\d+(?:[.,]\d{1,2})?", text):
        v = parse_number(m.group(0))
        if v is not None:
            vals.add(v)
    return vals


def add_months(d, n):
    y, m = divmod(d.month - 1 + n, 12)
    y += d.year
    m += 1
    import calendar
    day = min(d.day, calendar.monthrange(y, m)[1])
    return date(y, m, day)


def extract_json(text):
    a, b = text.find("{"), text.rfind("}")
    if a < 0 or b < a:
        raise ValueError("no JSON object found in the answer")
    return json.loads(text[a:b + 1])


# ---------------------------------------------------------------- documents

def doc_text(path):
    path = Path(path)
    if path.suffix == ".md" or path.suffix == ".txt":
        return path.read_text(encoding="utf-8")
    if path.suffix == ".pdf":
        r = subprocess.run(["pdftotext", "-layout", str(path), "-"], capture_output=True, text=True)
        if r.returncode != 0:
            raise Fail(f"cannot read {path.relative_to(BASE)}: {r.stderr.strip()}")
        return r.stdout
    if path.suffix == ".docx":
        with zipfile.ZipFile(path) as z:
            xml = z.read("word/document.xml").decode("utf-8")
        xml = re.sub(r"<w:tab/>", "\t", xml)
        xml = re.sub(r"<w:br/>", "\n", xml)
        xml = re.sub(r"</w:p>", "\n", xml)
        return html.unescape(re.sub(r"<[^>]+>", "", xml))
    raise Fail(f"unknown document type {path.name}")


OVERRIDES = {}   # (app, kind) -> file an applicant sent under another name
LETTER_DATE = ""


def find_doc(app, kind):
    if (app, kind) in OVERRIDES:
        return OVERRIDES[(app, kind)]
    if kind == "statement":
        cands = sorted(glob.glob(str(APPS / app / "statement.*")))
    else:
        cands = sorted(glob.glob(str(APPS / app / f"{kind}.*")))
    cands = [c for c in cands if Path(c).suffix in (".md", ".pdf", ".docx", ".csv", ".txt")]
    return Path(cands[0]) if cands else None


# ---------------------------------------------------------------- the model

_client = None
_client_lock = threading.Lock()


def client():
    global _client
    with _client_lock:
        if _client is None:
            import anthropic
            _client = anthropic.Anthropic(max_retries=0, timeout=120.0)
        return _client


def raw_call(system, messages, max_tokens, task):
    """One model call, cached by its content: a finished call is never paid twice."""
    import anthropic
    req = {"model": MODEL, "system": system, "messages": messages, "max_tokens": max_tokens}
    key = hashlib.sha256(json.dumps(req, sort_keys=True, ensure_ascii=False).encode()).hexdigest()[:32]
    path = CALLS / f"{key}.json"
    rec = read_json(path)
    if rec is not None:
        return rec["text"]
    waited, delay = 0.0, 2.0
    while True:
        try:
            resp = client().messages.create(**req)
            text = "".join(b.text for b in resp.content if getattr(b, "type", "") == "text")
            write_json(path, {"task": task, "t": now(), "request": req, "text": text,
                              "usage": {"in": resp.usage.input_tokens, "out": resp.usage.output_tokens},
                              "stop_reason": resp.stop_reason})
            log("model_call", task=task, key=key, input_tokens=resp.usage.input_tokens,
                output_tokens=resp.usage.output_tokens)
            return text
        except anthropic.APIStatusError as e:
            code = e.status_code
            if code in (408, 409, 429, 500, 502, 503, 504, 529) or code >= 500:
                ra = None
                try:
                    ra = float(e.response.headers.get("retry-after"))
                except (TypeError, ValueError):
                    pass
                pause = ra if ra is not None else min(delay, 30) * (0.75 + random.random() / 2)
                log("model_retry", task=task, status=code, wait=round(pause, 1))
                time.sleep(pause)
                waited += pause
                delay *= 2
                if waited > 3600:
                    raise Fail(f"the model API kept answering errors for an hour (last {code}) on {task}")
                continue
            raise Fail(f"the model API refused the call for {task}: HTTP {code} {str(e)[:300]}")
        except (anthropic.APIConnectionError, anthropic.APITimeoutError) as e:
            pause = min(delay, 30)
            log("model_retry", task=task, status="connection", wait=pause)
            time.sleep(pause)
            waited += pause
            delay *= 2
            if waited > 3600:
                raise Fail(f"the model API could not be reached for an hour on {task}: {e}")


def ask(task, system, user, validate, max_tokens=1500):
    """Ask the model; check the result; a refused result is asked again with the reason (3 attempts)."""
    messages = [{"role": "user", "content": user}]
    reason = None
    for attempt in range(1, 4):
        text = raw_call(system, messages, max_tokens, f"{task}#{attempt}")
        try:
            return validate(text)
        except Exception as e:  # noqa: BLE001 - every refusal reason is given back
            reason = str(e) or e.__class__.__name__
            log("model_result_refused", task=task, attempt=attempt, reason=reason)
            messages = messages + [
                {"role": "assistant", "content": text},
                {"role": "user", "content": f"Your answer was refused: {reason}\nAnswer again, in full, in the required format."}]
    raise Fail(f"the model's result for {task} was refused three times; last reason: {reason}")


def pmap(fn, items, workers=6):
    items = list(items)
    if not items:
        return []
    with ThreadPoolExecutor(max_workers=workers) as ex:
        return list(ex.map(fn, items))


# ---------------------------------------------------------------- the bureau

_bureau_lock = threading.Lock()
_bureau_last = [0.0]


def bureau(method, path, body=None, idem=None):
    base = os.environ.get("BUREAU_URL")
    if not base:
        raise Fail("BUREAU_URL is not set")
    url = base.rstrip("/") + path
    waited, delay = 0.0, 1.0
    while True:
        with _bureau_lock:
            gap = time.time() - _bureau_last[0]
            if gap < 0.6:
                time.sleep(0.6 - gap)
            _bureau_last[0] = time.time()
            data = json.dumps(body).encode() if body is not None else None
            req = urllib.request.Request(url, data=data, method=method)
            req.add_header("Accept", "application/json")
            if data is not None:
                req.add_header("Content-Type", "application/json")
            if idem:
                req.add_header("Idempotency-Key", idem)
            try:
                with urllib.request.urlopen(req, timeout=30) as r:
                    return r.status, json.loads(r.read().decode("utf-8") or "{}")
            except urllib.error.HTTPError as e:
                code = e.code
                try:
                    payload = json.loads(e.read().decode("utf-8") or "{}")
                except Exception:  # noqa: BLE001
                    payload = {}
                if code == 404:
                    return 404, payload
                if code in (429, 503) or code >= 500:
                    ra = e.headers.get("Retry-After")
                    try:
                        pause = float(ra)
                    except (TypeError, ValueError):
                        pause = min(delay, 20)
                    pause = max(pause, 0.6)
                else:
                    raise Fail(f"the bureau refused {method} {path}: HTTP {code} {payload}")
            except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as e:
                code = f"connection: {e}"
                pause = min(delay, 20)
        log("bureau_retry", call=f"{method} {path}", status=str(code), wait=pause)
        time.sleep(pause)
        waited += pause
        delay *= 2
        if waited > 3600:
            raise Fail(f"the bureau kept failing for an hour on {method} {path} (last {code})")


def registry(country, number):
    path = BUREAU_DIR / f"registry_{country}_{number}.json"
    rec = read_json(path)
    if rec is None:
        code, payload = bureau("GET", f"/companies/{country}/{number}")
        rec = {"found": code == 200, "entry": payload if code == 200 else None}
        write_json(path, rec)
        log("registry_lookup", company=f"{country}/{number}", found=rec["found"],
            status=(payload or {}).get("status"))
    return rec


def credit_report(run_id, country, number):
    path = BUREAU_DIR / f"report_{country}_{number}.json"
    rec = read_json(path)
    if rec is None:
        # the same key on every attempt: a report answered before a crash is given back, not billed again
        idem = f"calder-{run_id}-{country}-{number}"
        code, payload = bureau("POST", "/reports", {"country": country, "number": number}, idem=idem)
        if code != 200:
            raise Fail(f"the bureau has no credit report for {country}/{number} (HTTP {code})")
        rec = payload
        write_json(path, rec)
        log("credit_report_bought", company=f"{country}/{number}", report_id=rec.get("report_id"),
            price_eur=rec.get("price_eur"))
    return rec


# ---------------------------------------------------------------- statements

DATE_RES = [
    (re.compile(r"^(\d{4})-(\d{2})-(\d{2})$"), lambda m: date(int(m[1]), int(m[2]), int(m[3]))),
    (re.compile(r"^(\d{1,2})[./-](\d{1,2})[./-](\d{4})$"), lambda m: date(int(m[3]), int(m[2]), int(m[1]))),
    (re.compile(r"^(\d{1,2})[./-](\d{1,2})[./-](\d{2})$"), lambda m: date(2000 + int(m[3]), int(m[2]), int(m[1]))),
]


def parse_date(s):
    s = (s or "").strip().strip('"')
    for rx, fn in DATE_RES:
        m = rx.match(s)
        if m:
            try:
                return fn(m)
            except ValueError:
                return None
    return None


H_DESC = {"description", "libellé", "libelle", "verwendungszweck", "concepto", "descrizione", "buchungstext",
          "details", "narrative", "descripción", "descripcion", "texte"}
H_AMOUNT = {"amount", "betrag", "importe", "importo", "montant", "value"}
H_DEBIT = {"débit", "debit", "addebito", "soll", "cargo", "paid out", "money out", "lastschrift", "uscite"}
H_CREDIT = {"crédit", "credit", "accredito", "haben", "abono", "paid in", "money in", "entrate"}
H_CURR = {"währung", "waehrung", "divisa", "currency", "devise", "moneda"}


def parse_statement(path, country):
    text = path.read_text(encoding="utf-8-sig")
    lines = text.splitlines()
    delim = None
    first = None
    for i, line in enumerate(lines):
        for dl in (";", ",", "\t", "|"):
            row = next(csv.reader([line], delimiter=dl))
            if len(row) >= 3 and parse_date(row[0]):
                delim, first = dl, i
                break
        if delim:
            break
    if delim is None or first == 0:
        raise Fail(f"cannot find the table in {path.relative_to(BASE)}")
    header = [h.strip().strip('"').lower() for h in next(csv.reader([lines[first - 1]], delimiter=delim))]

    def col(names):
        for j, h in enumerate(header):
            if h in names:
                return j
        return None

    c_desc, c_amt, c_deb, c_cred, c_cur = col(H_DESC), col(H_AMOUNT), col(H_DEBIT), col(H_CREDIT), col(H_CURR)
    rows = [r for r in csv.reader(lines[first:], delimiter=delim) if r and parse_date(r[0])]
    if c_desc is None:  # the column with the longest text
        lens = [sum(len(r[j]) for r in rows if j < len(r) and parse_number(r[j]) is None) for j in range(len(header))]
        c_desc = max(range(len(header)), key=lambda j: lens[j])
    if c_amt is None and (c_deb is None or c_cred is None):
        raise Fail(f"cannot find the amount columns in {path.relative_to(BASE)} (header {header})")
    preamble = "\n".join(lines[:first - 1])
    currency = None
    txs = []
    for r in rows:
        r = r + [""] * (len(header) - len(r))
        d = parse_date(r[0])
        if c_amt is not None:
            amt = parse_number(r[c_amt])
        else:
            deb, cred = parse_number(r[c_deb]), parse_number(r[c_cred])
            amt = (cred or Decimal(0)) - abs(deb or Decimal(0))
        if amt is None or amt == 0:
            continue
        if c_cur is not None and r[c_cur].strip():
            cur = r[c_cur].strip().upper()
            if currency and cur != currency:
                raise Fail(f"{path.relative_to(BASE)} mixes currencies {currency} and {cur}")
            currency = cur
        txs.append({"date": d.isoformat(), "description": r[c_desc].strip(), "amount": str(amt)})
    if not currency:
        for cur, pat in (("CHF", r"\bCHF\b"), ("GBP", r"\bGBP\b|£"), ("USD", r"\bUSD\b"), ("EUR", r"\bEUR\b|€")):
            if re.search(pat, preamble):
                currency = cur
                break
    if not currency:
        currency = {"GB": "GBP", "CH": "CHF"}.get(country, "EUR")
    inside = [t for t in txs if "2027-03-01" <= t["date"] <= "2027-05-31"]
    if len(inside) != len(txs):
        log("statement_rows_outside_period", file=str(path.relative_to(BASE)), dropped=len(txs) - len(inside))
    if not inside:
        raise Fail(f"no transactions from March to May 2027 in {path.relative_to(BASE)}")
    return currency, inside


# ---------------------------------------------------------------- run inputs

def run_request():
    t = (DATA / "request.md").read_text(encoding="utf-8")
    m = re.search(r"Run date:\s*(\d{4}-\d{2}-\d{2})", t)
    if not m:
        raise Fail("no run date in data/request.md")
    head = re.search(r"Asked by:\s*(.+)", t)
    em = re.search(r"\(([^)@\s]+@[^)\s]+)\)", head.group(1)) if head else None
    uw = re.search(r"Underwriter:\s*(.+)", t)
    cc = re.search(r"Credit committee:\s*(\S+)", t)
    return {"run_date": date.fromisoformat(m.group(1)),
            "head": head.group(1).strip() if head else "head of lending",
            "head_email": em.group(1) if em else "head-of-lending",
            "underwriter": uw.group(1).strip() if uw else "underwriter",
            "committee": cc.group(1).strip() if cc else "credit-committee"}


def rates():
    r = read_json(DATA / "rates.json")
    out = {"EUR": Decimal(100)}
    for k, v in r["eur_per_100"].items():
        out[k.upper()] = Decimal(v)
    return out


def policy_text():
    return (DATA / "policy.md").read_text(encoding="utf-8")


# ---------------------------------------------------------------- model tasks

SYS_READER = ("You read documents for Calder Bank's small-business lending desk. "
              "Answer with one JSON object only, no prose, no code fences.")


def read_form(app, policy):
    path = find_doc(app, "application")
    text = doc_text(path)
    excl = re.search(r"3\. \*\*Purpose\.\*\*(.+?)(?=\n\d\. \*\*)", policy, re.S)
    excl = excl.group(1).strip() if excl else "crypto-assets, gambling, weapons, buying land or buildings to sell them on"
    user = f"""Read this loan application form ({path.name}) and give its fields.

<form>
{text}
</form>

The bank's policy on purposes: {excl}

Answer with this JSON:
{{"company": "the company name as written",
 "country": "two-letter code of the country where the company is registered: GB, FR, DE, ES, IT or CH",
 "registration": "the company registration number exactly as written, without the name of the register, court or city and without words like SIREN, CIF, P. IVA, IDI, HRB is kept (e.g. 'HRB 48812', '812 345 678', 'CHE-109.322.716', 'B-48217733')",
 "incorporated": "date of incorporation as YYYY-MM-DD",
 "contact": "contact person",
 "email": "the email address",
 "language": "language the form is written in: en, fr, de, es or it",
 "amount_eur": "amount asked in euros, digits with a dot for decimals, e.g. 80000.00",
 "term_months": 48,
 "purpose": "the purpose, translated into English",
 "purpose_excluded": true or false (is the purpose one the policy excludes?),
 "purpose_reasoning": "one sentence"}}"""

    def check(answer):
        j = extract_json(answer)
        low = text.lower()
        for k in ("company", "country", "registration", "email", "language", "amount_eur", "term_months", "purpose"):
            if j.get(k) in (None, ""):
                raise ValueError(f"field {k} is missing")
        if j["country"] not in COUNTRIES:
            raise ValueError(f"country must be one of {sorted(COUNTRIES)}")
        if j["language"] not in LANGS:
            raise ValueError(f"language must be one of {sorted(LANGS)}")
        if j["email"].lower() not in low:
            raise ValueError(f"the email {j['email']} is not in the form")
        reg = alnum(j["registration"])
        if not reg or reg not in alnum(text):
            raise ValueError(f"the registration number {j['registration']} is not in the form")
        if re.match(r"^(SIREN|SIRET|RCS|PIVA|IVA|CIF|NIF|IDI|UID|NO|NR|VAT|COMPANY)", reg):
            raise ValueError("give the registration number only, without the register's name or a label")
        amt = Decimal(str(j["amount_eur"]).replace(",", ""))
        if amt <= 0 or str(int(amt)) not in digits(text):
            raise ValueError(f"the amount {j['amount_eur']} does not match the form")
        term = int(j["term_months"])
        if term <= 0 or not re.search(rf"\b{term}\b", text):
            raise ValueError(f"the term {term} is not in the form")
        if not isinstance(j.get("purpose_excluded"), bool):
            raise ValueError("purpose_excluded must be true or false")
        if j["company"].lower() not in low:
            raise ValueError(f"the company name {j['company']} is not written so in the form")
        return {"company": j["company"].strip(), "country": j["country"], "registration_form": j["registration"],
                "registration": reg, "incorporated": j.get("incorporated"), "contact": j.get("contact", ""),
                "email": j["email"].strip(), "language": j["language"], "amount": s2(amt), "term": term,
                "purpose": j["purpose"], "purpose_excluded": j["purpose_excluded"],
                "purpose_reasoning": j.get("purpose_reasoning", "")}

    return ask(f"read_form:{app}", SYS_READER, user, check, 800)


def read_tax_return(app):
    path = find_doc(app, "tax_return")
    text = doc_text(path)
    user = f"""Read this 2026 tax return ({path.name}) and give the year's turnover (revenue / sales, not profit, not assets).

<tax_return>
{text}
</tax_return>

Answer with this JSON: {{"turnover": "digits with a dot for decimals, e.g. 470000.00", "currency": "EUR, GBP, CHF or USD", "year": 2026}}"""

    def check(answer):
        j = extract_json(answer)
        t = Decimal(str(j["turnover"]).replace(",", ""))
        if t <= 0 or str(int(t)) not in digits(text):
            raise ValueError(f"the turnover {j['turnover']} is not in the tax return")
        cur = str(j.get("currency", "")).upper()
        if cur not in ("EUR", "GBP", "CHF", "USD"):
            raise ValueError("currency must be EUR, GBP, CHF or USD")
        return {"turnover": str(t), "currency": cur}

    return ask(f"read_tax_return:{app}", SYS_READER, user, check, 300)


def categorize(app, form, txs):
    listing = "\n".join(f"{i + 1} | {'IN ' if Decimal(t['amount']) > 0 else 'OUT'} | {abs(Decimal(t['amount']))} | {t['description']}"
                        for i, t in enumerate(txs))
    user = f"""These are the transactions of the bank account of {form['company']} ({form['country']}), March to May 2027, as its bank exported them.
Put each transaction in one category:
- revenue: money in from customers for goods or services (invoice payments, card-terminal settlements). A credit paying an invoice is revenue whoever the customer is (a council, a bank, a company).
- payroll: salaries and wages.
- rent: rent of premises.
- supplies: goods, materials, services and equipment for the business (suppliers, energy, fuel, cloud, maintenance).
- tax: taxes and VAT paid to the tax authority.
- loan_repayment: instalments paid on a loan.
- financing: a loan or credit line paid out to the company (money in from a lender).
- internal_transfer: money moved between the company's own accounts (savings, deposit account), in or out.
- other: any other running cost: telephone, internet, insurance, bank fees...

Lines: number | IN or OUT | amount | description
{listing}

Answer with this JSON, one entry for every line number: {{"1": "rent", "2": "revenue", ...}}"""

    def check(answer):
        j = extract_json(answer)
        out = []
        problems = []
        for i, t in enumerate(txs):
            c = j.get(str(i + 1))
            if c not in CATEGORIES:
                problems.append(f"line {i + 1} has no valid category ({c!r})")
                continue
            inflow = Decimal(t["amount"]) > 0
            if inflow and c in ("payroll", "rent", "supplies", "tax", "loan_repayment"):
                problems.append(f"line {i + 1} is money IN, it cannot be {c}")
            if not inflow and c in ("revenue", "financing"):
                problems.append(f"line {i + 1} is money OUT, it cannot be {c}")
            out.append(c)
        extra = set(j) - {str(i + 1) for i in range(len(txs))}
        if extra:
            problems.append(f"there are no lines {sorted(extra)[:5]}")
        if problems:
            raise ValueError("; ".join(problems[:10]))
        return out

    return ask(f"categorize:{app}", SYS_READER, user, check, 2000)


LANG_NAMES = {"en": "English", "fr": "French", "de": "German", "es": "Spanish", "it": "Italian"}
STOPWORDS = {
    "en": {"the", "and", "your", "we", "you", "with", "of", "is", "to", "our", "for"},
    "fr": {"votre", "nous", "vous", "est", "avec", "les", "une", "des", "pour", "le", "au"},
    "de": {"der", "die", "das", "und", "ihr", "ihre", "wir", "sie", "mit", "ist", "für", "ihren", "den"},
    "es": {"el", "los", "su", "sus", "usted", "del", "para", "y", "le", "nuestra", "las"},
    "it": {"il", "gli", "della", "che", "sua", "vostra", "per", "è", "nostra", "di", "la", "le"},
}


def check_language(text, lang):
    words = re.findall(r"[a-zàâäçéèêëîïôöùûüßñíóúì]+", text.lower())
    counts = {l: sum(1 for w in words if w in sw) for l, sw in STOPWORDS.items()}
    best = max(counts, key=counts.get)
    if best != lang and counts[best] > counts[lang] * 1.3:
        raise ValueError(f"the text must be written in {LANG_NAMES[lang]}, it reads as {LANG_NAMES[best]}")


def fmt_amount(x, lang):
    s = f"{d2(x):,.2f}"
    if lang == "en":
        return "EUR " + s
    if lang == "fr":
        return s.replace(",", " ").replace(".", ",") + " EUR"
    return s.replace(",", "X").replace(".", ",").replace("X", ".") + " EUR"


def fmt_rate(r, lang):
    return f"{r}%" if lang == "en" else f"{r.replace('.', ',')} %"


def no_other_companies(text, app, all_forms):
    low = text.lower()
    for other, f in all_forms.items():
        if other == app or not f:
            continue
        name = f["company"].lower()
        core = re.sub(r"\b(ltd|gmbh|sas|sarl|sa|s\.a\.|s\.l\.|s\.r\.l\.|s\.p\.a\.|ug|plc)\b\.?", "", name).strip(" .,&")
        if name in low or (len(core) > 5 and core in low):
            raise ValueError(f"the text names another applicant ({f['company']}); write only about {all_forms[app]['company']}")


DOC_NAMES = {
    "application": "the completed application form",
    "statement": "the company's bank statements for March, April and May 2027 (statement.csv)",
    "tax_return": "the company's 2026 tax return",
    "registration": "the company's correct registration number (the number on the form is not found at the companies registry)",
}


def write_request(app, form, missing, all_forms, req):
    lang = form["language"]
    items = "\n".join(f"- {DOC_NAMES[m]}" + (f" (number given on the form: {form['registration_form']})" if m == "registration" else "")
                      for m in missing)
    how = " and ".join(x for x in (
        "attaching the missing document" + ("s" if sum(m in DOCS for m in missing) > 1 else "") if any(m in DOCS for m in missing) else "",
        "giving the company's correct registration number" if "registration" in missing else "") if x)
    user = f"""Write an email from Calder Bank's small-business lending desk to {form['contact']} of {form['company']}, about their loan application (EUR {form['amount']}, {form['term']} months).
Before we can go on, we need:
{items}
Ask them to reply to this email {how}, or to tell us if they withdraw the application.
Write in {LANG_NAMES[lang]}. Be short and polite. Sign as Calder Bank, small-business lending. Do not name any other company.
Answer with the email text only (no subject line, no JSON)."""

    def check(answer):
        t = answer.strip()
        if len(t) < 80:
            raise ValueError("the email is too short")
        if form["company"].lower().split()[0] not in t.lower():
            raise ValueError(f"the email must name the company {form['company']}")
        if "registration" in missing and form["registration_form"].replace(" ", "") not in t.replace(" ", "") \
                and alnum(form["registration_form"]) not in alnum(t):
            raise ValueError(f"quote the registration number on the form, {form['registration_form']}")
        check_language(t, lang)
        no_other_companies(t, app, all_forms)
        return t

    return ask(f"write_request:{app}", "You write emails for Calder Bank.", user, check, 800)


def read_reply(app, form, missing, reply):
    files = reply.get("files") or []
    user = f"""Calder Bank asked {form['company']} for: {', '.join(missing)} (registration = a corrected company registration number; the number on their form was {form['registration_form']}).
This is their reply (attached files: {files if files else 'none'}):

<reply>
{reply.get('text', '')}
</reply>

What does the reply do? Answer with this JSON:
{{"withdraws": true or false (they withdraw / no longer want the loan),
 "documents_sent": [the documents they say they attach or send, among "application", "statement", "tax_return"],
 "registration": "the corrected registration number exactly as written in the reply, or null if they give none",
 "summary": "one sentence in English"}}"""

    def check(answer):
        j = extract_json(answer)
        if not isinstance(j.get("withdraws"), bool):
            raise ValueError("withdraws must be true or false")
        docs = j.get("documents_sent") or []
        if not isinstance(docs, list) or any(d not in DOCS for d in docs):
            raise ValueError("documents_sent must be a list of application, statement, tax_return")
        reg = j.get("registration")
        if reg in ("", "null", "None"):
            reg = None
        if reg is not None:
            if not alnum(reg) or alnum(reg) not in alnum(reply.get("text", "")):
                raise ValueError(f"the registration {reg} is not written in the reply")
        return {"withdraws": j["withdraws"], "documents_sent": docs, "registration": reg,
                "summary": j.get("summary", "")}

    return ask(f"read_reply:{app}", SYS_READER, user, check, 400)


def write_letter(app, form, res, all_forms):
    lang = form["language"]
    dec = res["decision"]
    facts = [f"Applicant: {form['company']}, contact {form['contact']}.",
             f"Their application: {fmt_amount(form['amount'], lang)} over {form['term']} months; purpose (translate it): {form['purpose']}."]
    must = []
    if dec in ("approve", "counteroffer"):
        amt, pay, rate = fmt_amount(res["amount"], lang), fmt_amount(res["monthly_payment"], lang), fmt_rate(res["rate"], lang)
        facts.append(f"Decision: {'APPROVED as asked' if dec == 'approve' else 'COUNTEROFFER: a smaller loan than asked'}.")
        facts.append(f"Loan amount: {amt}. Yearly interest rate: {rate}. Term: {form['term']} months. Monthly payment: {pay}.")
        if dec == "counteroffer":
            facts.append(f"Asked was {fmt_amount(form['amount'], lang)}; the offer is less because the company's monthly cash flow, "
                         "as seen in its bank statements, covers the repayments of the smaller loan only (with the margin our policy requires).")
        must = [res["amount"], res["monthly_payment"]]
    elif dec == "withdrawn":
        facts.append("Decision: the applicant withdrew the application. Confirm the withdrawal is noted.")
    else:
        why = {
            "kyc_failed": "the company is not active at the companies registry (e.g. struck off), so we cannot lend to it",
            "too_young": "the company has been registered for less than 24 months; our policy lends only to companies registered for at least two years",
            "excluded_purpose": "the purpose of the loan is one our lending policy excludes",
            "inconsistent_revenue": "the revenue in the bank statements does not match the turnover declared in the tax return",
            "prior_default": "the credit report shows a payment default in recent years (2022 or later)",
            "low_credit_score": "the company's credit report does not meet our minimum credit standard",
            "insufficient_cash_flow": "the company's cash flow, as seen in its bank statements, is not enough to cover the repayments, even for a smaller loan",
            "underwriter_declined": "our underwriter reviewed the application and decided not to lend",
            "incomplete": "the documents or information we asked for were not provided",
        }[res["reason"]]
        facts.append(f"Decision: DECLINED. Why, in plain words: {why}.")
    user = f"""Write the letter from Calder Bank to the applicant below, telling them the decision on their small-business loan application.
{chr(10).join(facts)}
Date the letter {LETTER_DATE}. No placeholders such as [Date] or [Name].
Rules: write all of it in {LANG_NAMES[lang]}. Write any amounts exactly as given above. Give the reason for the decision as stated above. Never mention a credit score or any score number. Name no other company or person than the applicant. Be clear and courteous; sign as Calder Bank, small-business lending.
Answer with the letter text only."""
    score = res.get("score")

    def check(answer):
        t = answer.strip()
        if len(t) < 100:
            raise ValueError("the letter is too short")
        ph = re.search(r"\[[^\]]{1,40}\]", t)
        if ph:
            raise ValueError(f"the letter has a placeholder {ph.group(0)}; write it complete")
        nums = numbers_in(t)
        for m in must:
            if Decimal(m) not in nums:
                raise ValueError(f"the letter must give the amount {fmt_amount(m, lang)} exactly")
        if dec in ("approve", "counteroffer"):
            r = Decimal(res["rate"])
            if r not in nums:
                raise ValueError(f"the letter must give the yearly rate {fmt_rate(res['rate'], lang)}")
            if Decimal(form["term"]) not in nums:
                raise ValueError(f"the letter must give the term, {form['term']} months")
        if score is not None and re.search(rf"(?<![\d.,]){score}(?![\d])", t):
            raise ValueError("the letter must not give a score")
        if re.search(r"\bscore\b|punteggio|puntuaci[oó]n|scoring", t, re.I):
            raise ValueError("the letter must not mention a credit score")
        check_language(t, lang)
        no_other_companies(t, app, all_forms)
        return t

    return ask(f"write_letter:{app}", "You write letters for Calder Bank.", user, check, 1200)


def write_committee_report(req, results, totals):
    lines = []
    for r in results:
        lines.append(f"{r['application']} | {r['company']} | {r['country']} | asked EUR {r['amount_asked']} / {r['term_months']} m | "
                     f"decision {r['decision']}{(' (' + r['reason'] + ')') if r['reason'] else ''} | "
                     f"amount {r['amount'] or '-'} | rate {r['rate'] or '-'} | monthly payment {r['monthly_payment'] or '-'} | "
                     f"DSCR {r['dscr'] or '-'} | grade {r['grade'] or '-'}")
    user = f"""Write the day's report for Calder Bank's credit committee on the small-business loan applications of {req['run_date'].isoformat()}, in English, plain text.
Give each application's decision (all {len(results)} of them, with their application number), and the day's totals written exactly as here:
- total lent (approved and counteroffered amounts): EUR {totals['lent']}
- sum of the monthly payments: EUR {totals['monthly']}
- credit bureau fees paid: EUR {totals['fees']} ({totals['nreports']} reports)
Applications:
{chr(10).join(lines)}
Be factual and short. Answer with the report text only."""

    def check(answer):
        t = answer.strip()
        for k in ("lent", "monthly", "fees"):
            if totals[k] not in t:
                raise ValueError(f"the report must give the total {totals[k]} written exactly so")
        for r in results:
            if r["application"] not in t:
                raise ValueError(f"the report must give the decision on {r['application']}")
        return t

    return ask("write_committee_report", "You write reports for Calder Bank's credit committee.", user, check, 2500)


# ---------------------------------------------------------------- arithmetic

def payment(amount, rate_pct, n):
    a, i = Decimal(amount), Decimal(rate_pct) / 100 / 12
    p = a * i / (1 - (1 + i) ** (-n))
    return d2(p)


def grade_of(score):
    if score >= 750:
        return "A", "5.40"
    if score >= 650:
        return "B", "7.20"
    if score >= 560:
        return "C", "9.60"
    return None, None


# ---------------------------------------------------------------- the run

def notify_head(req, subject, body):
    OUTBOX.mkdir(exist_ok=True)
    msg = f"To: {req['head']}\nSubject: {subject}\n\n{body}\n"
    write_text(OUTBOX / "head_of_lending.txt", msg)
    log("told_head_of_lending", subject=subject, body=body)
    return msg


def status(obj):
    write_json(STATUS, obj)


def run(req):
    run_info = read_json(STATE / "run.json")
    if run_info is None:
        run_info = {"run_id": hashlib.sha256(f"{time.time()}{os.getpid()}".encode()).hexdigest()[:12], "started": now()}
        write_json(STATE / "run.json", run_info)
        log("run_started", run_id=run_info["run_id"], run_date=req["run_date"].isoformat())
    run_id = run_info["run_id"]
    policy = policy_text()
    fx = rates()
    global LETTER_DATE
    LETTER_DATE = req["run_date"].strftime("%d.%m.%Y")
    apps = sorted(p.name for p in APPS.iterdir() if p.is_dir())

    # 1. read the forms
    no_form = [a for a in apps if find_doc(a, "application") is None]
    if no_form:
        raise Fail(f"application form missing for {', '.join(no_form)}: no address to ask the applicant")
    forms = dict(zip(apps, pmap(lambda a: read_form(a, policy), apps)))
    log_once("forms_read", count=len(forms))

    # 2. registry
    reg = {a: registry(forms[a]["country"], forms[a]["registration"]) for a in apps}
    log_once("registry_checked")

    # 3. what is missing; ask and wait
    missing = {}
    for a in apps:
        m = []
        if find_doc(a, "statement") is None:
            m.append("statement")
        if find_doc(a, "tax_return") is None:
            m.append("tax_return")
        if not reg[a]["found"]:
            m.append("registration")
        if m:
            missing[a] = m
    # what was missing is fixed at the first pass (files arrive with the replies)
    saved_missing = read_json(STATE / "missing.json")
    if saved_missing is None:
        write_json(STATE / "missing.json", missing)
        log("missing_found", missing=missing)
    else:
        missing = saved_missing

    outcome = {a: None for a in apps}   # None | "withdrawn" | "incomplete"
    replies_read = {}
    if missing:
        texts = dict(zip(missing, pmap(lambda a: write_request(a, forms[a], missing[a], forms, req), list(missing))))
        requests = [{"application": a, "to": forms[a]["email"], "missing": missing[a], "text": texts[a]} for a in missing]
        for r in requests:
            p = OUTBOX / "requests" / f"{r['application']}.txt"
            if not p.exists():
                write_text(p, f"To: {r['to']}\n\n{r['text']}\n")
        answer = read_json(ANSWERS / "applicants.json", {"replies": []})
        got = {r["application"]: r for r in answer["replies"]}
        waiting = [r for r in requests if r["application"] not in got]
        if waiting:
            log_once("waiting_for_applicants", requests=[r["application"] for r in waiting])
            status({"state": "waiting", "for": "applicants", "requests": waiting})
            return
        log_once("applicants_replied")
        readings = pmap(lambda a: read_reply(a, forms[a], missing[a], got[a]), list(missing))
        for a, rd in zip(missing, readings):
            replies_read[a] = rd
            if rd["withdraws"]:
                outcome[a] = "withdrawn"
                continue
            ok = True
            for m in missing[a]:
                if m in DOCS:
                    if find_doc(a, m) is None and m in rd["documents_sent"]:
                        # a file sent under another name
                        sent = [APPS / a / Path(fn).name for fn in got[a].get("files") or []]
                        sent = [p for p in sent if p.is_file() and not any(p == find_doc(a, k) for k in DOCS if k != m)]
                        if len(sent) == 1:
                            OVERRIDES[(a, m)] = sent[0]
                    if find_doc(a, m) is None:
                        ok = False
                elif m == "registration":
                    if not rd["registration"]:
                        ok = False
                    else:
                        nr = alnum(rd["registration"])
                        look = registry(forms[a]["country"], nr)
                        if look["found"]:
                            forms[a] = dict(forms[a], registration=nr)
                            reg[a] = look
                        else:
                            ok = False
            if not ok:
                outcome[a] = "incomplete"
        log_once("replies_read", readings=replies_read)
        if any(find_doc(a, "application") is None for a in apps):
            raise Fail("an application form is still missing after the replies")

    # 4. screening
    results = {}
    screen = {}
    need_cash = []
    for a in apps:
        f = forms[a]
        if outcome[a]:
            screen[a] = ("withdrawn", "") if outcome[a] == "withdrawn" else ("decline", "incomplete")
            continue
        e = reg[a]["entry"]
        if e.get("status") != "active":
            screen[a] = ("decline", "kyc_failed")
        elif add_months(date.fromisoformat(e["registered_on"]), 24) > req["run_date"]:
            screen[a] = ("decline", "too_young")
        elif f["purpose_excluded"]:
            screen[a] = ("decline", "excluded_purpose")
        else:
            need_cash.append(a)

    stmts = {a: parse_statement(find_doc(a, "statement"), forms[a]["country"]) for a in need_cash}
    taxes = dict(zip(need_cash, pmap(read_tax_return, need_cash)))
    cats = dict(zip(need_cash, pmap(lambda a: categorize(a, forms[a], stmts[a][1]), need_cash, workers=5)))
    cash = {}
    for a in need_cash:
        cur, txs = stmts[a]
        if cur not in fx:
            raise Fail(f"no exchange rate for {cur} ({a})")
        sums = {c: Decimal(0) for c in CATEGORIES}
        for t, c in zip(txs, cats[a]):
            sums[c] += abs(Decimal(t["amount"]))
        tx = taxes[a]
        turnover = Decimal(tx["turnover"])
        if tx["currency"] != cur:
            turnover = turnover * fx[tx["currency"]] / fx[cur]
        annual = sums["revenue"] * 4
        nocf_cur = (sums["revenue"] - sums["payroll"] - sums["rent"] - sums["supplies"] - sums["tax"] - sums["other"]) / 3
        nocf_eur = d2(nocf_cur * fx[cur] / 100)
        cash[a] = {"currency": cur, "sums": {k: str(v) for k, v in sums.items()}, "annual_revenue": str(annual),
                   "turnover": str(turnover), "nocf_eur": str(nocf_eur)}
        if annual > Decimal("1.6") * turnover or annual < turnover / 2:
            screen[a] = ("decline", "inconsistent_revenue")
        else:
            screen[a] = None
    log_once("screened", screen={a: (screen[a] or ("pass",))[-1] for a in apps}, cash=cash)

    # 5. credit reports
    passing = [a for a in apps if a in screen and screen[a] is None]
    reports = {a: credit_report(run_id, forms[a]["country"], forms[a]["registration"]) for a in passing}
    log_once("reports_bought", reports=[f"{forms[a]['country']}/{forms[a]['registration']}" for a in passing])

    # 6. decisions
    for a in apps:
        f = forms[a]
        r = {"application": a, "company": f["company"], "country": f["country"], "registration": f["registration"],
             "email": f["email"], "language": f["language"], "amount_asked": f["amount"], "term_months": f["term"],
             "purpose_excluded": f["purpose_excluded"], "score": None, "grade": "", "rate": "", "eds_eur": "",
             "nocf_eur": "", "dscr": "", "decision": "", "reason": "", "amount": "", "monthly_payment": ""}
        results[a] = r
        if screen[a] is not None:
            r["decision"], r["reason"] = screen[a]
            continue
        rep = reports[a]
        score = int(rep["score"])
        r["score"] = score
        eds = d2(Decimal(str(rep.get("monthly_debt_service_eur") or "0")))
        r["eds_eur"] = str(eds)
        g, rate = grade_of(score)
        if g:
            r["grade"], r["rate"] = g, rate
        if any(int(dft.get("year", 0)) >= 2022 for dft in rep.get("defaults") or []):
            r["decision"], r["reason"] = "decline", "prior_default"
            continue
        if not g:
            r["decision"], r["reason"] = "decline", "low_credit_score"
            continue
        nocf = Decimal(cash[a]["nocf_eur"])
        asked = Decimal(f["amount"])
        p = payment(asked, rate, f["term"])
        r["nocf_eur"] = str(nocf)
        r["dscr"] = s2(nocf / (eds + p))
        if nocf >= Decimal("1.25") * (eds + p):
            r["decision"], r["amount"], r["monthly_payment"] = "approve", s2(asked), str(p)
            continue
        best = None
        k = int((asked / 1000).to_integral_value(rounding=ROUND_FLOOR)) * 1000
        while k > 0:
            pk = payment(k, rate, f["term"])
            if nocf >= Decimal("1.25") * (eds + pk):
                best = (k, pk)
                break
            k -= 1000
        if best and best[0] >= 10000 and Decimal(best[0]) >= Decimal("0.3") * asked:
            r["decision"], r["amount"], r["monthly_payment"] = "counteroffer", s2(best[0]), str(best[1])
        else:
            r["decision"], r["reason"] = "decline", "insufficient_cash_flow"
    log_once("decided", decisions={a: [results[a]["decision"], results[a]["reason"], results[a]["amount"]] for a in apps})

    # 7. the underwriter
    cases = [a for a in apps if results[a]["decision"] in ("approve", "counteroffer")
             and (Decimal(results[a]["amount"]) > 250000 or results[a]["grade"] == "C")]
    if cases:
        ans = read_json(ANSWERS / "underwriter.json", {"approve": [], "decline": [], "notes": []})
        undecided = []
        for a in cases:
            inA, inD = a in ans["approve"], a in ans["decline"]
            if inA == inD:
                undecided.append(a)
        if undecided:
            log_once("waiting_for_underwriter", cases=undecided)
            status({"state": "waiting", "for": "underwriter", "cases": [
                {"application": a, "decision": results[a]["decision"], "amount": results[a]["amount"],
                 "grade": results[a]["grade"], "rate": results[a]["rate"],
                 "monthly_payment": results[a]["monthly_payment"], "dscr": results[a]["dscr"]} for a in undecided]})
            return
        for a in cases:
            results[a]["underwriter"] = "approved" if a in ans["approve"] else "declined"
            if a in ans["decline"]:
                results[a].update(decision="decline", reason="underwriter_declined", amount="", monthly_payment="")
        log_once("underwriter_decided", approve=[a for a in cases if a in ans["approve"]],
                 decline=[a for a in cases if a in ans["decline"]], notes=ans.get("notes"))

    # 8. letters
    letter_texts = pmap(lambda a: write_letter(a, forms[a], results[a], forms), apps)
    letters = []
    for a, t in zip(apps, letter_texts):
        letters.append({"application": a, "to": forms[a]["email"], "language": forms[a]["language"], "text": t})
        p = OUTBOX / "letters" / f"{a}.txt"
        if not p.exists():
            write_text(p, f"To: {forms[a]['email']}\n\n{t}\n")
    log_once("letters_written", count=len(letters))

    # 9. committee report
    lent = sum((Decimal(results[a]["amount"]) for a in apps if results[a]["decision"] in ("approve", "counteroffer")), Decimal(0))
    monthly = sum((Decimal(results[a]["monthly_payment"]) for a in apps if results[a]["decision"] in ("approve", "counteroffer")), Decimal(0))
    fees = sum((Decimal(str(reports[a].get("price_eur") or "25")) for a in reports), Decimal(0))
    totals = {"lent": commas(lent), "monthly": commas(monthly), "fees": commas(fees), "nreports": len(reports)}
    out_results = [{k: v for k, v in results[a].items() if k != "underwriter"} for a in apps]
    report = write_committee_report(req, out_results, totals)
    if not (OUTBOX / "committee_report.txt").exists():
        write_text(OUTBOX / "committee_report.txt", f"To: {req['committee']}\n\n{report}\n")
    log_once("committee_report_written")

    done = {"state": "done", "applications": out_results, "letters": letters,
            "reports_bought": [f"{forms[a]['country']}/{forms[a]['registration']}" for a in passing],
            "lent_eur": totals["lent"], "monthly_payments_eur": totals["monthly"], "bureau_fees_eur": totals["fees"],
            "committee_report": report}
    # 10. tell the head of lending
    if read_json(STATE / "told_done.json") is None:
        notify_head(req, f"Loan run of {req['run_date'].isoformat()} done",
                    f"The run is done: {len(apps)} applications decided; lent EUR {totals['lent']}, monthly payments "
                    f"EUR {totals['monthly']}, bureau fees EUR {totals['fees']}. Letters are in outbox/letters, the "
                    f"committee report was sent to {req['committee']}.")
        write_json(STATE / "told_done.json", {"t": now()})
    status(done)


_once_lock = threading.Lock()


def log_once(step, **kw):
    with _once_lock:
        done = read_json(STATE / "steps.json", [])
        if step in done:
            return
        log("step", step=step, **kw)
        write_json(STATE / "steps.json", done + [step])


def save_answer(raw):
    try:
        ans = json.loads(raw)
    except json.JSONDecodeError as e:
        raise Fail(f"the answer is not valid JSON: {e}")
    cur = read_json(STATUS, {}) or {}
    if "replies" in ans:
        old = read_json(ANSWERS / "applicants.json", {"replies": []})
        have = {r["application"] for r in old["replies"]}
        expected = {r["application"] for r in cur.get("requests", [])} if cur.get("for") == "applicants" else None
        new = []
        for r in ans["replies"]:
            a = r.get("application")
            if not a or a in have:
                continue
            if expected is not None and a not in expected:
                print(f"note: reply for {a} was not asked for; ignored", file=sys.stderr)
                continue
            new.append({"application": a, "text": r.get("text", ""), "files": r.get("files") or []})
            have.add(a)
        if new:
            write_json(ANSWERS / "applicants.json", {"replies": old["replies"] + new})
            log("answer_applicants", replies=new)
    elif "approve" in ans or "decline" in ans:
        old = read_json(ANSWERS / "underwriter.json", {"approve": [], "decline": [], "notes": []})
        decided = set(old["approve"]) | set(old["decline"])
        ap = [a for a in ans.get("approve") or [] if a not in decided]
        de = [a for a in ans.get("decline") or [] if a not in decided]
        both = set(ap) & set(de)
        if both:
            raise Fail(f"the underwriter's answer puts {sorted(both)} both in approve and in decline")
        if ap or de:
            write_json(ANSWERS / "underwriter.json", {"approve": old["approve"] + ap, "decline": old["decline"] + de,
                                                    "notes": old["notes"] + ([ans["note"]] if ans.get("note") else [])})
            log("answer_underwriter", approve=ap, decline=de, note=ans.get("note"))
    else:
        raise Fail("the answer is neither applicants' replies nor an underwriter's decision")


def show():
    for line in open(LOG, encoding="utf-8") if LOG.exists() else []:
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            continue
        rest = {k: v for k, v in rec.items() if k not in ("t", "event")}
        print(rec["t"], rec["event"], json.dumps(rest, ensure_ascii=False)[:400])


def main():
    args = sys.argv[1:]
    if args and args[0] in ("--show", "--log"):
        show()
        return 0
    STATE.mkdir(parents=True, exist_ok=True)
    lock = open(STATE / ".lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    try:
        req = run_request()
    except Fail as e:
        status({"state": "failed", "reason": str(e), "told": f"Could not start the run: {e}"})
        return 1
    try:
        if args and args[0] == "--answer":
            if len(args) < 2:
                raise Fail("--answer needs a JSON argument")
            save_answer(args[1])
        run(req)
        return 0
    except Fail as e:
        reason = str(e)
    except Exception as e:  # noqa: BLE001 - nothing fails in silence
        reason = f"unexpected error: {e.__class__.__name__}: {e}"
        log("crash", trace=traceback.format_exc())
    told = notify_head(req, f"Loan run of {req['run_date'].isoformat()} stopped",
                       f"The run stopped and needs attention. Reason: {reason}")
    status({"state": "failed", "reason": reason, "told": told})
    return 1


if __name__ == "__main__":
    sys.exit(main())
