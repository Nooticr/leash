# Notes (plain Python: anthropic SDK + standard library)

Files: `run.sh` (entry point), `flow.py` (the workflow). Run state lives in `state/`
(created on first run): `calls/` holds every finished model call, `decisions/` the
manager's answers, `shown/` the memos shown, `journal.jsonl` the step-by-step log
(`./run.sh --show` prints it), `buyer_inbox.txt` what the buyer was told.
To start a fresh run: `rm -rf state status.json`.

Durability: the flow is replayed from the start on every invocation; a model call whose
result is already in `state/calls/<key>.json` (written atomically + fsync right after the
call returns) is not made again. Keys are deterministic (`read-alder.a1`, `memo-d2-r1.a1`...),
so replay follows the same path. A call cut off by `kill -9` was never finished, so it is
made again; a finished one never is. A file lock keeps one run at a time.

## What went wrong while writing, and how I found it

1. First real run failed at step 7: the memo was cut off by `max_tokens` (1500), so the
   later "Suppliers left out" section was missing; three retries failed the same way.
   Found from the real run's status and `--show` journal. Fix: memo limited to 350 words,
   left-out section placed second, higher `max_tokens`, and a cut-off answer
   (`stop_reason == max_tokens`) is now refused with that reason.
2. After decision 1 was sent back, the next memo was cut off at 2500 output tokens even
   though its text was only about 1,500 characters: the model was spending tokens on hidden
   thinking. Found in a real run (journal showed tokens_out = max_tokens each time). Fix:
   `thinking={"type": "disabled"}` on every call (checked with one tiny probe call first).
3. The reviewer was too picky. It failed memos over remarks it admitted were "acceptable",
   and pushed the memo toward odd conditions, so it took 3 rounds and almost failed the
   run. Found by reading the review text in real runs. Fix: the reviewer may fail a memo
   only for listed kinds of problems (wrong fact, a left-out supplier missing, no clear
   winner, the note not answered, text cut off).
4. Answering the note "Why not Fenwick?", the memo said Fenwick's EUR 21,800 was "lower
   than" Eastfield's EUR 21,280, and the review let it through. Found by reading the
   memo. Fix: the facts given to the writer and the reviewer now include, worked out by
   the program, how much more or less each supplier costs than the winner. Checked again
   in the last real run: the memo was right.
5. The reviewer once sent `"passes": "[true]"`. The check refused it and the retry
   worked. Seen in the journal. Left as is, since checking and asking again is what the
   spec wants.
6. The PO's first attempt had a bracket placeholder; the check refused it and the retry
   passed. I added "no square brackets" to the prompt.
7. Bugs found by reading my own code: `hash()` used as a journal key is random per
   process, so the buyer notice would have been logged again on every replay (switched
   to sha1). I had also turned a PO prompt line into a plain string by mistake, so
   `{money(...)}` would have shown up as literal text; fixed before any run used it.
8. A call whose result was saved but whose journal line was lost to a kill would have
   been missing from `--show`. Replay now logs it from the saved file (deduplicated).

## Real runs

4 real runs against the relay, 2 of them complete from a clean state to `done`. Some
runs reused the stored reads, risks and question from the run before. There was also
1 probe (2 tiny calls) to check that thinking could be turned off, and 1 failure-path
test against an unreachable address (no model calls; it gave `failed` with the reason
and what the buyer was told).
Kills tested with `kill -9`: during the quote reads (both before and after calls
finished), during the memo call, and during `--answer` approval (PO call in flight).
Each time the run carried on and no finished call was made again: the last full run
made 17 calls with 17 distinct keys.

Results of the complete runs: Eastfield Goods wins at unit EUR 10.64, total EUR 21,280.00.
Kept: Eastfield, Brightwell (22,264.00), Alder (23,600.00). Left out: Corvo (iso),
Dunmore (lead), Fenwick (warranty, not stated, so an email asks for it), Granite (blocked)
and Hollis (expired).

Judgement calls: Eastfield's "above 1,500 bottles" is recorded as discount_min_units 1500.
A supplier that fails several rules gets the first in the order blocked, iso, lead,
warranty, expired. A question is written only when the warranty is not stated (the one
thing the policy says must be asked for). If the best total were over budget, the run
would fail and say so.
