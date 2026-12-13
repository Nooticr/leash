# Notes (plain Python + anthropic SDK)

Layout: `run.sh` -> `app.py`. State in `state/` (`calls/<task>.json` is the journal of
finished model calls, `approval.json` is the supervisor's answer, `log.jsonl` is the step log),
messages in `outbox/`, result in `status.json`. `./run.sh --show` prints the run step by step;
`./run.sh --reset` clears state for a fresh run. Decisions, matching, dates, amounts, totals and
incidents are computed in code from the model's extracted ticket fields; the model only reads
tickets and writes the incident report, the replies and the summary, each checked by code
(refused results are asked again with the reason, three attempts, else the run fails and the
support lead is told).

## What went wrong while writing, and how I found it

1. Summary truncated at max_tokens (1200) and refused twice (missing figures/batch); passed on the
   3rd attempt only. Found in real run 1 (log showed `out: 1200`). Fix: any `stop_reason ==
   max_tokens` is now refused as "cut off", larger limits, "under 300 words".
2. Summary model questioned the totals ("do not reconcile") because GBP items had no EUR value in
   the facts I gave it. Found by reading the run-1 summary. Fix: each decision carries its
   `amount_eur`, and the prompt says the totals reconcile.
3. Incident report cut off mid-sentence (max_tokens 900). Found reading run-1 output. Fix: same
   cut-off refusal, higher limit, word limit. Run 3 showed one more cut-off at 1500 (retried and
   accepted); limit raised to 3000.
4. Replies began with "Subject line omitted as instructed." / "Betreff-Zeile wird nicht
   benötigt" / "Objet : ...". Found reading run-1 replies. Fix: prompt says start with the
   greeting; the check strips a leading Subject/Objet/Betreff/Asunto line and refuses meta
   comments. (Run 2 showed refusing the "Objet" line made the French reply lose its order number
   on retry, so the subject line is now stripped rather than refused.)
5. Reply to the no-order ticket invented an example order number "BR-12345"; caught by the
   "names another order" check in run 1 and retried. Prompt now forbids example numbers.

Offline test (`test_decide.py`, no model calls) checked matching/decisions/incidents/approvals
against my hand-worked answers for all 16 tickets and that the extraction validator accepts them,
before the first real run. A run against a dead address (no model calls) checked the failed path.

## Real runs: 3 against the model
- Run 1: fresh; kill -9 at ~9 s (extraction already done -> resumed with no repeated call, went
  to `waiting`), an incomplete `--answer` (refused, still waiting), a good `--answer` killed
  during replies and restarted the same way (only the 3 in-flight unfinished calls were made
  again; finished ones came from the journal) -> `done`.
- Run 2: reran only the writing steps (deleted those journal entries) after fixes, with a kill
  -9 during them, -> `done`.
- Run 3: fresh, end to end, both refunds approved -> `done`, refunds 980.35 EUR, credit 8.39 EUR;
  34 model calls. Re-running `./run.sh` afterwards made no model calls.
State was reset after testing; the folder holds no run.
