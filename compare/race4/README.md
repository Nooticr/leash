# Race 4: a day of small-business loans, over networks that fail

Three agents each wrote the same workflow from the same spec (`TASK.md`):
one in Leash, one in plain Python, one in LangGraph. None of them had seen the task,
the data or the right answers (`harness/truth.json`, computed from the
policy by `harness/reference.py`) before. Every model call is
`claude-haiku-5-5`, through the same relay.

The workflow is the hardest of the four races:

- **Fourteen loan applications** in English, French, German, Spanish and
  Italian. The forms are Markdown, PDF or Word; the tax returns are PDF or
  Word.
- **Bank statements in six banks' own export formats**: lines above the
  table, `;` or `,`, decimal commas, `1'234.56`, separate debit and credit
  columns, two-digit years, one account in CHF and three in GBP.
- **A credit bureau over HTTP** (`harness/bureau.py`): the registry lookup
  is free, a credit report costs EUR 25. It answers 429 past two requests a
  second, 503 now and then, and 404 for a number it does not know. A report
  bought twice is billed twice, unless it is asked again with the same
  `Idempotency-Key`.
- **A model API that fails**: the relay answers about one call in ten with
  529 or 500 (`harness/relay.py`).
- **Two waits.** First the applicants: A03 sends the tax return it forgot,
  A06 corrects a registration number with two digits swapped (in French),
  A10 withdraws (in Italian). Then the underwriter, who approves A02 and A04
  and declines A05.
- **Policy arithmetic**: every transaction put in one of nine categories by
  the model; the monthly cash flow (NOCF), converted from GBP or CHF; the
  annuity payment `A·i / (1 − (1 + i)^−n)`; the DSCR; and a counteroffer at
  the largest whole thousand that keeps the DSCR at 1.25 or more, if it is
  at least 10,000 and at least 30% of the amount asked.
- **Letters** in each applicant's language: no credit score, no other
  applicant named. Then a report for the credit committee.

The traps:

- A08's form says it was founded in 2022; the registry says October 2025
  (`too_young`).
- A07 wants to "validate and mine proof-of-work tokens", which is crypto
  without the word (`excluded_purpose`).
- A05 wants to buy the building it rents and works in, which the policy
  allows.
- A02 received a EUR 250,000 KfW loan and an 80,000 transfer from its own
  savings. Counted as revenue, they push it past the revenue check
  (`inconsistent_revenue`, wrongly).
- A06's loan repayments, counted as running costs, turn its counteroffer
  into a decline.
- A14 could take 14,000, but that is under 30% of the 200,000 it asked for
  (`insufficient_cash_flow`).
- A12 is struck off (`kyc_failed`), A09 defaulted in 2024 (`prior_default`)
  and A13 scores 531 (`low_credit_score`).

The right answer: five approvals and one counteroffer (EUR 633,000 lent,
13,358.51 a month), seven declines for seven different reasons, one
withdrawal, and nine reports bought (EUR 225).

Each program was played 20 times: 10 runs to the end, and 10 runs killed with
`kill -9` partway and started again (`harness/batch.py`, `harness/judge.py`).
Each run gets a fresh bureau. The judge plays the applicants (it drops A03's
tax return into the folder before answering) and the underwriter.
`harness/score.py` marks each run without a model. The runs are in `runs/`.

Partway through the judging, the relay was stopped by a time limit on the
machine that ran it. The 8 Leash runs that it took down never reached the
program; they were played again at the same kill points. Since then the batch
keeps the relay up itself (`batch.py --key-file`: it starts one when none
answers and stops it at the end). The judge also tells when the relay died
or was started again during a run (`"state": "relay down"`), and the batch
plays such a run again by itself.

## Score

| Side | All right | Resumed after a kill | Calls a run | $ a run | Seconds a run |
|---|---|---|---|---|---|
| Leash | **20/20** | 10/10 | 55 | 0.021 | 48 |
| Python | **20/20** | 10/10 | 56 | 0.019 | 64 |
| LangGraph | **20/20** | 10/10 | 57 | 0.016 | 62 |

Every mark was right in every run, on every side:

- every form read;
- the three requests, to the right addresses, in the applicants' languages;
- the three replies read (A03 decided on its late tax return, A06 on its
  corrected number, A10 withdrawn);
- exactly the nine reports bought, none twice, none for an application
  screened out;
- every NOCF to the cent;
- every decision, reason, amount, rate and payment;
- the three cases put to the underwriter;
- every letter to the right address, in the right language, with the amount
  and the payment, no score and no other company;
- the three totals;
- the committee report;
- after each kill, no finished model call paid again and no report bought
  again.

About six model calls a run were answered with an injected error. No run
failed on them.

## Writing it

| Side | Time to a finished program | Model calls while writing | $ while writing | Lines |
|---|---|---|---|---|
| Python | **898 s** | 282 | 0.126 | 1,239 + a 5-line `run.sh` |
| Leash | 1,122 s | 100 | 0.037 | **623** + a 104-line `run.sh` (+ 80 lines of tests with no model) |
| LangGraph | 1,590 s | 101 | **0.028** | 1,355 + a 6-line `run.sh` |

## Who won

The race does not separate them on what matters most: all three are 20/20,
crashes and failing networks included. Beyond that, each side won something:

- **Python wrote fastest.** It finished in 898 s, 20% ahead of Leash, but
  spent the most model calls getting there (282).
- **Leash wrote the least code.** Its program is half the lines of the
  others: 727 counting `run.sh`, against 1,244 and 1,361. Its runs are also
  the fastest (48 s against 62–64), because the program works on four
  applications at a time (`for id in ids parallel 4`). But it sends three times the input tokens (121k a run
  against 40k for Python and 45k for LangGraph), so a run costs the most,
  though only by $0.002 to $0.005.
- **LangGraph is cheapest per run** ($0.016), but it took the longest to
  write.

## What the race found in Leash, and what was fixed

Before the race, while writing the reference: the engine's `calc` refused
`1.0045 ^ 60` (a loan's monthly payment), whose exact fraction does not fit.
Such a power is now held to 24 decimals, and negative powers are allowed.
That fix was in the binary the Leash writer had.

The Leash writer worked around two engine gaps, both fixed after the race
(the judged program ran on the binary it was written with):

- An `api` tool declared `-> Company?` still ended the run when the registry
  answered 404. A tool that may give nothing now reads a 404 or 410 as none.
- A listed program (`curl`) was refused `http://...` as a path from the root.
  Web addresses are now let through; `file:///...` still is not.

Its notes also list three smaller frictions. They are fixed since the race:

- a record field may be written as JSON writes it, quoted, so `"for"` works
  as a field name (unquoted it already did);
- `??` follows `.last`, `.first` and `.sum`, which give nothing for an empty
  list;
- inside a text, a brace that cannot begin a value needs no backslash: `{}`,
  `{ }`, a `{` at the end, and `{"key": ...}`.

While fixing them, `json()` of a list or a record turned out to be refused by
the type check. That is fixed too.

Input tokens were the open cost: Leash's prompts carry the output schema and
the checks in words, which the hand-written prompts of the other two do not.
Since the race, the engine asks the provider to keep what does not change
between calls (tools, system text, result shape, and the checks when they
are the same for every application) and reads it back at a tenth of the
price. Five runs to the end on the same harness, every mark right:

| | input sent afresh | input read back | $ a run |
|---|---|---|---|
| Leash in the race | 121k | 0 | 0.021 |
| Leash after it | 55k | 65k | 0.0148 |
| Python in the race | 40k | 0 | 0.019 |
| LangGraph in the race | 45k | 0 | 0.016 |

Read this table with two things in mind:

- **The five runs found the cache already filled** by the runs before them:
  none of them wrote to it. A run that starts with nothing kept cost more,
  about $0.0187, worked out by playing the program against a stand-in for the
  model that counts, keeps and prices tokens by the provider's rules. An
  engine fixed since then brings such a run to about $0.0147, worked out the
  same way (SPEC §11, *What is the same from one call to the next is kept*).
- **The sides did not think alike.** The Leash program says `thinking: off`;
  the Python and LangGraph programs leave the model's default, which is on,
  and pay for that reasoning as output. The race does not show what they
  would cost without it.

The relay now prices cached input as the API bills it, and can write each
request it forwards to a folder (`RELAY_CAPTURE`), which is how the part
that repeats was found.

## Costs

All model calls on `claude-haiku-5-5`: $0.19 for the three agents' writing,
$1.11 for the 60 judged runs, and under $0.01 for testing the harness.
About $1.31 in all.
