# Notes

## Layout
- `run.sh` runs `payrun.py` with the shared interpreter. Use `./run.sh --answer '<json>'` to answer the controller and `./run.sh --show` to see the run step by step (from `state/log.jsonl`).
- `state/calls/<hash>.json` holds each finished model call (request and reply). The file is written atomically before the reply is used, and the key is a hash of the whole request. Prompts are built only from the data and from stored replies, so a restarted run takes the same path and reads every finished call from disk.
- `state/answers.json` holds the controller's answers and `state/shown.json` the hash of each write-up shown. A repeated `--answer` therefore cannot be applied to a write-up the controller has not seen. `state/final.json` records how the run ended, and `state/outbox.jsonl` holds what the requester was told.
- The model reads the documents (3 at a time), writes the vendor emails and the write-up, and does the review. Every reply goes through a program check before it is used: JSON shape, the values must appear in the document, plausible dates, no IBAN or BIC in the emails, amounts and invoice numbers present in the write-up. A failed check asks again with the reason, 3 attempts at most. Matching, amounts, discounts, due dates, conversions and decisions are all plain Python using `Decimal`.

## What went wrong while writing
1. **`temperature` was rejected by the SDK.** `Messages.create()` in SDK 2.20 does not take `temperature`. Found on real run 1: every read failed, and the failure path correctly wrote `failed` and the message to the requester. Removed it.
2. **The review was cut off at max_tokens.** Haiku thinks before it answers, so 800 tokens of thinking left no room for the JSON, three times. Found on real run 2 (status `failed`). One probe call showed the thinking blocks. Fixes: much larger `max_tokens` for the review and write-up, and a cut-off reply is now asked again with double the room instead of "answer more briefly".
3. **The amount check could match across table columns.** The first token regex allowed runs of spaces, so `100           12,90` became one number. Found by a unit test of the helper before any real run, then fixed by matching sub-groups of the separators.
4. **The run name took a trailing comma** (`PAY-2027-03,`). Found by printing the loaded data. Fixed the regex.
5. **The write-up called the run "Approved by" before approval.** Found by reading the first write-up. The facts now say "to be approved ... (not yet approved)".
6. **The model worked out an EUR figure itself.** Asked for the Harbor credit note in EUR, it computed EUR 110.40, which was right but came from the model and not the program. Found by reading the decision-2 write-up. The facts now carry EUR figures for every document, discount amounts and due dates, and the prompt says not to compute.
7. **The requester was told "done" again on every rerun after the end.** Found by reading the outbox. Now they are told only once.

## Tests
- Kill test: `kill -9` while the documents were being read (5 of 11 finished), then restarted. Only the 6 missing reads were made, and no call key was made twice (checked in the log).
- Kill test: `kill -9` while the write-up after a send-back was being written. The answer was already stored, and a restart without `--answer` went on to the decision-2 write-up.
- Other cases: invalid `--answer` (exit 2, run still waiting); rerun while waiting (no new calls); send back with a note (the write-up answers it under "Answer to your note"); approve (`done`); rerun after done (same status, no calls).
- Result I checked by hand against the policy:
  - Atelier Brun: EUR 1,060.00
  - Halden: EUR 1,536.44 (2% discount)
  - Harbor: EUR 2,323.65 (1.5% discount, less credit note HS-CN-12)
  - Total: EUR 4,920.09
  - Corvel: held, bank_details_changed
  - Eskola: held, not_matching_order (+4.0% price)
  - Gwent: held, total_does_not_add_up
  - Ivry: later, not_due_yet
  - Jura: held, unknown_vendor
  - Delmas D-0388 and the Atelier reminder: rejected, duplicate
  - 3 emails sent to the vendor master contacts.

## Real runs
13 invocations of `./run.sh` in all, 9 of which made model calls, plus 1 direct probe call to see the content blocks. One run that sends back three times and fails was not played for real; I checked that path by reading the code.
`state/` and `status.json` were removed at the end, so the folder starts a fresh run.
