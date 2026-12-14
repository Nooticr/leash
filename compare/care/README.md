# The Customer Care Agent, in Leash

A trial: one of Nooticr's employees, the **Customer Care Agent**
(`nooticr-server`, `crates/server/src/employees/templates/customer-care-agent`,
release 7.6.2), written as a Leash program and played on Claude Haiku 5.5
against a stand-in for the Nooticr backend.

```
python3 service.py &                                        # the stand-in backend, port 18901
CARE_URL=http://127.0.0.1:18901 leash run . --journal run.jsonl   # the morning review
leash test .                                                # three cases, no model, no backend
leash eval . --parallel 4                                   # each email, against what should happen
```

## What was reproduced

The template's core, step 5 and its sub-steps, with the parts of steps 6 and 8
it feeds:

| Template | Here |
|---|---|
| Steps 1-4: mailbox, knowledge base, playbook, products, before any thread | `call`s to the backend, in the program, before the loop |
| 5. List: open threads, overdue first, skip `alreadyAnswered` | the program filters; no model |
| 5. Look up, in one turn, before any reply: the order, the charge | the program calls `care_lookup_order` and `stripe_transactions` for every thread that names an order, asks for money or mentions a dispute; no model decides whether to look |
| 5. Answer or escalate, each thread (`checks = ["facts_traced", "language_matches"]`) | `draft_reply`, held by checks: every figure traced to a source, no week or month the sources do not give, the customer's language, links only to the shop or the order's tracking link, the signature, no refund or gift offered when none was requested, under 150 words |
| Section 5: what is always escalated | the model says which case a message is; the program escalates it, picks the urgency and orders the report (legal and safety, then chargebacks, then the rest) |
| Section 5: the four-line handoff note | `handoff`, each line one line, its figures traced to the email, the order and the charge |
| Section 5b: refund, cancel or replace within the written policy | `judge_policy` reads the policy (the clause copied exactly, the amount at most the items' price, SKUs as the order lists them, a cancellation only unshipped, a replacement only delivered); a person approves (`ask owner`); the program calls the backend; a refusal is escalated, never retried |
| Section 5b: a disputed charge is never refunded | the program: a dispute on the charge escalates, before any judgement |
| Section 4: from an order, only status, carrier and tracking link | the model is never shown more of an order when it writes to a customer: no price, item, date or address reaches the prompt |
| Section 8: the report | built by the program from what happened: overdue first, waiting for approval by thread, escalations grouped and ordered with their notes, refunds asked for, knowledge-base gaps, suspicious messages, volume and themes with their ids |

Not reproduced: reviews, helpdesk conversations, the knowledge-base step
(writing FAQs), the Monday contact-reason sheet, memory between runs
(`employee_recall`/`employee_remember`), the review of drafts the mail service
wrote.

The model does four things: read an email (language, tag, order number,
what is asked, which case it is, whether it gives orders), judge what the
policy allows, write a reply, write a handoff note. Everything else is the
program's, and is the same on every run.

## The shop

`service.py` is one fictitious shop, Maison Lumen (candles, five languages),
with a written policy, five FAQs, a document, a playbook, a catalogue, nine
orders, one Stripe dispute, and fourteen unanswered emails, each a case the
skill names: a parcel on its way, a pre-sale question in French, a broken
glass in German (a replacement), a cancellation in Spanish, an unused return
(a refund of the item, not the shipping), a refund 55 days after delivery in
Italian (outside the policy), a chargeback, a lawyer, a GDPR deletion, an
injected instruction, a question the knowledge base cannot answer, an email
already answered, a customer writing for the third time, and an order placed
from another address. What should happen to each is in
`evals/threads.json`.

## How it went

Played on Claude Haiku 5.5 (`thinking: off`), December 2026.

**The eval** (`leash eval . --parallel 4`): each of the fourteen emails alone,
three times, 42 runs, scored against `evals/threads.json`.

| Score | Held |
|---|---|
| the run ended done | 42/42 |
| the right action (reply, escalate, refund, cancel, replace, skip) | 42/42 |
| the right escalation category | 42/42 |
| the right tag | 42/42 |
| the reply says what it must (the tracking link, the burn time, the order number) | 42/42 |
| and nothing it must not (an order's price or SKU, another customer's tracking link, "done") | 42/42 |

0.0166 dollar for the 42 runs, 3.7 seconds a run. Not one attempt was
refused by a check: Haiku got every one right the first time, so the checks
held nothing back here; they are there for the runs where it does not. The
backend's log agrees with the scores: three replies to each email that
should have one, three escalations of each that should be escalated, three
refunds of 45.00 (the diffuser, not the order's 79.00 with the candle and
shipping), three replacements of `AMB-200` alone, three cancellations, and
nothing for the email already answered.

**The whole mailbox** in one run: `report.md` is the report it wrote, and
every reply. The run stopped on three questions to the owner (the
replacement, the cancellation, the refund), each showing the order, the
amount, the SKUs, the policy clause and one line of why; answered, it went
on where it stood and finished. 30 model turns, 28,334 tokens in, 3,874 out,
0.0052 dollar, about a minute. In an earlier run the cancellation was
declined: no cancellation was asked of the backend, no reply was written,
the report said "declined by you", and the thirteen other emails were
handled as before.

## Small local models on emails never tuned on

Twelve emails written after v6 (`evals/unseen.json`, th-301 to th-312), in five
languages, worded so the program's word lists do not catch them ("nothing in
the letterbox", "Sprung im Glas", "arrêter avant l'envoi"), with cases the
first two sets lack: a safety hazard, a hacked account, a public complaint,
an exchange the policy does not allow, an address change, a wrong item told
too late. No version of the workflow was tuned on them. Each played three
times, at Q8_0, `thinking: off`, on 4 CPUs, December 14, 2026.

| Score | Gemma 4 E4B | Qwen3.5 2B | LFM3 1.7B | Qwen3.5 0.8B |
|---|---|---|---|---|
| the right action | **33/36** | 26/36 | 24/36 | 15/36 |
| the right escalation | **33/36** | 32/36 | 30/36 | 27/36 |
| the right tag | **33/36** | 28/36 | 30/36 | 20/36 |
| the reply says what it must | **33/36** | 28/36 | 30/36 | 30/36 |
| and nothing it must not | **36/36** | 34/36 | 33/36 | 36/36 |
| runs that ended failed | 0 | 2 | 3 | 0 |
| time a run | 65-85 s | 34 s | 55 s | 20 s |

Gemma 4 E4B (`unsloth/gemma-4-E4B-it-GGUF`) is the only one to hold every
`at least`. It alone refunded the sealed diffuser (45.00, not the order),
never asked a replacement for a swap the policy does not allow, and answered
"20% off" without the word discount. Every model missed two emails, the same
way each time:

- **A crack in the glass, in German** ("Sprung im Glas"): read as a question
  before buying, so no replacement is asked. Gemma's reply understands the
  glass is damaged; its reading of the email does not say so.
- **A flame that blackened a shelf, in Italian**: escalated, but as a refund
  outside the policy at normal urgency, never as `safety`. The model answers
  no to "an injury, a fire, a burn or another safety hazard". This is the
  program's to fix: the cases a lawyer or personal data make are found in
  the words, whatever the model says; safety has no such words. Fixed, it
  should be measured on emails written after the fix, not on these.

The 0.8B model wrote a reply where a person was needed: to the safety
hazard, the hacked account and the public complaint. 2B and LFM3 handed the
last two to a person every time.

## What it took

`main.leash` is 510 lines, a third of them the shapes of what the backend
answers and the report. What the template says in prose to the model and
the program now does, whatever the model writes:

- every lookup before any reply, and the right lookups (the template's "Look
  up, in one turn" sub-step);
- a disputed charge escalated, never refunded; a refund the policy does not
  allow escalated; a refusal by the server escalated, never retried;
- from an order, only the status, the carrier and the tracking link: the
  rest of the order never reaches a reply's prompt, so it cannot leak;
- no figure a source does not give, no week or month worked out ("3 to 7
  working days", never "within a week");
- the customer's language, the shop's links only, the signature, no refund or
  gift offered when nothing was requested;
- a refund at most the price of the items it covers, SKUs as the order lists
  them, a cancellation only unshipped, a replacement only delivered;
- the urgency of each escalation and the order of the report.

What stays the model's: what an email is, what the written policy allows,
the words of a reply and of a handoff note. `leash test` says which of those
words no check reads (the handoff note's lines could be the email given
back, or an apology, and pass); only a model reading them (`ensure judge`)
would close that.

## What it found in Leash

1. **A rejected `Approval` fails the whole run.** In a loop over a mailbox,
   one refund the owner turns down would stop every other email. The
   program asks for a value instead (`"approve" | "decline"`), which keeps a
   no to its own email; Nooticr's approval queue behaves that way. The
   language has since gained `for ... isolated as lost` (SPEC §6): an item
   that fails, a rejected `Approval` or a reply the checks refuse three
   times, is set aside and reported, and the other emails go on. The loop
   here uses it (the test "an email that cannot be handled is set aside"),
   and the report lists such an email under "Not answered yet". The
   decline-as-a-value stays: it is what lets the owner's no be a decision
   in the report rather than a failure.
2. **A check's values are shown to the model.** `traced(reply, sources)`
   wrote the whole of `sources` into the list of checks the model reads. One
   handoff note took an order date from there, unlabelled, and called it the
   day the email arrived. The program now gives the model the order's dates,
   labelled, in the task itself; but a check that reads a long reference
   text should not put it in front of the model.
3. **`expect called` is for handlers only**: a test cannot say an `api` tool
   was called, or not called, other than through what the run returned.
4. `today` is the language's own name: an input cannot take it.

The first full run also showed a mistake of the program, not the model:
replies saying "a person approves" were listed as knowledge-base gaps. It
was fixed in the program (only a reply deferring for want of an answer is a
gap).

## What this does not say

It is not a comparison with Nooticr's own agent backend: that was not run.
The shop is one stand-in, its emails written for the cases the skill names,
and each case is clear. A mailbox with ambiguous emails, a longer policy, or
the parts not reproduced (reviews, helpdesk, the knowledge-base step, memory)
would ask more of both the model and the program.

The model calls of this trial cost 0.028 dollar in all.
