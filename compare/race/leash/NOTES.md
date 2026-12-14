# Notes: supplier choice in Leash

Files: `main.leash` (the workflow), `run.sh` (the contract: status.json, --answer,
resume), `./run.sh --show` prints the journal step by step, `leash status` and
`leash audit`.

How it is built: the engine's `read_file` / `find_files` read the data; one
model task per quote (3 in parallel) hands in a typed `Reading` held by ~25
`ensure`s against the email text (name, price as written, per-units, currency
symbol, warranty words, ISO 9001 mention, discount %, threshold, validity date's
day/month/year). Validity "60 days from 4 January" is handed in as date + days
and the end date is computed by the program. Totals (integer cents, rounded),
eligibility (blocked, iso, lead, warranty, expired, in that order), ranking
(total, then lead time) are `fn`s. Question email, risks (3 parallel), memo +
review (`repeat up to 3 until review.pass`), manager `ask` (custom `Decision`
type, answered with `leash answer ... provide --value`), unrolled to three
decisions, then the purchase order with exact-string checks (quantity, unit
price, total, address). Failures: every task has `on fail { retry 2 notify
buyer ... abort }`, main has `on error { notify buyer ... }`; run.sh puts the
reason and the notifications in status.json.

## What went wrong, and how it was found

1. `round` used as an input name of `decide`: refused by the compiler (`round`
   is the repeat's own name inside a `repeat`). Renamed, then dropped (analyzer:
   unused input).
2. run.sh first captured the engine's output with `$(...)`. Killing run.sh
   (real run, kill -9 test) closed the pipe; the engine died on its next write,
   right after a model turn had been recorded, and the resumed run paid that
   memo call again (found by reading the journal: two `agent.turn` for one
   task, `task.attempt_interrupted`). Fix: the engine runs under `setsid` and
   writes to `run.log`; a restarted run.sh waits for a still-running engine
   (pid in `run.jsonl.playing`) instead of starting a second one. Re-tested with
   kill -9 of run.sh and of its process group: no model call made twice.
3. When the engine itself was killed while run.sh lived, run.sh wrote
   `failed` (found in a real run). Now run.sh resumes the engine (up to 3 times)
   when it exits on a signal.
4. A resumed run with `ANTHROPIC_BASE_URL` unset did not refuse: the engine fell
   back to api.anthropic.com (401 with the dummy key) and the run ended failed
   for good (found in a real run, my own shell forgot the variable). A fresh
   start does refuse. Fix: run.sh refuses to touch the run when the variable is
   unset and says so in status.json.
5. `--answer` given again after a kill could have answered the *next* question
   with the old answer; and a plain hash-dedupe would swallow a manager who
   sends the same note twice (found by reading my own script). `.answer` now
   records the answer, the question it went to, and whether that call ended.
6. One risk note refused because the number check did not see "€11.80" in the
   quote (the € glued to the number); found in the journal of a real run
   (the retry passed). The `numbers` fn now strips € $ £; checked on a sample
   with a model-free program.
7. Failure path (no quote files) and missing-variable path tested in a
   throw-away copy with no model calls.

## Real runs (with the model): 3

- Run 1: played to waiting, rejected with a note (killed mid-run, resumed),
  memo answered the note, approved (killed, resumed): done, all values right.
- Run 2: engine killed while reading quotes, resumed, waiting; the approve was
  played without the base URL (item 4) and failed.
- Run 3: played and approved: done, all values right (one refused attempt,
  item 6).
The fix of item 6 came after run 3 and was not played with the model again.
