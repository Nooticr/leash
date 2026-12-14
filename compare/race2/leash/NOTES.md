# Notes: the payment run in Leash

Files: `main.leash` (the program), `run.sh` (the contract: start or go on, `--answer`, `status.json`).

How it is built:
- The model (`claude-haiku-5-5`, `url: ANTHROPIC_BASE_URL`) reads each document (`for ... parallel 3`),
  writes the vendor emails, writes the memo and reviews it. Each result is held by `ensure`s the program
  computes. For example: every number, item, price and IBAN must appear in the document; a vendor of the
  master must be written as listed; emails may contain no number the facts don't give, so no IBAN can get in;
  the memo must name every payee, amount, the total and every unpaid invoice. With no `on fail` of its own,
  each task gets 3 attempts, and each refusal is told back to the model with its reason.
- The policy, amounts, discounts, due dates, conversions and rounding are `fn`s in integer arithmetic,
  in the workflow `compute`. No model is involved there.
- The review loop is `repeat up to 3 until review.pass`. There are at most three controller decisions:
  three `run present(...)`, each of which writes `status.json` "waiting" and then `ask marc`.
- Resuming after a kill, and not paying for a model call twice, come from the Leash journal (`run.jsonl`).
  `run.sh` writes "failed" from the journal (`run.failed` reason, `notify.sent` messages).
- `bin/leash history run.jsonl`, `bin/leash audit . run.jsonl` and `bin/leash status run.jsonl` show what the run did.

## What went wrong while writing, and how I found it

1. `\r` and `\t` are not string escapes in Leash. Found by the compiler (`leash analyze`).
2. To get round that, I used a Python one-liner to put literal control characters in `esc`. That left a
   literal newline inside a `.replace("…", "")`, so every newline was deleted from the JSON memo. Found in a
   real run: the memo in `status.json` had no line breaks. The first fix only removed the CR, and the next
   real run still showed it. I then printed the line with `cat -A` and rewrote it by hand.
3. `after workflow { notify claire "done" }` on `main` also fires when a nested workflow (`compute`) ends.
   Claire was told "done" with `{?}` placeholders at step 1.5. Found by reading the real run's log. Fixed by
   putting the notice in a small nested workflow `tell` at the very end.
4. A controller note asked for a figure the facts did not give (the EUR total held). The reviewer worked
   the figure out itself and failed the memo twice. The third round of the writer was cut at `max_tokens`
   three times, and the run failed. The failure path did work: status "failed", reason given, Claire told.
   Found in a real run. Fixed by having the program compute more figures (EUR value of each unpaid invoice,
   totals held, rejected and later), by telling the reviewer not to compute and to accept "the facts don't
   give it", and by raising `max_tokens`. The next real run answered the same note and passed review first time.
5. One real run read "JURA IMPORTS AG" in capitals. Found by reading the memo of a real run. Fixed with an
   `ensure` that refuses a vendor name written all in capitals, and a line in the goal.
6. `leash run compute` needed the agent's key variable even for a workflow with no model. Found by running
   it. I set dummy values to test the policy logic offline on hand-written extractions.

## Testing

- The policy logic was tested offline: the `compute` workflow was given hand-written correct extractions
  as `--input`, and its decisions, payments and total (EUR 4,920.09) matched my hand calculation.
- Real runs: 4, each from an empty journal. Model calls cost about $0.09 to $0.13 per full run.
  1. To "waiting". Found bugs 2 and 3.
  2. `kill -9` during the reading step (6 of 11 documents done), then resumed: each task had exactly one
     model turn, so nothing was paid twice. Then sent back with a note, back to "waiting". Found bug 2 again.
  3. To "waiting", then sent back with a note asking for a figure not in the facts. The run failed (bug 4).
  4. The full cycle: "waiting", sent back with the same note (answered, review passed), approved, "done".
     Every document, decision, message, payment and the total were right. Running `--answer` again after
     "done" did no harm. `leash audit` said all 53 planned steps were played.
- Not tested for real: the exact contents of the harness's controller notes, and kills in the memo
  and answer phase. Those rest on the same journal resume that was tested.
