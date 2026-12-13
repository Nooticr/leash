# Notes: supplier payment run (Python + LangGraph)

## Layout
- `run.sh`: runs `app.py` with the shared interpreter (override it with `PAYRUN_PYTHON`).
- `app.py`: the whole program. It is a LangGraph `StateGraph` with these nodes:
  load -> read_doc (one `Send` per document, `max_concurrency=3`) -> policy -> emails ->
  write_memo <-> review (3 rounds at most) -> controller (`interrupt()`) -> finish, or back to write_memo
  (3 decisions at most). Any node that fails goes to `fail`, which tells the requester, and
  `status.json` is written as `failed`.
- Persistence is in `state/`:
  - `checkpoints.sqlite`: LangGraph `SqliteSaver`, run with `durability="sync"`.
  - `calls.sqlite`: a journal of model calls, keyed by the sha256 of the exact request. Each response
    is stored before it is used, so a run started again after `kill -9` gets the finished calls back
    from the journal and does not pay for them again.
  - `answers.json`: each controller answer is saved before the graph is resumed.
- `./run.sh --history`: shows what the run did, step by step (checkpoints, a per-node log, the
  message to the requester, and the model calls).
- To start over: `rm -rf state status.json`.
- `test_policy.py`: an offline check of the policy and payment arithmetic on hand-typed documents.
  It makes no model calls.
- The model reads documents, writes the vendor emails, writes the memo and reviews it. The program
  computes every amount, conversion, discount, due date, match and decision. Every model result goes
  through a checker before it is used: the from address and received date must equal the email
  header, the numbers, items, PO and IBAN must appear in the text, emails must not repeat the new
  bank details, the memo must contain every amount, the total and every unpaid invoice, and the
  review must give a verdict for each item. A refused result is asked again with the reason, three
  attempts at most.

## What went wrong while writing, and how I found it
1. **`temperature` is not accepted** by `messages.create` in anthropic SDK 2.20. Found in real run 1:
   every read failed. This also showed the failure path working: status `failed`, requester told.
   Fix: removed the parameter.
2. **The reviewer misread the exchange rates.** It took 117 per 100 as GBP per EUR and failed correct
   amounts three times, so the run failed. Found in real run 2. Fix: the facts now give rates as
   "1 GBP = 1.17 EUR", plus a line showing how each payment was computed. The reviewer is told the
   figures are correct by construction and should check that the memo states them faithfully.
3. **The reply to the controller's note could not say what we asked a vendor**, because the memo
   facts had no email texts. Found by reading the memo in real run 3. Fix: email texts added to the
   facts. A later note about "discount gained" got a weak answer the same way, so the discounts taken
   (amount saved) were added too.
4. **Vendor email for a bank change gave a made-up procedure** (signed letter, phone call). Found by
   reading the email. Fix: the "what is needed" text now only asks the vendor to confirm through its
   usual contact, and says we pay only to the account on file.
5. **The reviewer said "fails" while finding nothing wrong.** It listed correct items as problems,
   then did the same with a per-item checklist, because it gave the verdict before its reasoning.
   Found in real runs 4 and 5 (the run failed after 3 rounds). Fix: the review is now a checklist
   built by the program (each payment, the total, each unpaid invoice, each controller note, plus one
   "nothing contradicted or invented" item). Each item asks for the `finding` first and the `ok`
   verdict after. The program decides pass/fail from the verdicts. After that it passed first time
   on both write-ups.
6. **`--answer` given again after a kill.** If the harness restarts with the same `--answer`, that
   answer could be applied to the next write-up. Found by reasoning about the contract. Fix: answers
   are stored per decision number. An answer is not used for a write-up that was never shown in
   `status.json` if it equals the answer already given to the previous write-up.
7. **`run_id` parsed with a trailing comma** ("PAY-2027-03,"). Found in the offline policy test
   output. Fixed the regex.
8. One run failed because I forgot to export `ANTHROPIC_BASE_URL` and `ANTHROPIC_API_KEY` in my
   shell. The program reported it correctly as a failed run. Not a program bug.

## Testing
- Offline: `test_policy.py` gave the decisions, payments (1,060.00 / 1,536.44 / 2,323.65) and total
  (4,920.09 EUR) that I worked out by hand.
- Kill tests (real):
  - `kill -9` during the parallel reads, then restart: the finished reads were not called again
    (journal rows unchanged, no duplicates), and the run went on to waiting and then done.
  - `kill -9` while the memo was being rewritten after a send-back, then restart with the same
    `--answer` line: the run went on, and the answer was not applied a second time.
- Send-back with a note, then approve: the next memo had an "Answer to your note" section that
  answered it. Final status `done`, with the right decisions, emails and payments.
- Real runs: 8 runs of the workflow (2 of them made no model calls: the `temperature` error and the
  missing environment). Most later runs reused the call journal for the reads and emails. About 75
  model calls in all. A clean full run costs 16 calls (11 reads, 3 emails, 1 memo, 1 review), plus
  about 2 for each send-back.
