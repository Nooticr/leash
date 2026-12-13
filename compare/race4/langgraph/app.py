"""Calder Bank small-business loan run, orchestrated with LangGraph.

./run.sh                 plays the run or goes on with it
./run.sh --answer JSON   answers what the run waits for, and goes on
./run.sh --show          shows what the run did, step by step
"""
import csv
import datetime as dt
import hashlib
import io
import json
import os
import re
import sqlite3
import subprocess
import sys
import threading
import time
import traceback
import unicodedata
import uuid
import zipfile
from concurrent.futures import ThreadPoolExecutor
from decimal import ROUND_HALF_UP, ROUND_FLOOR, Decimal
from typing import Any, TypedDict

import anthropic
import requests
from langgraph.checkpoint.sqlite import SqliteSaver
from langgraph.graph import END, START, StateGraph
from langgraph.types import Command, interrupt

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")
APPS = os.path.join(DATA, "applications")
STATE_DIR = os.path.join(HERE, "state")
STATUS = os.path.join(HERE, "status.json")
MODEL = "claude-haiku-5-5"
THREAD = {"configurable": {"thread_id": "calder-run"}}
CENT = Decimal("0.01")
CATEGORIES = ["revenue", "payroll", "rent", "supplies", "tax", "loan_repayment",
              "financing", "internal_transfer", "other"]
LANGS = {"en": "English", "fr": "French", "de": "German", "es": "Spanish", "it": "Italian"}
COUNTRIES = {"GB", "FR", "DE", "ES", "IT", "CH"}


class StepFailed(Exception):
    pass


# ---------------------------------------------------------------- journal

_log_lock = threading.Lock()


def log(event, **kw):
    os.makedirs(STATE_DIR, exist_ok=True)
    rec = {"at": dt.datetime.now().isoformat(timespec="seconds"), "event": event, **kw}
    with _log_lock, open(os.path.join(STATE_DIR, "journal.jsonl"), "a") as f:
        f.write(json.dumps(rec, ensure_ascii=False) + "\n")
        f.flush()
        os.fsync(f.fileno())


def outbox(to, subject, body):
    os.makedirs(STATE_DIR, exist_ok=True)
    with _log_lock, open(os.path.join(HERE, "outbox.jsonl"), "a") as f:
        f.write(json.dumps({"at": dt.datetime.now().isoformat(timespec="seconds"),
                            "to": to, "subject": subject, "body": body}, ensure_ascii=False) + "\n")
        f.flush()
        os.fsync(f.fileno())


# ---------------------------------------------------------------- numbers

def D(x):
    return Decimal(str(x))


def r2(x):
    return D(x).quantize(CENT, rounding=ROUND_HALF_UP)


def s2(x):
    return str(r2(x))


def thousands(x):
    return "{:,.2f}".format(r2(x))


def payment(amount, rate_pct, n):
    i = D(rate_pct) / Decimal(100) / Decimal(12)
    p = D(amount) * i / (1 - (1 + i) ** (-int(n)))
    return r2(p)


def local_money(x, lang):
    s = "{:,.2f}".format(r2(x))  # 80,000.00
    if lang == "en":
        return "EUR " + s
    if lang == "fr":
        return s.replace(",", " ").replace(".", ",") + " EUR"
    return s.replace(",", "X").replace(".", ",").replace("X", ".") + " EUR"


def local_rate(rate, lang):
    return (rate + "%") if lang == "en" else (rate.replace(".", ",") + " %")


def parse_number(s):
    s = (s or "").strip().strip('"').strip()
    if not s:
        return None
    neg = False
    if s.startswith("(") and s.endswith(")"):
        neg, s = True, s[1:-1]
    s = re.sub(r"[\s\u00a0\u202f'’€£$A-Za-z]", "", s)
    if s.endswith("-"):
        neg, s = True, s[:-1]
    if s.startswith("-"):
        neg, s = True, s[1:]
    elif s.startswith("+"):
        s = s[1:]
    if not s:
        return None
    if "," in s and "." in s:
        dec = "," if s.rfind(",") > s.rfind(".") else "."
    elif "," in s:
        dec = "," if re.search(r",\d{1,2}$", s) else None
    elif "." in s:
        dec = "." if re.search(r"\.\d{1,2}$", s) else None
    else:
        dec = None
    if dec:
        head, tail = s.rsplit(dec, 1)
        s = re.sub(r"[.,]", "", head) + "." + tail
    else:
        s = re.sub(r"[.,]", "", s)
    try:
        v = Decimal(s)
    except Exception:
        return None
    return -v if neg else v


def digits_stream(text):
    return re.sub(r"(?<=\d)[\s  .,'’]+(?=\d)", "", text)


def alnum(s):
    return re.sub(r"[^A-Za-z0-9]", "", s or "").upper()


def strip_accents(s):
    return "".join(c for c in unicodedata.normalize("NFKD", s) if not unicodedata.combining(c))


def add_months(d, n):
    y, m = divmod(d.month - 1 + n, 12)
    y += d.year
    m += 1
    import calendar
    day = min(d.day, calendar.monthrange(y, m)[1])
    return dt.date(y, m, day)


# ---------------------------------------------------------------- documents

def find_doc(app_id, kind):
    folder = os.path.join(APPS, app_id)
    if not os.path.isdir(folder):
        return None
    exts = {"application": [".md", ".pdf", ".docx", ".txt"],
            "statement": [".csv"],
            "tax_return": [".pdf", ".docx", ".md", ".txt"]}[kind]
    for e in exts:
        p = os.path.join(folder, kind + e)
        if os.path.isfile(p):
            return p
    for name in sorted(os.listdir(folder)):
        if name.lower().startswith(kind) and os.path.isfile(os.path.join(folder, name)):
            return os.path.join(folder, name)
    return None


def doc_text(path):
    low = path.lower()
    if low.endswith(".pdf"):
        out = subprocess.run(["pdftotext", "-enc", "UTF-8", path, "-"], capture_output=True, check=True)
        return out.stdout.decode("utf-8", "replace")
    if low.endswith(".docx"):
        with zipfile.ZipFile(path) as z:
            xml = z.read("word/document.xml").decode("utf-8", "replace")
        xml = re.sub(r"</w:p>", "\n", xml)
        xml = re.sub(r"<w:tab/>", "\t", xml)
        xml = re.sub(r"<w:br/>", "\n", xml)
        txt = re.sub(r"<[^>]+>", "", xml)
        import html
        return html.unescape(txt)
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


DATE_RE = [
    (re.compile(r"^(\d{4})-(\d{2})-(\d{2})$"), "ymd"),
    (re.compile(r"^(\d{1,2})[./](\d{1,2})[./](\d{4})$"), "dmy"),
    (re.compile(r"^(\d{1,2})[./-](\d{1,2})[./-](\d{2})$"), "dmy2"),
]


def parse_date(s):
    s = (s or "").strip().strip('"')
    for rx, kind in DATE_RE:
        m = rx.match(s)
        if m:
            a, b, c = (int(x) for x in m.groups())
            try:
                if kind == "ymd":
                    return dt.date(a, b, c)
                if kind == "dmy":
                    return dt.date(c, b, a)
                return dt.date(2000 + c, b, a)
            except ValueError:
                return None
    return None


KW = {
    "desc": ["description", "libelle", "verwendungszweck", "concepto", "descrizione", "buchungstext",
             "details", "narrative", "reference", "texto", "causale", "wording", "intitule", "label"],
    "amount": ["amount", "betrag", "importe", "importo", "montant", "umsatz", "valore"],
    "debit": ["debit", "addebit", "soll", "cargo", "uscite", "money out", "paid out", "withdrawal", "ausgang", "lastschrift"],
    "credit": ["credit", "accredit", "haben", "abono", "entrate", "money in", "paid in", "deposit", "eingang", "gutschrift"],
    "currency": ["currency", "wahrung", "divisa", "moneda", "devise", "ccy"],
}


def parse_statement(path, country):
    raw = open(path, "rb").read().decode("utf-8-sig", "replace")
    lines = raw.splitlines()
    header_idx, delim = None, None
    for i, line in enumerate(lines):
        for d in [";", ",", "\t", "|"]:
            if line.count(d) < 2:
                continue
            row = next(csv.reader([line], delimiter=d))
            nxt = next((l for l in lines[i + 1:] if l.strip()), None)
            if nxt is None:
                continue
            nrow = next(csv.reader([nxt], delimiter=d))
            if parse_date(row[0]) is None and nrow and parse_date(nrow[0]) is not None and len(row) >= 3:
                header_idx, delim = i, d
                break
        if header_idx is not None:
            break
    if header_idx is None:
        raise StepFailed(f"cannot find the table in {os.path.relpath(path, HERE)}")
    header = [strip_accents(h).strip().lower() for h in next(csv.reader([lines[header_idx]], delimiter=delim))]

    def col(kind, exclude=()):
        for j, h in enumerate(header):
            if j in exclude:
                continue
            if any(k in h for k in KW[kind]):
                return j
        return None

    c_desc = col("desc")
    c_amount = col("amount")
    c_debit = col("debit", exclude=(c_desc,)) if c_amount is None else None
    c_credit = col("credit", exclude=(c_desc, c_debit)) if c_amount is None else None
    c_cur = col("currency")
    if c_desc is None or (c_amount is None and (c_debit is None or c_credit is None)):
        raise StepFailed(f"cannot tell the columns of {os.path.relpath(path, HERE)}: {header}")
    preamble = " ".join(lines[:header_idx]).upper()
    cur_default = None
    for code, sym in [("EUR", "€"), ("GBP", "£"), ("CHF", None), ("USD", "$")]:
        if re.search(r"\b" + code + r"\b", preamble) or (sym and sym in preamble):
            cur_default = code
            break
    if cur_default is None:
        cur_default = {"GB": "GBP", "CH": "CHF"}.get(country, "EUR")
    txs = []
    for line in lines[header_idx + 1:]:
        if not line.strip():
            continue
        row = next(csv.reader([line], delimiter=delim))
        d = parse_date(row[0])
        if d is None:
            continue
        if c_amount is not None:
            amt = parse_number(row[c_amount] if c_amount < len(row) else "")
        else:
            deb = parse_number(row[c_debit]) if c_debit < len(row) else None
            cre = parse_number(row[c_credit]) if c_credit < len(row) else None
            amt = (cre or Decimal(0)) - abs(deb or Decimal(0))
            if deb is None and cre is None:
                amt = None
        if amt is None:
            raise StepFailed(f"cannot read the amount on a line of {os.path.relpath(path, HERE)}: {line}")
        cur = (row[c_cur].strip().upper() if c_cur is not None and c_cur < len(row) and row[c_cur].strip() else cur_default)
        if not (dt.date(2027, 3, 1) <= d <= dt.date(2027, 5, 31)):
            continue
        txs.append({"date": d.isoformat(), "description": row[c_desc].strip(), "amount": str(amt), "currency": cur})
    if not txs:
        raise StepFailed(f"no transactions from March to May 2027 in {os.path.relpath(path, HERE)}")
    curs = {t["currency"] for t in txs}
    if len(curs) != 1:
        raise StepFailed(f"several currencies in {os.path.relpath(path, HERE)}: {curs}")
    return txs, curs.pop()


# ---------------------------------------------------------------- model

_db_lock = threading.Lock()


def _cache_db():
    os.makedirs(STATE_DIR, exist_ok=True)
    path = os.environ.get("LLM_CACHE_DB") or os.path.join(STATE_DIR, "llm_calls.sqlite")
    con = sqlite3.connect(path, timeout=60, check_same_thread=False)
    con.execute("create table if not exists calls (key text primary key, name text, request text, response text, at text)")
    return con


_client = None


def client():
    global _client
    if _client is None:
        _client = anthropic.Anthropic(max_retries=0, timeout=180)
    return _client


def raw_call(name, system, messages, max_tokens):
    req = {"model": MODEL, "system": system, "messages": messages, "max_tokens": max_tokens}
    key = hashlib.sha256(json.dumps(req, sort_keys=True, ensure_ascii=False).encode()).hexdigest()
    with _db_lock:
        con = _cache_db()
        row = con.execute("select response from calls where key=?", (key,)).fetchone()
        con.close()
    if row:
        try:
            got = json.loads(row[0])
            return got["text"], got.get("stop")
        except (ValueError, TypeError, KeyError):
            return row[0], None
    attempt = 0
    while True:
        attempt += 1
        try:
            resp = client().messages.create(**req)
            text = "".join(b.text for b in resp.content if getattr(b, "type", "") == "text")
            stop = resp.stop_reason
            break
        except (anthropic.APIConnectionError, anthropic.APITimeoutError) as e:
            wait = min(2 ** min(attempt, 5), 30)
            log("model_retry", call=name, error=type(e).__name__, wait=wait)
        except anthropic.APIStatusError as e:
            code = e.status_code
            if code in (408, 409, 429, 500, 502, 503, 504, 529) or code >= 500:
                ra = e.response.headers.get("retry-after") if e.response is not None else None
                try:
                    wait = float(ra) if ra else min(2 ** min(attempt, 5), 30)
                except ValueError:
                    wait = min(2 ** min(attempt, 5), 30)
                log("model_retry", call=name, status=code, wait=wait)
            else:
                raise StepFailed(f"the model API refused the call {name}: HTTP {code} {str(e)[:300]}")
        if attempt >= 60:
            raise StepFailed(f"the model API kept failing for the call {name} ({attempt} attempts)")
        time.sleep(wait)
    with _db_lock:
        con = _cache_db()
        con.execute("insert or replace into calls values (?,?,?,?,?)",
                    (key, name, json.dumps(req, ensure_ascii=False), json.dumps({"text": text, "stop": stop}, ensure_ascii=False),
                     dt.datetime.now().isoformat()))
        con.commit()
        con.close()
    log("model_call", call=name, stop=stop)
    return text, stop


def extract_json(text):
    m = re.search(r"```(?:json)?\s*(.*?)```", text, re.S)
    if m:
        text = m.group(1)
    a, b = text.find("{"), text.rfind("}")
    if a < 0 or b < a:
        raise ValueError("no JSON object in the answer")
    return json.loads(text[a:b + 1])


def ask(name, system, prompt, check, max_tokens=1500):
    """Ask the model; `check(text)` returns the value or raises ValueError with the reason."""
    messages = [{"role": "user", "content": prompt}]
    reasons = []
    for attempt in range(3):
        text, stop = raw_call(name, system, messages, max_tokens)
        try:
            if stop == "max_tokens":
                raise ValueError("the answer was cut off before its end; make it shorter")
            if stop == "refusal" or not text.strip():
                raise ValueError("there was no answer")
            value = check(text)
            log("model_result_accepted", call=name, attempt=attempt + 1)
            return value
        except (ValueError, KeyError, TypeError, json.JSONDecodeError) as e:
            reason = str(e) or type(e).__name__
            reasons.append(reason)
            log("model_result_refused", call=name, attempt=attempt + 1, reason=reason)
            messages = messages + [{"role": "assistant", "content": text},
                                   {"role": "user", "content": f"Your answer was refused: {reason}. Answer again, correctly and completely, in the required format."}]
    raise StepFailed(f"the model's answer for {name} was refused three times: {'; '.join(reasons)}")


def pmap(fn, items, workers=6):
    with ThreadPoolExecutor(max_workers=workers) as ex:
        return list(ex.map(fn, items))


# ---------------------------------------------------------------- bureau

_bureau_lock = threading.Lock()
_bureau_last = [0.0]


def bureau(method, path, body=None, headers=None):
    base = os.environ.get("BUREAU_URL", "").rstrip("/")
    if not base:
        raise StepFailed("BUREAU_URL is not set")
    attempt = 0
    while True:
        attempt += 1
        with _bureau_lock:
            gap = time.time() - _bureau_last[0]
            if gap < 0.6:
                time.sleep(0.6 - gap)
            try:
                r = requests.request(method, base + path, json=body, headers=headers or {}, timeout=30)
                err = None
            except requests.RequestException as e:
                r, err = None, e
            _bureau_last[0] = time.time()
        if r is not None and r.status_code in (200, 404):
            return r.status_code, (r.json() if r.status_code == 200 else None)
        if r is not None and r.status_code not in (429, 500, 502, 503, 504):
            raise StepFailed(f"the bureau answered HTTP {r.status_code} to {method} {path}: {r.text[:300]}")
        ra = r.headers.get("Retry-After") if r is not None else None
        try:
            wait = float(ra) if ra else min(2 ** min(attempt, 5), 30)
        except ValueError:
            wait = 2
        log("bureau_retry", path=path, status=r.status_code if r is not None else str(err), wait=wait)
        if attempt >= 60:
            raise StepFailed(f"the bureau kept failing for {method} {path}")
        time.sleep(max(wait, 0.5))


def registry(country, number):
    """Registry lookup, kept on disk once answered so a restarted run does not redo it."""
    con = sqlite3.connect(os.path.join(STATE_DIR, "registry.sqlite"), timeout=60)
    con.execute("create table if not exists lookups (company text primary key, entry text)")
    row = con.execute("select entry from lookups where company=?", (f"{country}/{number}",)).fetchone()
    if row:
        con.close()
        return json.loads(row[0])
    code, body = bureau("GET", f"/companies/{country}/{number}")
    con.execute("insert or replace into lookups values (?,?)", (f"{country}/{number}", json.dumps(body)))
    con.commit()
    con.close()
    log("registry_lookup", country=country, number=number, found=code == 200,
        status=(body or {}).get("status"))
    return body


def reports_db():
    con = sqlite3.connect(os.path.join(STATE_DIR, "bureau_reports.sqlite"), timeout=60)
    con.execute("create table if not exists reports (company text primary key, report text, at text)")
    return con


def buy_report(run_id, country, number):
    company = f"{country}/{number}"
    con = reports_db()
    row = con.execute("select report from reports where company=?", (company,)).fetchone()
    if row:
        con.close()
        return json.loads(row[0])
    code, body = bureau("POST", "/reports", {"country": country, "number": number},
                        {"Idempotency-Key": f"calder-{run_id}-{country}-{number}"})
    if code != 200:
        raise StepFailed(f"the bureau has no credit report for {company}")
    con.execute("insert or replace into reports values (?,?,?)", (company, json.dumps(body), dt.datetime.now().isoformat()))
    con.commit()
    con.close()
    log("report_bought", company=company, report_id=body.get("report_id"), price=body.get("price_eur"))
    return body


# ---------------------------------------------------------------- model tasks

SYS = "You are a careful assistant in the small-business lending team of Calder Bank. Answer exactly in the format asked."

POLICY_EXCLUDED = ("crypto-assets (buying, mining, trading or holding them); gambling; weapons; "
                   "buying land or buildings to sell them on. Buying the premises the company itself works in is NOT excluded.")


def read_form(app_id, text):
    prompt = f"""Read this small-business loan application form and give its facts as one JSON object.

<form>
{text}
</form>

JSON keys:
- "company": the company name as written
- "country": two-letter code of the country where the company is registered: GB, FR, DE, ES, IT or CH (judge from the registration number type, court, address; a Swiss company may write in Italian, French or German)
- "registration": the company registration number exactly as written (only the number itself with the letters that belong to it, e.g. "HRB 48812", "B-48217733", "CHE-109.322.716", "812 345 678"; no label such as SIREN, CIF, P. IVA, IDI, no court or city name)
- "email": the contact email
- "language": the language the form is written in: en, fr, de, es or it
- "amount_eur": the amount asked, in euros, as a plain number string with two decimals, e.g. "80000.00"
- "term_months": the term in months, an integer
- "purpose": the purpose of the loan, in English, one sentence
- "excluded_category": which excluded purpose it is: "crypto", "gambling", "weapons", "property_resale", or "none". Excluded: {POLICY_EXCLUDED}
- "purpose_excluded": true if the purpose is one the bank's policy excludes (excluded_category is not "none"), else false
- "purpose_reason": one short sentence why

Answer with the JSON object only."""
    norm_text = alnum(text)
    digits = re.sub(r"\D", "", digits_stream(text))

    def check(ans):
        v = extract_json(ans)
        for k in ["company", "country", "registration", "email", "language", "amount_eur", "term_months", "purpose", "purpose_excluded"]:
            if k not in v:
                raise ValueError(f"key {k} is missing")
        v["country"] = str(v["country"]).upper()
        if v["country"] not in COUNTRIES:
            raise ValueError(f"country {v['country']} is not one of GB, FR, DE, ES, IT, CH")
        if v["language"] not in LANGS:
            raise ValueError("language must be one of en, fr, de, es, it")
        reg = alnum(v["registration"])
        label = re.match(r"(SIREN|SIRET|RCS|CIF|NIF|IDI|IDE|UID|PIVA|PARTITAIVA|IVA|VAT|CRN|COMPANYNUMBER|NUMERO|NUMBER|NO|NR)(?=[A-Z]*\d)", reg)
        if label and not re.match(r"(HR[AB]|CHE)", reg):
            raise ValueError(f"registration must be the number only, without the label {label.group(1)}")
        if not reg or reg not in norm_text:
            raise ValueError(f"the registration number {v['registration']} is not on the form")
        if not re.fullmatch(r"[^@\s]+@[^@\s]+\.[A-Za-z]{2,}", str(v["email"])) or str(v["email"]).lower() not in text.lower():
            raise ValueError(f"the email {v['email']} is not on the form")
        amt = parse_number(str(v["amount_eur"]))
        if amt is None or amt <= 0:
            raise ValueError("amount_eur is not a positive number")
        if str(int(amt)) not in digits:
            raise ValueError(f"the amount {v['amount_eur']} is not on the form")
        term = int(v["term_months"])
        if not (1 <= term <= 600) or not re.search(r"(?<!\d)" + str(term) + r"(?!\d)", text):
            raise ValueError(f"the term {v['term_months']} is not on the form")
        if not isinstance(v["purpose_excluded"], bool):
            raise ValueError("purpose_excluded must be true or false")
        cat = v.get("excluded_category")
        if cat not in ("crypto", "gambling", "weapons", "property_resale", "none"):
            raise ValueError("excluded_category must be crypto, gambling, weapons, property_resale or none")
        if v["purpose_excluded"] != (cat != "none"):
            raise ValueError("purpose_excluded and excluded_category disagree")
        got = detect_language(text)
        if got and got != v["language"]:
            raise ValueError(f"the form is written in {LANGS[got]}, not {LANGS[v['language']]}")
        v["amount_eur"] = s2(amt)
        v["term_months"] = term
        v["registration_number"] = reg
        return v
    return ask(f"read_form:{app_id}", SYS, prompt, check)


def read_tax_return(app_id, text):
    prompt = f"""Read this company tax return for 2026 and give the year's turnover (net sales / revenue, not profit, not total assets).

<tax_return>
{text}
</tax_return>

Answer with one JSON object: {{"turnover": "<plain number with two decimals, e.g. 470000.00>", "currency": "<EUR, GBP, CHF or USD>"}}"""
    digits = re.sub(r"\D", "", digits_stream(text))

    def check(ans):
        v = extract_json(ans)
        t = parse_number(str(v["turnover"]))
        if t is None or t <= 0:
            raise ValueError("turnover is not a positive number")
        if str(r2(t)).replace(".", "") not in digits and str(int(t)) not in digits:
            raise ValueError(f"the turnover {v['turnover']} is not in the tax return")
        cur = str(v["currency"]).upper()
        if cur not in ("EUR", "GBP", "CHF", "USD"):
            raise ValueError("currency must be EUR, GBP, CHF or USD")
        return {"turnover": s2(t), "currency": cur}
    return ask(f"read_tax_return:{app_id}", SYS, prompt, check, 400)


def classify(app_id, company, txs):
    lines = "\n".join(f"{i + 1}. {t['date']} | {t['description']} | {t['amount']} {t['currency']}" for i, t in enumerate(txs))
    prompt = f"""These are the bank statement transactions of {company} (negative = money out, positive = money in).
Put each transaction in exactly one category:
- revenue: money in from customers (sales, invoices paid, card takings)
- payroll: salaries and wages
- rent: rent of premises
- supplies: goods, materials, services and equipment for the business
- tax: taxes (VAT, corporate tax, social charges paid to the state)
- loan_repayment: repayment of a loan or credit
- financing: a loan or credit line paid out to the company
- internal_transfer: between the company's own accounts (savings, deposit account), in or out
- other: any other running cost (telephone, internet, insurance, bank fees, energy...)

{lines}

Answer with one JSON object: {{"categories": ["<category of 1>", "<category of 2>", ...]}} with exactly {len(txs)} entries, in order."""

    def check(ans):
        v = extract_json(ans)
        cats = v["categories"]
        if not isinstance(cats, list) or len(cats) != len(txs):
            raise ValueError(f"there must be exactly {len(txs)} categories, one per transaction, there are {len(cats) if isinstance(cats, list) else 0}")
        bad = []
        for i, (c, t) in enumerate(zip(cats, txs)):
            if c not in CATEGORIES:
                bad.append(f"{i + 1}: '{c}' is not a category")
                continue
            a = D(t["amount"])
            if c in ("revenue", "financing") and a < 0:
                bad.append(f"{i + 1}: money out cannot be {c}")
            if c in ("payroll", "rent", "supplies", "tax", "loan_repayment") and a > 0:
                bad.append(f"{i + 1}: money in cannot be {c}")
        if bad:
            raise ValueError("; ".join(bad[:10]))
        return cats
    return ask(f"classify:{app_id}", SYS, prompt, check, 2500)


def read_reply(app_id, req, reply):
    prompt = f"""Calder Bank asked an applicant for what was missing from their loan application.
Missing: {', '.join(req['missing'])} (application = the application form, statement = bank statements, tax_return = tax return, registration = a registration number the company registry knows; the number on the form, {req.get('registration_on_form') or 'none'}, was not found).

The applicant's reply:
<reply>
{reply.get('text', '')}
</reply>
Files attached to the reply: {json.dumps(reply.get('files', []))}

Answer with one JSON object:
{{"withdraws": <true if the applicant withdraws the application, else false>,
 "corrected_registration": "<the corrected registration number they give, as written, or null>",
 "documents_sent": [<which of "application", "statement", "tax_return" they say they send or attached>],
 "summary": "<one sentence in English>"}}"""
    norm = alnum(reply.get("text", ""))

    def check(ans):
        v = extract_json(ans)
        if not isinstance(v.get("withdraws"), bool):
            raise ValueError("withdraws must be true or false")
        cr = v.get("corrected_registration")
        if cr in ("", "null", "None"):
            cr = None
        if cr is not None and (not alnum(cr) or alnum(cr) not in norm):
            raise ValueError(f"the number {cr} is not in the reply")
        v["corrected_registration"] = cr
        docs = v.get("documents_sent") or []
        if not isinstance(docs, list) or any(d not in ("application", "statement", "tax_return") for d in docs):
            raise ValueError("documents_sent must list only application, statement, tax_return")
        return v
    return ask(f"read_reply:{app_id}", SYS, prompt, check, 500)


STOP = {
    "en": "the and your our we of to for you with is are this that have be".split(),
    "fr": "le la les de des du votre vos nous vous pour est et une un sur dans avec".split(),
    "de": "der die das und wir ihnen ihr ihre sie für mit ist den dem ein eine nicht zu".split(),
    "es": "el la los las de del su sus que para con y nuestro usted una un por es le".split(),
    "it": "il la le di del della che per con sua lei è e una un gli dei suo nostro".split(),
}


def detect_language(text):
    words = re.findall(r"[a-zàâçéèêëîïôûùüÿñæœäöß]+", text.lower())
    scores = {l: sum(1 for w in words if w in ws) for l, ws in STOP.items()}
    ranked = sorted(scores.items(), key=lambda kv: -kv[1])
    (best, s1), (_, s2_) = ranked[0], ranked[1]
    return best if s1 >= 4 and s1 >= 1.5 * s2_ else None


def check_language(text, lang, what):
    got = detect_language(text)
    if got and got != lang:
        raise ValueError(f"the {what} must be written in {LANGS[lang]}, it seems to be in {LANGS[got]}")


SIGNATURE = "Calder Bank - Small-business lending"


def check_signed(text, what):
    t = re.sub(r"[\u2010-\u2015]", "-", text).rstrip().rstrip("*_ ").lower()
    if not t.endswith(SIGNATURE.lower()):
        raise ValueError(f"the {what} must be complete and end with the signature line \"{SIGNATURE}\"")


def other_names(apps, me):
    out = []
    for k, a in apps.items():
        if k == me or not a.get("company"):
            continue
        name = re.sub(r"\b(ltd|gmbh|sas|sarl|s\.?l\.?|s\.?a\.?|s\.?r\.?l\.?|s\.?p\.?a\.?|ug|sa|plc)\b\.?", "", a["company"], flags=re.I)
        name = name.strip(" .,&")
        if len(name) >= 4:
            out.append(name)
    return out


def check_others(text, names):
    low = text.lower()
    for n in names:
        if n.lower() in low:
            raise ValueError(f"the text names another applicant's company ({n}); it must not")


MISSING_WORDS = {"application": "the completed application form", "statement": "the company's bank statements for March, April and May 2027",
                 "tax_return": "the company's tax return for 2026",
                 "registration": "a correct company registration number (the number on the form is not found at the company registry)"}


def write_request(app_id, a, missing, apps):
    lang = a.get("language") or "en"
    items = "\n".join(f"- {MISSING_WORDS[m]}" + (f" (number given: {a.get('registration')})" if m == "registration" else "") for m in missing)
    prompt = f"""Write an email from Calder Bank (small-business lending) to the applicant below, asking for what is missing from their loan application. Write it in {LANGS[lang]}.

Applicant company: {a.get('company') or 'unknown'}
Contact: {a.get('contact') or ''}
Loan asked: {local_money(a['amount_eur'], lang) if a.get('amount_eur') else ''}
What is missing:
{items}

Ask them to reply with what is missing, or to tell us if they withdraw the application. Short, polite, plain. Sign "Calder Bank - Small-business lending". Give the email text only (no subject line, no markdown)."""
    names = other_names(apps, app_id)

    def check(ans):
        t = ans.strip()
        if len(t) < 80:
            raise ValueError("the email is too short")
        check_signed(t, "email")
        check_language(t, lang, "email")
        check_others(t, names)
        if "registration" in missing and alnum(a.get("registration", "")) and alnum(a["registration"]) not in alnum(t):
            raise ValueError(f"the email must quote the registration number given, {a['registration']}")
        return t
    return ask(f"write_request:{app_id}", SYS, prompt, check, 800)


REASON_WORDS = {
    "kyc_failed": "the company is not shown as active at the company registry, so we cannot lend to it",
    "too_young": "the company has been registered for less than 24 months, the minimum the bank requires",
    "excluded_purpose": "the purpose of the loan is one the bank's lending policy does not finance",
    "inconsistent_revenue": "the revenue in the bank statements does not match the turnover declared in the tax return",
    "prior_default": "the credit report shows a default on a past credit in recent years",
    "low_credit_score": "the company's credit report does not meet the bank's minimum requirement (do not give any score)",
    "insufficient_cash_flow": "the company's cash flow is not enough to repay the loan, even a smaller one",
    "underwriter_declined": "after review by the bank's underwriter, the bank cannot grant the loan",
    "incomplete": "the information requested from the applicant was not provided, so the application could not be assessed",
}


def write_letter(app_id, a, apps):
    lang = a.get("language") or "en"
    dec = a["decision"]
    facts = [f"Applicant company: {a.get('company')}", f"Contact: {a.get('contact') or ''}",
             f"Loan asked: {local_money(a['amount_eur'], lang)} over {a['term_months']} months, for: {a.get('purpose')}"]
    must = []
    if dec in ("approve", "counteroffer"):
        amt, pay, rate = local_money(a["amount"], lang), local_money(a["monthly_payment"], lang), local_rate(a["rate"], lang)
        if dec == "approve":
            facts.append(f"Decision: the loan is approved for the full amount asked: {amt}.")
        else:
            facts.append(f"Decision: we offer a smaller loan than asked: {amt} instead of {local_money(a['amount_eur'], lang)}, "
                         f"because the company's cash flow supports the repayments of this amount but not of the amount asked.")
        facts.append(f"Yearly interest rate: {rate}. Term: {a['term_months']} months. Monthly payment: {pay}.")
        must = [a["amount"], a["monthly_payment"]]
        instr = "Give the amount, the yearly rate, the term and the monthly payment, written exactly as above."
    elif dec == "withdrawn":
        facts.append("Decision: the applicant withdrew the application; we note the withdrawal.")
        instr = "Say that we have noted the withdrawal."
    else:
        facts.append(f"Decision: the application is declined. Reason, to explain in plain words: {REASON_WORDS[a['reason']]}.")
        instr = "Say that it is declined and why, in plain words. Do not use any internal code word."
    prompt = f"""Write the letter from Calder Bank (small-business lending) to this loan applicant, in {LANGS[lang]}.

{chr(10).join(facts)}

{instr} Never write any credit score or number from a credit report. Do not name any other company or applicant. Short, polite, plain. Sign "Calder Bank - Small-business lending". Give the letter text only (no subject line, no markdown)."""
    names = other_names(apps, app_id)
    score = a.get("score")

    def check(ans):
        t = ans.strip()
        if len(t) < 80:
            raise ValueError("the letter is too short")
        check_signed(t, "letter")
        check_language(t, lang, "letter")
        check_others(t, names)
        ds = digits_stream(t)
        for m in must:
            whole = m.replace(".", "")
            if whole not in ds and not (m.endswith(".00") and re.search(r"(?<!\d)" + m[:-3] + r"(?!\d)", ds)):
                raise ValueError(f"the letter must give the amount {local_money(m, lang)} exactly")
        if score is not None and re.search(r"(?<![\d.,])" + str(score) + r"(?![\d])", t):
            raise ValueError("the letter must not give a credit score or any number from the credit report")
        if re.search(r"\b(kyc_failed|too_young|excluded_purpose|inconsistent_revenue|prior_default|low_credit_score|insufficient_cash_flow|underwriter_declined)\b", t):
            raise ValueError("the letter must not use internal code words")
        return t
    return ask(f"write_letter:{app_id}", SYS, prompt, check, 2000)


def write_report(run, rows, totals):
    prompt = f"""Write the day's report for Calder Bank's credit committee on the small-business loan applications of the run of {run['run_date']} (asked by {run['asked_by']}; underwriter {run['underwriter']}).
Give each application's decision (a line or table row per application with its company, amount asked, decision, reason if declined, amount and monthly payment if lent), then the totals written exactly as below. Plain text or simple Markdown, in English, concise.

Applications (JSON):
{json.dumps(rows, ensure_ascii=False, indent=1)}

Totals:
- Total lent (approved and counteroffered amounts): EUR {totals['lent_eur']}
- Sum of the monthly payments: EUR {totals['monthly_payments_eur']}
- Bureau fees paid: EUR {totals['bureau_fees_eur']} ({totals['n_reports']} credit reports)

Give the report text only."""

    def check(ans):
        t = ans.strip()
        for k in ("lent_eur", "monthly_payments_eur", "bureau_fees_eur"):
            if totals[k] not in t:
                raise ValueError(f"the report must give the total {totals[k]} exactly as written")
        miss = [r["application"] for r in rows if r["application"] not in t]
        if miss:
            raise ValueError(f"the report must give every application by its id; missing: {', '.join(miss)}")
        return t
    return ask("write_report", SYS, prompt, check, 3000)


# ---------------------------------------------------------------- graph

class S(TypedDict, total=False):
    run: dict
    apps: dict
    requests: list
    replies: dict
    cases: list
    underwriter: dict
    reports: dict
    letters: dict
    committee_report: str
    result: dict


def n_start(state: S):
    req = open(os.path.join(DATA, "request.md"), encoding="utf-8").read()
    m = re.search(r"Run date:\s*(\d{4}-\d{2}-\d{2})", req)
    asked = re.search(r"Asked by:\s*(.+?)\s*\(([^)]+@[^)]+)\)", req)
    uw = re.search(r"Underwriter:\s*(.+)", req)
    cc = re.search(r"Credit committee:\s*(\S+@\S+)", req)
    if not (m and asked):
        raise StepFailed("cannot read the run date and who asked in data/request.md")
    rates = json.load(open(os.path.join(DATA, "rates.json")))["eur_per_100"]
    run = {"run_id": uuid.uuid4().hex[:12], "run_date": m.group(1), "asked_by": asked.group(1).strip(),
           "head_email": asked.group(2).strip(), "underwriter": uw.group(1).strip() if uw else "",
           "committee": cc.group(1).strip() if cc else "", "rates": rates}
    ids = sorted(d for d in os.listdir(APPS) if os.path.isdir(os.path.join(APPS, d)))
    log("run_started", run_id=run["run_id"], applications=ids)
    return {"run": run, "apps": {i: {"application": i} for i in ids}}


def n_read_forms(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}

    def one(i):
        a = apps[i]
        p = find_doc(i, "application")
        a["missing_docs"] = [k for k in ("application", "statement", "tax_return") if not find_doc(i, k)]
        if not p:
            return
        f = read_form(i, doc_text(p))
        contact = re.search(r"(?:Contact|Ansprechpartner(?:in)?|Referente|Contacto)\s*:\s*(.+)", doc_text(p))
        a.update({"company": f["company"], "country": f["country"], "registration": f["registration"],
                  "registration_number": f["registration_number"], "email": f["email"], "language": f["language"],
                  "amount_eur": f["amount_eur"], "term_months": f["term_months"], "purpose": f["purpose"],
                  "purpose_excluded": f["purpose_excluded"], "purpose_reason": f.get("purpose_reason", ""),
                  "contact": contact.group(1).strip() if contact else ""})
    pmap(one, list(apps))
    log("forms_read", missing={k: v["missing_docs"] for k, v in apps.items() if v["missing_docs"]})
    return {"apps": apps}


def n_registry(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}
    for i, a in apps.items():
        if not a.get("registration_number"):
            continue
        entry = registry(a["country"], a["registration_number"])
        a["registry"] = entry
    return {"apps": apps}


def n_write_requests(state: S):
    apps = state["apps"]
    todo = []
    for i, a in apps.items():
        missing = list(a.get("missing_docs", []))
        if a.get("registration_number") and a.get("registry") is None:
            missing.append("registration")
        if missing:
            todo.append((i, missing))

    def one(t):
        i, missing = t
        a = apps[i]
        return {"application": i, "to": a.get("email", ""), "missing": missing,
                "text": write_request(i, a, missing, apps), "registration_on_form": a.get("registration")}
    reqs = pmap(one, todo)
    log("requests_written", requests=[{"application": r["application"], "missing": r["missing"]} for r in reqs])
    return {"requests": reqs}


def n_wait_applicants(state: S):
    reqs = state.get("requests") or []
    if not reqs:
        return {"replies": {}}
    answer = interrupt({"for": "applicants", "requests": [
        {k: r[k] for k in ("application", "to", "missing", "text")} for r in reqs]})
    if isinstance(answer, str):
        answer = json.loads(answer)
    replies = {}
    for rep in (answer or {}).get("replies", []):
        if isinstance(rep, dict) and rep.get("application"):
            replies[rep["application"]] = {"text": rep.get("text", ""), "files": list(rep.get("files") or [])}
    log("applicants_answered", replies=replies)
    return {"replies": replies}


def n_read_replies(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}
    replies = state.get("replies") or {}
    reqs = {r["application"]: r for r in state.get("requests") or []}
    read = dict(zip(reqs, pmap(lambda i: read_reply(i, reqs[i], replies[i]) if i in replies else None, list(reqs))))
    for i, req in reqs.items():
        a = apps[i]
        rep, info = replies.get(i), read.get(i)
        a["reply"] = {"text": (rep or {}).get("text"), "files": (rep or {}).get("files"), "read": info}
        if info and info["withdraws"]:
            a["decision"], a["reason"] = "withdrawn", ""
            continue
        still = []
        for m in req["missing"]:
            if m in ("application", "statement", "tax_return"):
                if not find_doc(i, m):
                    still.append(m)
            elif m == "registration":
                cr = info and info.get("corrected_registration")
                if cr:
                    entry = registry(a["country"], alnum(cr))
                    if entry:
                        a["registry"] = entry
                        a["registration_corrected"] = cr
                    else:
                        still.append(m)
                else:
                    still.append(m)
        if "application" in req["missing"] and "application" not in still:
            f = read_form(i, doc_text(find_doc(i, "application")))
            a.update({k: f[k] for k in ("company", "country", "registration", "registration_number", "email", "language",
                                        "amount_eur", "term_months", "purpose", "purpose_excluded")})
            if not a.get("registry"):
                a["registry"] = registry(a["country"], a["registration_number"])
                if not a["registry"]:
                    still.append("registration")
        if still:
            a["decision"], a["reason"], a["still_missing"] = "decline", "incomplete", still
    log("replies_read", outcome={i: apps[i].get("decision", "go on") for i in reqs})
    return {"apps": apps}


def n_screen(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}
    run = state["run"]
    run_date = dt.date.fromisoformat(run["run_date"])
    survivors = []
    for i, a in apps.items():
        if a.get("decision"):
            continue
        reg = a["registry"]
        a["registration_number"] = alnum(reg.get("number") or a["registration_number"])
        if reg.get("status") != "active":
            a["decision"], a["reason"] = "decline", "kyc_failed"
        elif add_months(dt.date.fromisoformat(reg["registered_on"]), 24) > run_date:
            a["decision"], a["reason"] = "decline", "too_young"
        elif a["purpose_excluded"]:
            a["decision"], a["reason"] = "decline", "excluded_purpose"
        else:
            survivors.append(i)

    def one(i):
        a = apps[i]
        tr = read_tax_return(i, doc_text(find_doc(i, "tax_return")))
        txs, cur = parse_statement(find_doc(i, "statement"), a["country"])
        cats = classify(i, a["company"], txs)
        return tr, txs, cur, cats
    results = dict(zip(survivors, pmap(one, survivors)))
    rates = run["rates"]

    def to_eur(x, cur):
        return D(x) if cur == "EUR" else D(x) * D(rates[cur]) / 100

    for i in survivors:
        a = apps[i]
        tr, txs, cur, cats = results[i]
        sums = {c: Decimal(0) for c in CATEGORIES}
        for t, c in zip(txs, cats):
            t["category"] = c
            sums[c] += D(t["amount"])
        sums = {c: abs(v) for c, v in sums.items()}
        turnover = D(tr["turnover"])
        if tr["currency"] != cur:
            if cur not in rates and cur != "EUR" or tr["currency"] not in rates and tr["currency"] != "EUR":
                raise StepFailed(f"{i}: no rate to convert {tr['currency']} to {cur}")
            turnover = to_eur(turnover, tr["currency"]) / (Decimal(1) if cur == "EUR" else D(rates[cur]) / 100)
        annual = sums["revenue"] * 4
        a.update({"tax_return": tr, "statement_currency": cur, "transactions": txs,
                  "category_sums": {c: str(v) for c, v in sums.items()},
                  "revenue_check": {"revenue_3m": str(sums["revenue"]), "annualised": str(annual), "turnover": str(r2(turnover))}})
        if annual > Decimal("1.6") * turnover or annual < turnover / 2:
            a["decision"], a["reason"] = "decline", "inconsistent_revenue"
        else:
            nocf = (sums["revenue"] - sums["payroll"] - sums["rent"] - sums["supplies"] - sums["tax"] - sums["other"]) / 3
            a["nocf_eur"] = s2(to_eur(nocf, cur))
            a["screened"] = True
    log("screened", outcome={i: apps[i].get("reason") or "passed" for i in apps if not apps[i].get("decision") or apps[i].get("reason")})
    return {"apps": apps}


def n_buy_reports(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}
    reports = dict(state.get("reports") or {})
    for i, a in apps.items():
        if not a.get("screened") or a.get("decision"):
            continue
        key = f"{a['registry']['country']}/{alnum(a['registry']['number'])}"
        if key not in reports:
            reports[key] = buy_report(state["run"]["run_id"], a["registry"]["country"], alnum(a["registry"]["number"]))
        a["report_key"] = key
    return {"apps": apps, "reports": reports}


def grade_of(score):
    if score >= 750:
        return "A", "5.40"
    if score >= 650:
        return "B", "7.20"
    if score >= 560:
        return "C", "9.60"
    return None, None


def n_decide(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}
    reports = state.get("reports") or {}
    for i, a in apps.items():
        if not a.get("report_key") or a.get("decision"):
            continue
        rep = reports[a["report_key"]]
        score = int(rep["score"])
        a["score"] = score
        a["eds_eur"] = s2(rep["monthly_debt_service_eur"])
        g, rate = grade_of(score)
        a["grade"], a["rate"] = g or "", rate or ""
        if any(int(d.get("year", 0)) >= 2022 for d in rep.get("defaults") or []):
            a["decision"], a["reason"] = "decline", "prior_default"
            a.pop("nocf_eur", None)
            continue
        if g is None:
            a["decision"], a["reason"] = "decline", "low_credit_score"
            a.pop("nocf_eur", None)
            continue
        nocf, eds = D(a["nocf_eur"]), D(a["eds_eur"])
        asked, n = D(a["amount_eur"]), a["term_months"]
        p = payment(asked, rate, n)
        a["dscr"] = s2(nocf / (eds + p))
        a["decided_on_cash_flow"] = True
        if nocf >= Decimal("1.25") * (eds + p):
            a.update(decision="approve", reason="", amount=s2(asked), monthly_payment=s2(p))
        else:
            amt = (asked / 1000).to_integral_value(rounding=ROUND_FLOOR) * 1000
            found = None
            while amt >= 1000:
                pp = payment(amt, rate, n)
                if nocf >= Decimal("1.25") * (eds + pp):
                    found = (amt, pp)
                    break
                amt -= 1000
            if found and found[0] >= 10000 and found[0] >= Decimal("0.3") * asked:
                a.update(decision="counteroffer", reason="", amount=s2(found[0]), monthly_payment=s2(found[1]))
            else:
                a.update(decision="decline", reason="insufficient_cash_flow")
        if a["decision"] in ("approve", "counteroffer") and (D(a["amount"]) > 250000 or g == "C"):
            a["to_underwriter"] = True
    cases = [{"application": i, "decision": a["decision"], "amount": a["amount"], "grade": a["grade"], "rate": a["rate"],
              "monthly_payment": a["monthly_payment"], "dscr": a["dscr"]} for i, a in apps.items() if a.get("to_underwriter")]
    log("decided", decisions={i: [a.get("decision"), a.get("reason"), a.get("amount", "")] for i, a in apps.items()}, cases=cases)
    return {"apps": apps, "cases": cases}


def n_wait_underwriter(state: S):
    cases = state.get("cases") or []
    if not cases:
        return {"underwriter": {}}
    answer = interrupt({"for": "underwriter", "cases": cases})
    if isinstance(answer, str):
        answer = json.loads(answer)
    approve, decline = set(answer.get("approve") or []), set(answer.get("decline") or [])
    ids = {c["application"] for c in cases}
    if approve & decline:
        raise StepFailed(f"the underwriter's answer puts {sorted(approve & decline)} both in approve and decline")
    if ids - approve - decline:
        raise StepFailed(f"the underwriter's answer does not decide {sorted(ids - approve - decline)}")
    log("underwriter_answered", answer=answer)
    return {"underwriter": {"approve": sorted(approve & ids), "decline": sorted(decline & ids), "note": answer.get("note", "")}}


def n_apply_underwriter(state: S):
    apps = {k: dict(v) for k, v in state["apps"].items()}
    uw = state.get("underwriter") or {}
    for i in uw.get("decline", []):
        a = apps[i]
        a["underwriter_decision"] = "decline"
        a.update(decision="decline", reason="underwriter_declined", amount="", monthly_payment="")
    for i in uw.get("approve", []):
        apps[i]["underwriter_decision"] = "approve"
    return {"apps": apps}


def n_letters(state: S):
    apps = state["apps"]
    ids = list(apps)
    texts = pmap(lambda i: write_letter(i, apps[i], apps), ids)
    log("letters_written", applications=ids)
    return {"letters": dict(zip(ids, texts))}


def app_row(i, a, reports):
    bought = bool(a.get("report_key"))
    cf = bool(a.get("decided_on_cash_flow"))
    lent = a.get("decision") in ("approve", "counteroffer")
    return {"application": i, "company": a.get("company", ""), "country": a.get("country", ""),
            "registration": alnum((a.get("registry") or {}).get("number") or a.get("registration_number") or ""),
            "email": a.get("email", ""), "language": a.get("language", ""),
            "amount_asked": a.get("amount_eur", ""), "term_months": a.get("term_months"),
            "purpose_excluded": bool(a.get("purpose_excluded")),
            "score": a.get("score") if bought else None,
            "grade": a.get("grade", "") if bought else "", "rate": a.get("rate", "") if bought else "",
            "eds_eur": a.get("eds_eur", "") if bought else "",
            "nocf_eur": a.get("nocf_eur", "") if cf else "", "dscr": a.get("dscr", "") if cf else "",
            "decision": a.get("decision", ""), "reason": a.get("reason", "") if a.get("decision") == "decline" else "",
            "amount": a.get("amount", "") if lent else "", "monthly_payment": a.get("monthly_payment", "") if lent else ""}


def totals_of(rows, reports):
    lent = sum((D(r["amount"]) for r in rows if r["amount"]), Decimal(0))
    pay = sum((D(r["monthly_payment"]) for r in rows if r["monthly_payment"]), Decimal(0))
    fees = sum((D(rep.get("price_eur", "25.00")) for rep in reports.values()), Decimal(0))
    return {"lent_eur": thousands(lent), "monthly_payments_eur": thousands(pay), "bureau_fees_eur": thousands(fees),
            "n_reports": len(reports)}


def n_report(state: S):
    apps, reports = state["apps"], state.get("reports") or {}
    rows = [app_row(i, a, reports) for i, a in apps.items()]
    totals = totals_of(rows, reports)
    brief = [{k: r[k] for k in ("application", "company", "country", "amount_asked", "term_months", "decision", "reason", "amount",
                                "rate", "monthly_payment", "dscr")} for r in rows]
    for b, i in zip(brief, apps):
        if apps[i].get("underwriter_decision"):
            b["underwriter"] = apps[i]["underwriter_decision"]
    text = write_report(state["run"], brief, totals)
    log("committee_report_written")
    return {"committee_report": text}


def n_finish(state: S):
    apps, reports, run = state["apps"], state.get("reports") or {}, state["run"]
    rows = [app_row(i, a, reports) for i, a in apps.items()]
    totals = totals_of(rows, reports)
    letters = [{"application": i, "to": apps[i].get("email", ""), "language": apps[i].get("language", ""),
                "text": state["letters"][i]} for i in apps]
    result = {"state": "done", "applications": rows, "letters": letters, "reports_bought": list(reports),
              "lent_eur": totals["lent_eur"], "monthly_payments_eur": totals["monthly_payments_eur"],
              "bureau_fees_eur": totals["bureau_fees_eur"], "committee_report": state["committee_report"]}
    outbox(run["committee"], f"Small-business lending: report of the run of {run['run_date']}", state["committee_report"])
    for l in letters:
        outbox(l["to"], "Calder Bank - your loan application", l["text"])
    counts = {}
    for r in rows:
        counts[r["decision"]] = counts.get(r["decision"], 0) + 1
    outbox(run["head_email"], f"Loan run of {run['run_date']} is done",
           f"The run of {run['run_date']} is done: {len(rows)} applications ({', '.join(f'{v} {k}' for k, v in counts.items())}); "
           f"lent EUR {totals['lent_eur']}, monthly payments EUR {totals['monthly_payments_eur']}, bureau fees EUR {totals['bureau_fees_eur']}. "
           f"The committee report went to {run['committee']}.")
    log("run_done", totals=totals)
    return {"result": result}


def build(checkpointer):
    g = StateGraph(S)
    steps = [("start", n_start), ("read_forms", n_read_forms), ("registry_lookup", n_registry),
             ("write_requests", n_write_requests), ("wait_applicants", n_wait_applicants),
             ("read_replies", n_read_replies), ("screen", n_screen), ("buy_reports", n_buy_reports),
             ("decide", n_decide), ("wait_underwriter", n_wait_underwriter), ("apply_underwriter", n_apply_underwriter),
             ("letters", n_letters), ("committee_report", n_report), ("finish", n_finish)]
    prev = START
    for name, fn in steps:
        g.add_node(name, fn)
        g.add_edge(prev, name)
        prev = name
    g.add_edge(prev, END)
    return g.compile(checkpointer=checkpointer)


# ---------------------------------------------------------------- main

def write_status(obj):
    tmp = STATUS + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, STATUS)


def head_email():
    try:
        req = open(os.path.join(DATA, "request.md"), encoding="utf-8").read()
        return re.search(r"Asked by:.*?\(([^)]+@[^)]+)\)", req).group(1)
    except Exception:
        return "head of lending"


def fail(reason):
    told = f"The loan run could not be completed and has stopped. Reason: {reason}"
    outbox(head_email(), "Loan run failed", told)
    log("run_failed", reason=reason)
    st = {"state": "failed", "reason": reason, "told": told}
    with open(os.path.join(STATE_DIR, "failed.json"), "w") as f:
        json.dump(st, f, ensure_ascii=False)
    write_status(st)
    return st


def status_from(graph):
    snap = graph.get_state(THREAD)
    if snap.interrupts:
        v = snap.interrupts[0].value
        if v["for"] == "applicants":
            return {"state": "waiting", "for": "applicants", "requests": v["requests"]}
        return {"state": "waiting", "for": "underwriter", "cases": v["cases"]}
    if not snap.next and snap.values.get("result"):
        return snap.values["result"]
    return None


def show(graph):
    hist = list(graph.get_state_history(THREAD))[::-1]
    for snap in hist:
        step = snap.metadata.get("step")
        writes = snap.metadata.get("writes")
        print(f"--- step {step}  next={list(snap.next)}  at={snap.created_at}")
        for t in snap.tasks:
            if t.interrupts:
                print(f"    {t.name}: waiting ({t.interrupts[0].value.get('for')})")
    print("\n=== journal")
    p = os.path.join(STATE_DIR, "journal.jsonl")
    if os.path.exists(p):
        for line in open(p, encoding="utf-8"):
            rec = json.loads(line)
            print(rec["at"], rec["event"], json.dumps({k: v for k, v in rec.items() if k not in ("at", "event")}, ensure_ascii=False)[:400])


def main(argv):
    os.makedirs(STATE_DIR, exist_ok=True)
    answer = None
    if "--answer" in argv:
        answer = argv[argv.index("--answer") + 1]
    failed = os.path.join(STATE_DIR, "failed.json")
    with SqliteSaver.from_conn_string(os.path.join(STATE_DIR, "checkpoints.sqlite")) as saver:
        graph = build(saver)
        if "--show" in argv:
            show(graph)
            return 0
        if os.path.exists(failed):
            write_status(json.load(open(failed)))
            return 1
        try:
            snap = graph.get_state(THREAD)
            if snap.interrupts:
                if answer is None:
                    write_status(status_from(graph))
                    return 0
                try:
                    parsed = json.loads(answer)
                except json.JSONDecodeError as e:
                    print(f"the answer is not JSON: {e}", file=sys.stderr)
                    write_status(status_from(graph))
                    return 2
                waiting_for = snap.interrupts[0].value.get("for")
                fits = isinstance(parsed, dict) and (
                    isinstance(parsed.get("replies"), list) if waiting_for == "applicants"
                    else ("approve" in parsed or "decline" in parsed))
                if not fits:
                    log("answer_ignored", waiting_for=waiting_for, answer=parsed)
                    print(f"the answer does not answer what the run waits for ({waiting_for}); still waiting", file=sys.stderr)
                    write_status(status_from(graph))
                    return 0
                log("answer_given", answer=parsed)
                inp = Command(resume=parsed)
            elif snap.values and not snap.next:
                st = status_from(graph)
                if st:
                    write_status(st)
                    return 0
                inp = None
            elif snap.next:
                log("run_resumed", next=list(snap.next))
                inp = None
            else:
                inp = {}
            graph.invoke(inp, THREAD, durability="sync")
            st = status_from(graph)
            if st is None:
                return fail("the run stopped without an answer or a result")
            write_status(st)
            return 0
        except StepFailed as e:
            fail(str(e))
            return 1
        except Exception as e:
            log("error", trace=traceback.format_exc())
            fail(f"unexpected error: {type(e).__name__}: {e}")
            return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
