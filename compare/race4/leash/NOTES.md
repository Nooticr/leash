# Notes: writing the loan run in Leash

Files: `main.leash` (the program), `tests.leash` (five tests that play the whole
loop with no model, on the small fixtures in `fixtures/`), `run.sh` (the
harness contract: it starts or resumes `bin/leash run` on `.run/run.jsonl`,
answers the open question with `leash answer … provide`, and writes
`status.json` itself only when the run failed).

How the work is split: the model reads the forms, tax returns and replies,
judges the purpose and categorises each transaction, and writes the requests,
letters and committee report. Each of these results is checked by `ensure`s
and is asked again with the reason, three attempts at most. The program
itself parses the statements (each bank's columns, separators and number
formats), does the registry lookups, buys the reports, computes the dates,
sums, conversions, payments (exact, with the engine's `calc`), DSCR,
counteroffers, decisions and totals, and writes `status.json`.

## What went wrong, and how I found it

1. **A 404 from the registry failed the whole run.** I tried an `api` tool
   for `GET /companies/...` and an optional return type (`Company?`); both
   ended the run on a 404 (found in a small experiment, a real call to the
   test bureau). Fix: the registry is read with `curl` as a listed program
   (`tools cli { allow: [curl] }`), which gives the body and the status code,
   with `--retry` waiting out 429/503 as Retry-After says. Reports stay an
   `api` tool, so the engine sends a stable Idempotency-Key and retries.
2. **A URL with `http://` was refused as a path outside the directory** by the
   cli tool (experiment). Fix: the bureau address is handed to the workflow as
   an input, without its scheme (`run.sh` passes `BUREAU_URL`).
3. **`"for"` cannot be a record field** (compiler): the waiting status is
   written with a field `for_` renamed in the JSON text.
4. **`{` inside strings** (compiler): `%{http_code}` and `contains("{")` had to
   be written `\{`.
5. **`??` after `.last`, `.first`, `.sum`** (compiler): those take `.or(...)`.
6. **Whole records were sent to the model** (seen with `leash explain`): a task
   is given every value its goal and ensures name, so the categorisation task
   was being sent the whole application record and every transaction twice,
   and the letter task the credit score. Fixed by naming only small local
   values in goals and checks.
7. **The "no score in the letter" check refused good German letters**
   (first real run: the run failed at the letters after three attempts, and
   `status.json` said so). `text.numbers` reads "5,40 %" as 540. Replaced by a
   check on whole words that are three digits from 300 to 900.
8. **Four companies came out `kyc_failed`** (first real run, reading the
   letters and then the journal): when curl waited out a 429, the bodies of
   the refused answers came before the real one in its output, so the JSON
   could not be read. Fixed by taking the last object; a test covers it.
9. Minor, from reading the outputs: letter and report minimum lengths were
   too strict for a short scripted text (tests); a request mentioned "the
   correct number" when only a document was missing (real run; goal reworded).
10. Robustness added after reading the contract again: `run.sh` stops a leash
    left behind by a `kill -9` of `run.sh` before taking the run over, and
    starts afresh (with the inputs) when the journal holds no run yet.

## Real runs

Two real runs (with the model and the test bureau):

1. Forms, registry, requests, the applicants' answer, the underwriter's
   answer: then it failed at the letters (item 7), reported as `failed` with
   the reason. It also showed item 8.
2. From the start to `done`, with a `kill -9` in the middle of the second
   phase and a restart: no report bought twice (8 reports, each once), the
   interrupted attempts replayed, `leash audit` says 93 of 93 steps played.
   A01 came out exactly as the example in TASK.md (NOCF 6448.36, DSCR 2.34,
   payment 1856.87) and A02 as the underwriter example (6097.61, DSCR 2.65).

About 37 model turns for run 2 (plus about 25 for run 1), well inside the
budget. In both runs, I added a made-up tax return for A03 (and removed it
afterwards) and invented the replies (A06 gave another number, which the
registry did not know; A10 withdrew).

## Choices where the policy can be read two ways

- NOCF is the signed sum of the operating categories over three months (a
  refund of a cost lowers that cost); converted once and rounded half up.
- "DSCR of 1.25 or more" is tested exactly (4·NOCF ≥ 5·(EDS+P)), as the
  counteroffer rule is written. For a counteroffer, `dscr` is the DSCR of the
  amount asked, the one the decision was made on.
- An applicant who does not reply, or whose reply does not give what was
  asked (no file, a number the registry does not know, a tax return not for
  2026), is declined `incomplete`.
- `registration` is the registry's number when the registry knows the
  company, otherwise the form's number with letters and digits only.
