# Race 3: a day of support tickets nobody had seen

Three agents wrote one workflow each from the same spec (`TASK.md`):
Leash, plain Python and LangGraph. The workflow takes 16 customer support
tickets: emails, chat transcripts, a scanned letter as PDF and a typed one
in Word, in English, French, German and Spanish. It reads each one, finds
the order it is about (by number, or by the sender when they gave none),
and decides it by a nine-rule policy:

- duplicates;
- safety hazards;
- tickets with no order;
- damage on arrival and its photo;
- warranty months;
- return windows;
- double card charges;
- late deliveries;
- refunds over 150 EUR, which wait for a supervisor who approves or denies
  each one.

It then finds a faulty batch (three or more orders of one product and
batch), reports it to the product team, replies to every customer in their
own language, and sums the day up in EUR. No side had seen the task, the
data or the right answers (`harness/truth.json`, computed from the policy by
`harness/reference.py`) before. Every model call is `claude-haiku-5-5`,
through the same relay.

The data has traps:
- a ticket that says "no smoke or smell" (not a safety report);
- a Spanish letter whose received stamp differs from the day it was written;
- a sender with no order whose name is one letter from a customer's;
- a customer with two orders;
- a follow-up message that duplicates an earlier ticket;
- a kettle of the faulty model from another batch.

Each program was played 20 times: 10 runs to the end and 10 runs killed with
`kill -9` partway and started again (`harness/batch.py`, `harness/judge.py`).
The judge plays the supervisor and denies one of the two refunds put to them.
`harness/score.py` marks each run with no model. The runs are in `runs/`.

## Score

| Side | All right | Ended done | Resumed after a kill | Calls a run | $ a run | Seconds a run |
|---|---|---|---|---|---|---|
| Leash | **20/20** | 20/20 | 10/10 | 33 | 0.016 | 21 |
| Python | **20/20** | 20/20 | 10/10 | 34 | 0.007 | 27 |
| LangGraph | **20/20** | 20/20 | 10/10 | 35 | 0.011 | 35 |
| Leash, engine fixed after the race (same program) | **20/20** | 20/20 | 10/10 | 33 | 0.010 | 21 |

Every mark was right in every run, on every side:
- every ticket read;
- every order, action, rule, amount and currency;
- the right two refunds put to the supervisor;
- the incident (KT-200, batch L2304, three orders);
- every reply to the right address, in the right language, with its order
  and amount and no other customer's order;
- both totals (523.66 EUR refunded, 465.08 EUR store credit);
- the summary;
- after each kill, no finished call paid again.

**Who won.** No one on correctness: all three sides are at 20/20. Python was
written fastest and runs cheapest. Leash was written with the fewest calls,
in the least code, and runs fastest. LangGraph took the longest to write and
needed the most code.

| Writing the program | Time | Model calls | $ | Lines |
|---|---|---|---|---|
| Leash | 539 s | 67 | 0.032 | 401 (`main.leash`) + 77 (`run.sh`) |
| Python | 424 s | 95 | 0.022 | 777 (`app.py`) + 5 |
| LangGraph | 613 s | 71 | 0.022 | 962 (`app.py`) + 4 |

All three put the model only where the spec does: reading tickets, writing
replies and the incident report (Python and LangGraph also had it write the
summary; Leash computed it). The program does all the rest. That is why all
three are right every time: unlike race 2, nothing the policy decides was
left to the model.

## What the race found in Leash

- **A Leash run cost twice as much as Python's.** Leash sent 123,000 input
  tokens a run against Python's 25,000, and 5,100 tokens per reply against
  600. The reply task has a check, `!other_order_named(reply, order_id,
  orders)`, and the engine gives a model every value its checks read. So
  the whole orders table, twenty rows of JSON, went out with each of the 15
  replies. The engine now names such a value (a large one only the checks
  read) with its size instead of sending it, and still states the checks in
  full. On the same program that took a run from $0.016 to $0.010 (70,000
  tokens), still 20/20 (`runs/leash-engine.jsonl`). The rest of the gap is
  what Leash sends on purpose: each value under its name, each check with
  its condition, the result's shape with its field descriptions, and `calc`.
- **`date_in` did not read "15 de mayo de 2027"** (the Spanish letter's
  stamp). It now takes a year after "de", as it already took a day before
  one.
- The writer also hit a lambda with a block body (`(i, p) => { let r = …;
  … }`), which Leash does not have: it wrote named `fn`s instead.

## The scorer

The first judged runs marked a French reply wrong for saying "bordereau de
retour" (a return slip) instead of "étiquette" (a label). Both are right, so
each reply's required words now accept their usual synonyms, for every side
alike. No run was played again for it.

## Cost

Writing: $0.076 for the three agents. Judging: $0.87 for 80 runs (20 a side,
and 20 more for the fixed engine). All on `claude-haiku-5-5`.

The sides did not think alike here: the Leash program says `thinking: off`,
the other two leave the model's default, which is on. With thinking off for
all, five runs each and every one right ([`compare/fair`](../fair/README.md)):
$0.0056 a run for Leash as it is now, $0.0061 for Python, $0.0086 for
LangGraph.
