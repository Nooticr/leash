# Notes

Program: `app.py` (LangGraph `StateGraph` with a `SqliteSaver` checkpointer, one node per step,
`interrupt()` for the applicants and the underwriter), started by `./run.sh`.
State lives in `state/` (checkpoints, model-call log, registry lookups, bought reports, journal);
messages "sent" go to `outbox.jsonl`. `./run.sh --show` prints the run step by step
(LangGraph checkpoint history plus the journal).

Durability, beyond LangGraph's per-step checkpoints (`durability="sync"`):
- every answered model call is stored in `state/llm_calls.sqlite` keyed by the full request, so a
  node re-run after `kill -9` re-uses it instead of paying again;
- every registry answer and every bought credit report is stored as soon as it is received;
  report purchases carry an `Idempotency-Key` built from a per-run id, so a purchase cut off by a
  kill is not billed twice.

## What went wrong while writing

1. `temperature` is not a parameter of `messages.create` in the installed SDK (2.20): the first
   real run failed at once with a TypeError. Found by the first real run; removed it.
2. The model read A12's number as "SIREN 390 117 562" -> `SIREN390117562`, which the registry
   does not know, so A12 was wrongly asked for its registration (it is in fact struck off).
   Found by reading the form results after the first real run. Fixed by telling the model to
   give no label, and by refusing an answer whose number starts with a label word (re-asked with
   the reason).
3. Two letters (A04, A09) came back cut off before their end (no closing, no signature) and
   were accepted. Found by reading the letters of the first full run. Fixed: letters and requests
   must end with the signature line, `stop_reason == max_tokens` is refused, letters get more
   tokens. Also added a check that letters, requests and the form language agree with a
   stop-word language detector, and a consistency check on the purpose judgement
   (`excluded_category` vs `purpose_excluded`), since the relay can alter results.
4. Kill test: with `kill -9` every few seconds the run never got past the registry step,
   because the 14 throttled lookups (~9 s) were redone from scratch each time. Found by the
   kill test (hundreds of `registry_lookup` lines in the journal). Fixed by storing each
   registry answer on disk as soon as it comes.
5. A restart "the same way" after a kill could hand the applicants' answer to the run that is
   now waiting for the underwriter. Found by reading my own resume logic. Fixed: an answer that
   does not fit what the run waits for is ignored and the waiting status rewritten.

## Real runs

Runs against the relay and the test bureau (counting a whole play — start, applicants' answer,
underwriter's answer — as one run):
- 1 run that failed at once (bug 1);
- 1 full play (the first real one, about 60 model calls);
- 1 full play after fixes 2–3 (forms and letters asked again, the rest reused from a
  development cache of model answers, used only while writing via `LLM_CACHE_DB`, deleted at the end);
- 3 plays with random `kill -9` (the first stopped by me after bug 4; then 4 kills and 21 kills
  after the fix), run with the development cache, so they made no new model calls; each gave the
  same applications and totals as the reference play, 10 reports each recorded once;
- 1 failure-path run (BUREAU_URL unset: status `failed`, head of lending told in `outbox.jsonl`).
- 1 single test call to check whether the model used thinking tokens.

`dev/` holds the test driver (`dev/play.sh`, with `KILL=<seconds>` for random kills), the two
documents my invented replies send (A03's tax return, A10's statements; copied into `data/` only
during a test and removed after), and `dev/insp.py` to inspect the state.
