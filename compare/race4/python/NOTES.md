# Notes (plain Python: Anthropic SDK + standard library)

Program: `loanrun.py`, started by `./run.sh` (`./run.sh --show` prints the step-by-step log).
Every side effect is journaled under `state/` before it is used: model calls are cached by a hash
of the full request (so a finished call is never paid twice), registry answers and credit reports
are stored, reports are bought with a fixed `Idempotency-Key` per run and company, answers from
`--answer` are stored before the run goes on. A restart replays the journal. Messages to the head
of lending, requests, letters and the committee report are also written to `outbox/`.

## What went wrong while writing, and how it was found

1. `temperature` is not accepted by `messages.create` in SDK 2.20 -> first real run failed at the
   first model call (status `failed`, head of lending told, as designed). Found by the real run; removed.
2. Request emails told applicants they could "give the number" for a missing document (the model
   generalised my "attach the document, or give the number"). Found by reading the first requests;
   the prompt now asks only for what is missing.
3. Letters copied English facts into non-English letters ("60 months", English purpose in the
   Italian letter) and one decline (underwriter) gave no reason. Found by reading test-run letters;
   the facts are now given in the letter's number format, the purpose is to be translated, and the
   reason must be stated.
4. A letter contained a "[Data]" placeholder. Found by reading; the letter is now dated (run date)
   and a placeholder is a refusal reason (the model is asked again).
5. Kill test: with kills every 0.3-4 s the letter phase never finished (calls take 5-10 s, an
   unfinished call cannot be cached). Not a bug; with longer intervals it finished, and the log
   showed no model call made twice and the reports bought once (contiguous report ids).
6. Judgement call, not a found bug: the `dscr` of a counteroffer is the DSCR of the amount asked
   (the one the decision was made on); the counteroffer's own amount and payment are given.
   An earlier version gave the counteroffer's DSCR.

## Tests

- Offline: statement parsing for all 13 statements (row counts checked against the files), number
  formats, payment formula (matches the 1856.87 and 6097.61 of TASK.md).
- Real run 1 (copy of the folder): replies = tax return sent (A03), corrected SIREN (A06),
  withdrawal (A10); underwriter approve A02/A05, decline A04. Output matched the examples in
  TASK.md (A01 NOCF 6448.36 / DSCR 2.34; A02 6097.61 / 2.65).
- Real run 2 (copy, fresh run id): the same, with `kill -9` at random moments (about 50 starts),
  restarting with the same command; same result as run 1, no duplicate model call, 9 reports
  bought once.
- Real run 3 (copy): reply without the document (-> incomplete), withdrawal, a statement sent under
  another file name (-> read, declined inconsistent_revenue), replies and underwriter decisions given
  in two partial answers.
- Bureau 503 and model 529/500 were met and waited out during these runs.

Real runs: 3 end-to-end workflows (plus the first failed start and one replay after a change),
about 60 `./run.sh` invocations in total counting the kill-test restarts. Test copies, state and
outbox were deleted afterwards; `data/` is untouched.
