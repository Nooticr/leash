# Notes

The program is `main.spina` (the workflow) and `run.sh` (the wrapper for the contract).

- The model reads each ticket in `read_ticket`, three at a time. It writes the 15 replies
  (`write_reply`, also three at a time) and the incident report (`incident_report`).
  Every result is held to `ensure` checks: the address is in the ticket, the order number
  is in the ticket, the received date matches the one `date_in` finds, the reply names its
  order and the amount, names no other order, and ends with the signature. A refused result
  is asked again with the reason, three attempts at most, then the lead is notified and the
  run fails.
- Finding the order, dates, the warranty, return and damage windows, amounts, EUR
  conversion, decisions, approvals, incidents, totals and the summary are all plain `fn`s
  in the program. The summary is computed, not written by a model.
- The supervisor is an `ask supervisor -> verdicts: SupervisorAnswer` that the person
  answers with `provide`. Before the ask, the run writes `status.json` (`waiting`) itself.
  `./run.sh --answer JSON` records the answer with `spina answer <journal> <ask> provide`,
  then resumes the run. The journal is `.run/run.jsonl`, the log is `.run/log`, and
  `bin/spina status/audit . .run/run.jsonl` shows the run step by step.
- When the run fails, `run.sh` writes `status.json` (`failed`). It takes the reason from the
  journal's `run.failed` event and what the lead was told from its `notify.sent` events.

## What went wrong while writing, and how I found it

1. **Block lambdas.** I wrote `map((i, p) => { let r = …; Case {…} })` and the compiler
   refused it (syntax error at the `let`). I moved those bodies into named `fn`s.
2. **`.first`, `.last` and `.sum` are not optional types.** I wrote `?? default` after
   them; the compiler refused it and the docs say to use `.or(default)`. The compiler also
   refused `?.` on a value that cannot be none, and `??` on a `Text?` that an `if != none`
   had already narrowed.
3. **`date_in` misses "15 de mayo de 2027"** (the Spanish .docx). I found this with a probe
   program that has no model. So the received-date check only applies when `date_in` finds
   a date, and otherwise the model's date is taken.
4. **A symlinked `data/` was not seen by `files()`.** In the probe, links are refused. I
   copied the data for the probe instead. The real program reads `data/` in place.
5. **A kill test was blocked.** I first tried it with `pkill -f`, and the sandbox blocked
   that because it matches processes by pattern. I redid it by killing only my own PIDs.
6. **Failure path.** I checked it on a fork of the waiting run (`spina fork`, no model
   calls) by answering without one of the files. It gives `failed` with the reason and the
   lead's message in `status.json`. It worked the first time.

Apart from the compiler errors above, nothing was wrong in the logic. On both real runs all
16 tickets were read the way I had worked them out by hand from the policy. The orders,
actions, rules and amounts matched, the 2 approvals were right (04 for 349.00 EUR, 09 for
389.00 GBP = 456.69 EUR), and the KT-200/L2304 incident had orders BR-10231, BR-10244 and
BR-10257. Both runs gave identical readings.

## Real runs: 2

1. A full run. It read the tickets and waited for 2 approvals, with `status.json` correct.
   I then answered approve 04 and deny 09, and it finished `done`: refunds 523.66 EUR,
   store credit 465.08 EUR, 15 replies in the right languages. There were 32 model calls,
   and no attempt was refused.
2. A kill test. It read the tickets and waited. I answered approve both, then killed it
   with `kill -9` partway through the replies, then ran `./run.sh` again. It finished
   `done`: refunds 980.35 EUR, store credit 8.39 EUR. There were 32 model turns in all,
   with no turn asked twice (three interrupted attempts had not got their answer yet).
   `spina audit`: 56 of 56 steps played. Running `./run.sh` on the finished run leaves it
   `done`.

Afterwards I removed the run state (`.run/`, `status.json`), so the folder starts fresh.
