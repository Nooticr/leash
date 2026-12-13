# Notes

Program: `app.py` (LangGraph `StateGraph` + `SqliteSaver` checkpointer in `state/checkpoints.sqlite`,
`interrupt()` for the supervisor, `Send` fan-out with `max_concurrency: 3` for reading tickets and
writing replies), started by `./run.sh`. Model calls go through the Anthropic SDK; every finished call
is journalled in `state/calls.sqlite` (keyed by a hash of the request) the moment it returns, so a run
killed between the call and LangGraph's checkpoint write does not pay for it again.
Order matching, dates, windows, amounts, conversions, decisions, approvals and incidents are plain Python.
Every model result is checked (ticket fields against the ticket text: address, order number, stated
received date, attachment; replies: order named, amount, no other order, language, no placeholders;
report/summary: required figures) and asked again with the reason, at most three attempts; then the run
fails, tells the support lead (`state/outbox.jsonl`) and writes `status.json` `failed`.
`./run.sh --history` shows the event log and the LangGraph checkpoints step by step.
`tests/fake_main.py` runs the same program with a fake model (no cost).

## What went wrong while writing

1. `messages.create()` in anthropic 2.20 has no `temperature` parameter: found by a run with a dead
   `ANTHROPIC_BASE_URL` (meant to test the failure path); the failure path itself worked and reported it.
   Removed the parameter. Also narrowed the "model could not be reached" catch to `anthropic.APIError`
   so a programming error is not mislabelled.
2. The incident report was cut off at `max_tokens` (1200) in the first real run: found by reading the
   output. Raised to 2000 and a result with `stop_reason == "max_tokens"` is now refused and asked again
   shorter.
3. The wrong-item reply (French) said the return label was "attached to this message" instead of coming
   with the right item: found by reading the replies of the first real run. Made the brief explicit.
4. The model put an example order number (`BR-12345`) in the no-order reply: caught by the reply check
   in the second real run and corrected on the second attempt (the check worked as intended).
5. Added deterministic cross-checks after the first real run (no failure seen, but to make reading
   robust across runs): received date must match the date stated in the header / chat start / stamp,
   `has_photo` true only if the ticket mentions an attachment.
6. Test-harness only: first kill -9 loop killed too early (before startup finished) and the bill log
   truncated requests so `uniq` reported false duplicates; fixed by hashing full requests.

## Testing

- Fake-model runs: full flow, refusal/retry path (first answer wrong on purpose), waiting/answer,
  bad answer, ~10 random `kill -9` restarts: same result, no request billed twice (49 = 49 unique).
- Failure path with an unreachable model address: `failed` status, lead told, restart keeps `failed`.
- Real runs: **2** full runs (plus one single-call probe of one ticket extraction before the first).
  Run 1: approve 04 / deny 09 -> refunds 523.66 EUR, store credit 465.08 EUR, all 16 tickets as I
  computed them by hand. Run 2: two `kill -9` (during ticket reading and after the answer), deny 04 /
  approve 09 -> refunds 631.35 EUR, store credit 357.39 EUR; 34 calls paid (33 + 1 refused reply),
  no call paid twice, 3 calls reused from the journal after the kills.
