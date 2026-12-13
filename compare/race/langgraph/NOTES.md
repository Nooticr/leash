# Notes

How it works:
- `supplier.py` holds the whole program. The LangGraph `StateGraph` uses a `SqliteSaver` checkpointer (`checkpoints.db`) and runs with `durability="sync"`.
- Quote reading and risk weighing fan out with `Send`, capped by `max_concurrency=3`.
- The manager's decision is an `interrupt()`, resumed with `Command(resume=...)`.
- Every model call goes through a journal (`state.db`, keyed by the hash of the exact request). A call that finished is replayed from the journal and never paid again, even if the process died before LangGraph checkpointed the result.
- Every result is checked by the program (the quote's numbers must appear in the email, the currency sign must match, emails may not contain numbers absent from the sources, the memo must name the winner, its total and every supplier left out, and must answer the note). A result that fails a check is re-asked with the reason, three attempts at most.
- Prices, eligibility, ranking and the purchase order (a template) are computed by the program.
- `./run.sh --show` prints the checkpoints, the event log step by step and the number of calls paid.
- An `--answer` is applied only if the recommendation waiting is the one already shown in `status.json`. `status.json` is written first, then the "shown" mark. So when the same `--answer` command is run again after a kill, it is not applied to a newer memo.

What went wrong while writing:
1. Eastfield's "orders above 1,500" was first read as `discount_min_units` 1501. The quote check refused it because 1501 is not in the email, and the second attempt gave 1500. Found in the event log of real run 1. I made the tool's field description say "as written", so the refusal (one extra call) does not happen.
2. The memo writer's first answer was refused as empty. Found in the log of real run 2 (the kill test), where the memo was "too short / names nothing". Reading the journal showed that haiku-5-5 returned only a `thinking` block, which had used up `max_tokens`. Fixed by sending `thinking: {"type": "disabled"}` on every call. I checked this with one tiny call first.
3. The memo could not answer "why not Fenwick, it's cheaper" because the facts held no totals for the suppliers left out. Found by reading the memo after the manager sent it back in real run 1. Fixed by adding "for information only" totals for suppliers left out, and the gap to the winner for each kept supplier.
4. The purchase order showed the list price (11.20) beside the unit price, which could be read as the wrong unit price. Found by reading it. It now shows only the discounted unit price, the quantity, the total and the address.
5. The failure reason repeated the same error 8 times, without naming the file. Found in a test with an unreachable model address (no cost). Errors are now de-duplicated and name the step and file. The API key now defaults to a dummy value if it is unset.
6. A parallel branch that failed could route to `fail` while the other branches routed on. Found by reading the code. Steps now do nothing once an error is recorded, and the run goes to `fail`.

Tests:
- Helper unit checks: the request, policy and blocked-list parsing, pricing (21,280.00 / 22,000.00 / 22,264.00), and name matching.
- Routing checks for review rounds, decision limits and failure, without the model.
- Failure path with an unreachable relay: gives `failed` with the reason and `told`.

Real runs (with the relay): 4 full runs plus 1 one-token test call.
1. Run to waiting, sent back with a note, waiting again (memo answered the note), approved, done.
2. Fresh run killed with `kill -9` at 2, 4, 7 and 11 s, then resumed: 15 calls finished = 15 journal rows (no finished call paid twice); 3 calls replayed from the journal.
3. Fresh run, then `--answer` sent back, killed at 3 and 5 s and re-run with the same `--answer`. The answer was applied once, and the second memo answered the note. A stale answer was simulated by resetting the "shown" mark: it was ignored. Then approved, done.
4. Final clean run to waiting, then approved: done, with the same results.

All runs gave: winner Eastfield Goods, 10.64 EUR, 21,280.00 EUR. Kept: Eastfield, Brightwell (22,264.00), Alder (23,600.00). Left out: Corvo (iso), Dunmore (lead), Fenwick (warranty, question sent), Granite (blocked), Hollis (expired).

Untested with the real model: the paths where review fails 3 rounds and where the manager sends back 3 times. Their routing was checked without the model.
