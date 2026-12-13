"""What the Python and LangGraph versions share: the model calls with their
prompts and checks (the same words as compare/complex/spina/main.spina),
the asking itself, and the steps that are computed. Only the orchestration
differs between the two: python/main.py and langgraph/main.py.
"""
import json
import os
import re
import threading
import time

import anthropic

MODEL = "claude-haiku-5-5"
HERE = os.getcwd()
_client = None
_log = threading.Lock()


class Failed(Exception):
    """A step gave nothing that passed its checks, or could not be done."""


def client():
    global _client
    if _client is None:
        _client = anthropic.Anthropic(max_retries=4)
    return _client


def log(line: dict) -> None:
    """One line per model call and per finished step, in steps.jsonl: what
    the harness counts, and what shows the run afterwards."""
    with _log, open(os.path.join(HERE, "steps.jsonl"), "a") as f:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
        f.flush()
        os.fsync(f.fileno())


# ---- the shapes asked for -------------------------------------------------

def obj(props: dict) -> dict:
    return {"type": "object", "properties": props, "required": list(props), "additionalProperties": False}


TEXT = {"type": "string"}
INT = {"type": "integer"}
QUOTE = obj({
    "supplier": TEXT, "currency": TEXT, "price_cents": INT,
    # No `minimum`/`maximum`: the API refuses them in a shape (found by a
    # run); the checks below hold them.
    "per_units": INT, "lead_days": INT,
    "warranty_years": INT, "warranty_stated": {"type": "boolean"}, "iso9001": TEXT,
    "discount_percent": INT, "discount_min_units": INT, "valid_until": TEXT,
})
RISK = obj({"level": TEXT, "points": {"type": "array", "items": TEXT}})
REVIEW = obj({"pass": {"type": "boolean"}, "problems": {"type": "array", "items": TEXT}})


def ask(key: str, goal: str, name: str, shape: dict, checks: list, store: dict | None = None):
    """Asks for `name` under `shape`, holds it to `checks` (each a test and
    the words that say what it wants), and asks again with the reasons:
    three attempts. With a store, a step already done is not asked again."""
    if store is not None and key in store:
        return store[key]
    prompt = goal + "\nIt is accepted only if:\n" + "\n".join(f"- {w}" for _, w in checks)
    prompt += f"\n\nHand in `{name}` when it is ready, and nothing else."
    schema = obj({name: shape})
    messages = [{"role": "user", "content": prompt}]
    reasons = []
    for attempt in range(3):
        try:
            r = client().messages.create(
                model=MODEL, max_tokens=4096, messages=messages,
                output_config={"format": {"type": "json_schema", "schema": schema}},
            )
        except anthropic.APIError as e:
            raise Failed(f"{key}: the model could not be reached: {e}") from e
        log({"key": key, "attempt": attempt + 1, "input_tokens": r.usage.input_tokens,
             "output_tokens": r.usage.output_tokens, "at": time.time()})
        if r.stop_reason == "refusal":
            raise Failed(f"{key}: the model declined")
        text = "".join(b.text for b in r.content if b.type == "text")
        wrong = []
        try:
            value = json.loads(text)[name]
        except (json.JSONDecodeError, KeyError, TypeError) as e:
            wrong, value = [f"the answer is not the JSON asked for ({e})"], None
        if not wrong:
            for test, words in checks:
                try:
                    ok = test(value)
                except Exception:  # a check that cannot be read is a check that failed
                    ok = False
                if not ok:
                    wrong.append(words)
        if not wrong:
            log({"key": key, "done": True, "value": value, "at": time.time()})
            if store is not None:
                store[key] = value
            return value
        reasons.append(f"attempt {attempt + 1}: " + "; ".join(wrong))
        log({"key": key, "refused": True, "reasons": wrong})
        messages += [
            {"role": "assistant", "content": text or "(nothing)"},
            {"role": "user", "content": "Your earlier attempts at this task were rejected:\n- "
             + "\n- ".join(reasons) + "\nThe result must get past all of these at once. Answer again, in the same shape."},
        ]
    raise Failed(f"{key}: after 3 attempts: {reasons[-1]}")


# ---- computed: money, numbers, prices, the policy ---------------------------

def cents(c: int) -> str:
    return f"{c % 100:02d}"


def money(c: int) -> str:
    return f"{c // 100}.{cents(c)}"


def thousands(n: int) -> str:
    return f"{n:,}"


def eur(c: int) -> str:
    return f"{thousands(c // 100)}.{cents(c)}"


def numbers(text: str) -> list[str]:
    """The numbers a text writes, each as it writes it (as the Spina version's `numbers`)."""
    t = f"{text} "
    for a in ["%", "\n", "(", ")", "€", "$", "£", "-", ". ", ", ", "; ", ": "]:
        t = t.replace(a, " ")
    return [w for w in t.split(" ") if w[:1].isdigit()]


def day(date: str) -> int:
    try:
        return int(date.replace("-", ""))
    except ValueError:
        return 0


def total(q: dict, quantity: int, rates: dict) -> int:
    gross = q["price_cents"] * quantity // q["per_units"]
    if q["discount_percent"] > 0 and quantity >= q["discount_min_units"]:
        gross = gross * (100 - q["discount_percent"]) // 100
    return gross * rates.get(q["currency"], 100) // 100


def blocked_by(name: str, blocked: str) -> bool:
    for line in blocked.splitlines()[1:]:
        words = line.split(" ")
        if len(line.split()) >= 2 and " ".join(words[:2]).lower() in name.lower():
            return True
    return False


def out(q: dict, blocked: str, order_day: int, most_days: int = 30, least_years: int = 2) -> str:
    if blocked_by(q["supplier"], blocked):
        return "blocked"
    if q["iso9001"] != "held":
        return "iso"
    if q["lead_days"] > most_days:
        return "lead"
    if not q["warranty_stated"] or q["warranty_years"] < least_years:
        return "warranty"
    if day(q["valid_until"]) < order_day:
        return "expired"
    return ""


def why(p: dict) -> str:
    q = p["quote"]
    return {"blocked": "on the blocked list", "iso": "no ISO 9001 certificate held",
            "lead": f"lead time of {q['lead_days']} days, over 30", "warranty": "no warranty stated"}.get(
        p["out"], f"quote expired on {q['valid_until']}")


# ---- the model steps: prompts and checks ------------------------------------

def read_quote(file: str, text: str, store=None) -> dict:
    goal = (f"Read this supplier's quote and say what it offers, as it says it.\n{text}\n"
            "Prices are in cents of the quote's own currency (EUR, USD or GBP), for the number of bottles the price is for "
            "(per_units: 1 for a unit price, 24 for a carton of 24). Lead time in days from the order (a week is 7 days). "
            "iso9001 is \"held\" for a current certificate, \"pending\" for one applied for or scheduled, \"none\" otherwise. "
            "warranty_stated is false, and warranty_years 0, when the quote says nothing of a warranty. A discount is its "
            "percent and the quantity from which it applies (0 and 0 for none). valid_until is the last day the quote holds, YYYY-MM-DD.")
    checks = [
        (lambda q: q["currency"] in ("EUR", "USD", "GBP"), "currency is EUR, USD or GBP"),
        (lambda q: money(q["price_cents"]) in text, "the price is written in the quote as it is given: 11.80 is 1180 cents"),
        (lambda q: q["per_units"] >= 1, "per_units is 1 or more"),
        (lambda q: 1 <= q["lead_days"] <= 365, "a lead time in days"),
        (lambda q: q["iso9001"] in ("held", "pending", "none"), "iso9001 is held, pending or none"),
        (lambda q: q["warranty_stated"] or q["warranty_years"] == 0, "no warranty years where none is stated"),
        (lambda q: not q["warranty_stated"] or f"{q['warranty_years']} year" in text or f"{q['warranty_years']}-year" in text,
         "the warranty is the number of years the quote writes"),
        (lambda q: q["discount_percent"] == 0 or f"{q['discount_percent']}%" in text, "the discount is the percent the quote writes"),
        (lambda q: day(q["valid_until"]) > 20200101 and len(q["valid_until"]) == 10, "valid_until is a date, YYYY-MM-DD"),
        (lambda q: all(w in text for w in q["supplier"].split(" ")[:1]), "the supplier's name as the quote writes it"),
        (lambda q: len(q["supplier"].split()) <= 6, "the supplier's name alone"),
    ]
    return ask(f"read:{file}", goal, "quote", QUOTE, checks, store)


def clarify(p: dict, quantity: int, store=None) -> str:
    q, text = p["quote"], p["text"]
    goal = (f"Write a short email to {q['supplier']} asking them to state in writing the warranty their quote for "
            f"{quantity} insulated bottles carries. Their quote:\n{text}")
    first = (q["supplier"].split(" ") or [""])[0]
    checks = [
        (lambda m: "warranty" in m.lower(), "it asks about the warranty"),
        (lambda m: first in m, "it names the supplier"),
        (lambda m: 30 <= len(m.split()) <= 150, "thirty to a hundred and fifty words"),
        (lambda m: all(n in numbers(text) or n == str(quantity) or n == thousands(quantity) for n in numbers(m)),
         "no figure the quote does not give"),
    ]
    return ask(f"clarify:{p['file']}", goal, "mail", TEXT, checks, store)


def risks(p: dict, quantity: int, store=None) -> dict:
    q, text = p["quote"], p["text"]
    goal = (f"Weigh the risks of ordering {quantity} bottles from {q['supplier']}, from its quote alone. Their quote:\n{text}\n"
            "The level is low, medium or high; the points are what a buyer should watch.")
    checks = [
        (lambda r: r["level"] in ("low", "medium", "high"), "level is low, medium or high"),
        (lambda r: 1 <= len(r["points"]) <= 4, "one to four points"),
        (lambda r: all(3 <= len(x.split()) <= 30 for x in r["points"]), "a point is three to thirty words"),
        (lambda r: all(x.lower() != text.lower() for x in r["points"]), "a point, not the quote again"),
        (lambda r: all(n in numbers(text) for n in numbers(" ".join(r["points"]))), "no figure the quote does not give"),
    ]
    return ask(f"risks:{p['file']}", goal, "risk", RISK, checks, store)


def recommend(c: dict, note: str, draft: int, rnd: int, earlier: list, store=None) -> str:
    asked = "" if not note else f"The purchasing manager sent the last recommendation back with this note, which this one must answer: {note}\n"
    # As the Spina engine words a round of `repeat up to 3 until review.pass`.
    rounds = ("What you hand in is then measured (`review`), and this step is repeated until this holds: review.pass. "
              f"This is round {rnd} of 3.")
    if earlier:
        rounds += " No round so far met it. They produced:"
        for memo, rv in earlier:
            rounds += f"\n- {' '.join(memo.split())}; `review` was {json.dumps(rv, ensure_ascii=False)[:400]}"
        rounds += "\nHand in something different from all of these, that does make it hold."
    rounds += "\n"
    goal = (f"Write the recommendation to the purchasing manager for this request:\n{c['request']}\n"
            f"The suppliers that meet the policy, cheapest first:\n{c['facts']}\nThe suppliers left out, and why:\n{c['reasons']}\n"
            f"Recommend the cheapest that meets the policy, {c['winner']}, at {c['total']} EUR. Start with a summary paragraph.\n{asked}{rounds}")
    checks = [
        (lambda m: c["winner"] in m, f"it names {c['winner']}"),
        (lambda m: all(n in m for n in c["names"]), "it names every supplier left out"),
        (lambda m: c["total"] in m, f"it gives the total, {c['total']} EUR"),
        (lambda m: 120 <= len(m.split()) <= 450, "a hundred and twenty to four hundred and fifty words"),
        (lambda m: all(n in c["figures"] for n in numbers(m)), "every figure in it is one of the quotes or the figures above"),
    ]
    return ask(f"recommend:{draft}:{rnd}", goal, "memo", TEXT, checks, store)


def review(c: dict, memo: str, note: str, draft: int, rnd: int, store=None) -> dict:
    asked = "" if not note else f"The purchasing manager sent the last recommendation back with this note, which this one must answer: {note}\n"
    goal = ("Review this recommendation against the request, the purchasing policy and the facts it was written from. Take them as "
            "established: do not ask for them to be verified. Pass it if every statement in it agrees with them and it names the "
            "supplier to choose and every supplier left out; otherwise list each statement that does not.\n"
            f"The request:\n{c['request']}\nThe policy:\n{c['policy']}\nThe facts:\n{c['facts']}\n{c['reasons']}\n{asked}The recommendation:\n{memo}")
    checks = [
        (lambda r: r["pass"] or len(r["problems"]) >= 1, "a review that does not pass says what is wrong"),
        (lambda r: all(len(x.split()) <= 40 for x in r["problems"]), "a problem in forty words at most"),
    ]
    return ask(f"review:{draft}:{rnd}", goal, "review", REVIEW, checks, store)


def order(c: dict, store=None) -> str:
    goal = (f"Write the purchase order for {thousands(c['quantity'])} insulated stainless-steel bottles (500 ml) from {c['winner']}: "
            f"unit price {eur(c['unit'])} EUR, total {c['total']} EUR, delivery to {c['address']}, ordered on {c['order_date']}. "
            "Write the amounts exactly as given.")
    checks = [
        (lambda po: c["winner"] in po, f"it names {c['winner']}"),
        (lambda po: thousands(c["quantity"]) in po or str(c["quantity"]) in po, f"it orders {thousands(c['quantity'])} bottles"),
        (lambda po: eur(c["unit"]) in po or money(c["unit"]) in po, f"it gives the unit price, {eur(c['unit'])} EUR"),
        (lambda po: c["total"] in po, f"it gives the total, {c['total']} EUR"),
        (lambda po: "12 rue des Docks" in po, "it gives the delivery address"),
        (lambda po: len(po.split()) <= 300, "three hundred words at most"),
    ]
    return ask("order", goal, "po", TEXT, checks, store)


# ---- computed between the model steps -----------------------------------------

def inputs() -> dict:
    d = os.path.join(HERE, "data")
    rates = json.load(open(os.path.join(d, "rates.json")))["to_eur_per_100"]
    return {
        "request": open(os.path.join(d, "request.md")).read(),
        "policy": open(os.path.join(d, "policy.md")).read(),
        "blocked": open(os.path.join(d, "blocked.txt")).read(),
        "rates": rates, "quantity": 2000, "order_date": "2027-01-10",
        "address": "Entrepôt Lyon-Sud, 12 rue des Docks, 69007 Lyon",
        "files": sorted(os.listdir(os.path.join(d, "quotes"))),
    }


def quote_text(file: str) -> str:
    return open(os.path.join(HERE, "data", "quotes", file)).read()


def priced(i: dict, seen: list) -> list:
    return [{**s, "total": total(s["quote"], i["quantity"], i["rates"]),
             "out": out(s["quote"], i["blocked"], day(i["order_date"]))} for s in seen]


def case(i: dict, ps: list, weighed: list) -> dict:
    """What the recommendation is written from: the ranking, the reasons,
    the winner and the figures a memo may give."""
    kept = [p for p in ps if p["out"] == ""]
    left = [p for p in ps if p["out"] != ""]
    if not kept:
        raise Failed("no quote meets the policy")
    ws = sorted(weighed, key=lambda w: w["total"])
    winner = ws[0]
    q = i["quantity"]
    ranking = "\n".join(
        f"- {w['quote']['supplier']}: {eur(w['total'])} EUR for {thousands(q)} (quoted {money(w['quote']['price_cents'])} "
        f"{w['quote']['currency']} for {w['quote']['per_units']}, "
        + (f"{w['quote']['discount_percent']}% off from {w['quote']['discount_min_units']} units" if w["quote"]["discount_percent"] > 0 else "no discount")
        + f"), {w['quote']['lead_days']} days, warranty {w['quote']['warranty_years']} years, ISO 9001 held, valid until "
        f"{w['quote']['valid_until']}; risk {w['level']}: {'; '.join(w['points'])}" for w in ws)
    reasons = "\n".join(f"- {p['quote']['supplier']}: {why(p)}" for p in left)
    unit = winner["total"] // q
    r = i["rates"]
    facts = (f"Every price is delivered to Lyon, as each quote says. Rates of the day: 1 USD = {money(r['USD'])} EUR, "
             f"1 GBP = {money(r['GBP'])} EUR. These facts were read from the quotes and the totals computed from them by the program.\n{ranking}")
    texts = "\n".join(p["text"] for p in ps)
    return {
        "request": i["request"], "policy": i["policy"], "facts": facts, "reasons": reasons,
        "winner": winner["quote"]["supplier"], "total": eur(winner["total"]), "unit": unit,
        "names": [(p["quote"]["supplier"].split(" ") or [""])[0] for p in left],
        "figures": numbers(f"{ranking}\n{reasons}\n{eur(unit)} {money(unit)} {i['request']}\n{texts}"),
        "quantity": q, "address": i["address"], "order_date": i["order_date"],
        "said": [
            "kept: " + "; ".join(f"{p['quote']['supplier']} {eur(p['total'])}" for p in kept),
            "left out: " + "; ".join(f"{p['quote']['supplier']} ({p['out']})" for p in left),
            f"winner: {winner['quote']['supplier']} {eur(winner['total'])} EUR, {eur(unit)} EUR a unit",
        ],
    }
