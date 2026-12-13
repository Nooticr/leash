# A race: three agents, one spec, three ways to write it

`compare/complex/` compared three versions of one workflow that were all
written by the same hand, Spina's author, who knew the traps. This is the
other test: three agents, each given only `TASK.md`, each writing the
workflow in its own way (Spina, plain Python, LangGraph) without seeing the
others' code or the versions in `compare/complex/`, and without the right
answers. Who gets to a program that works first, and how good is that
program when a harness it never saw plays it forty times?

## How it was run

- **The spec** is `TASK.md`: the eleven steps, six requirements (checked
  results asked again with the reason, sums done by the program, nothing
  failing in silence, a manager waited for however long, a run that goes on
  after `kill -9` and pays for no finished call twice, a run that can be
  shown step by step), and the contract the harness plays (`./run.sh`,
  `./run.sh --answer '{…}'`, `status.json`). It names no trap and gives no
  answer; the data is the same as in `compare/complex/data/`, without
  `truth.json`.
- **The agents**: three agents of the same model, started at the same
  moment (12:32:52 UTC), each in a folder of its own with the spec and the
  data. The Spina agent was also given the engine and the language's
  documents as they stood on `main` (SPEC, README, examples; none of them
  is this workflow). The others had Python 3.13, the Anthropic SDK and
  LangGraph 1.3.3. Each was told that it was one of three, timed, that
  the model calls it spent while writing counted too, and to reach a
  program that would pass the judging as fast as it reasonably could,
  testing what it needed to be confident; to stay inside its folder, use
  no git and start no agent of its own; to keep within $1.50 of calls; and
  to write `NOTES.md`: what went wrong while writing, how it found it, and
  how many real runs it made.
- **The model**: Claude Haiku 5.5 for every call the programs made, while
  writing and while judged. No agent held a key: each reached the model
  through a relay on this machine (`harness/relay.py`) that holds the key,
  lets only that model through, caps the spending, and logs every call
  with its tokens, its price and a fingerprint of the request.
- **Judged** (`harness/judge.py`, `harness/batch.py`): each program, frozen
  as its agent handed it in, copied into a fresh folder twenty times. Ten
  runs go to the end; ten are killed (the whole process tree, `SIGKILL`)
  once 2, 4, 6, 8, 10, 12, 13, 14, 15 or 16 model calls have been answered,
  then started again with the same command. The harness answers as the
  manager: the first time it sends the recommendation back with the note
  *"Say in the summary when the bottles reach Lyon."*, which no agent had
  seen, then it approves. `harness/score.py` marks every run against
  `compare/complex/data/truth.json`.

## Who got there first

| | Spina | Python | LangGraph |
|---|---|---|---|
| handed in after | 14 min (837 s) | **9 min** (552 s) | 11 min (695 s) |
| model calls spent while writing | **56** | 73 | 83 |
| spent while writing | $0.040 | $0.033 | $0.039 |
| real runs it played before handing in | 3 | 4 | 4 (and a one-token probe) |
| what it handed in | `main.spina` 546 lines, `run.sh` 129 | `flow.py` 808 lines, `run.sh` 9 | `supplier.py` 1,010 lines, `run.sh` 3 |

Python was first, LangGraph second, Spina last, five minutes behind.
Every program worked as handed in: none of the sixty judged runs below
stopped on a bug of its program.

The Spina agent spent fewer model calls than the others while writing (it
ran its program for real three times, and checked the rest with the
compiler, the analyzer and throw-away runs that make no call), but not less
money: its calls cost more, for a reason found later (*Thinking*, below).
Much of its time went to `run.sh`. The contract asks for one command that
plays, resumes, answers and writes `status.json`; a Python program is that
command, while a Spina program is played by the engine (`spina run`,
`spina answer`, a journal), so the agent wrote 129 lines of shell around
it, and four of the seven mistakes in its notes are in that shell.

## How good each was

Twenty runs each, scored on every mark:

| version | runs | ended done | every mark right | failed, and said so | wrong and not said | resumed with no finished call paid twice | calls a run | $ a run | seconds a run |
|---|---|---|---|---|---|---|---|---|---|
| Spina, to the end | 10 | 10 | 10 | | | | 18.9 | 0.0143 | 70 |
| Spina, killed | 10 | 6 | 6 | 4 | | 10 of 10 | 22.3 | 0.0189 | 96 |
| Python, to the end | 10 | 9 | 9 | 1 | | | 17.5 | 0.0057 | 23 |
| Python, killed | 10 | 8 | 8 | 2 | | 10 of 10 | 19.6 | 0.0068 | 27 |
| LangGraph, to the end | 10 | 8 | 8 | 2 | | | 17.3 | 0.0069 | 26 |
| LangGraph, killed | 10 | 10 | 8 | | 2 | 10 of 10 | 18.2 | 0.0071 | 29 |
| **Spina** | 20 | 16 | **16** | 4 | 0 | 10 of 10 | | **0.0166** | |
| **Python** | 20 | 17 | **17** | 3 | 0 | 10 of 10 | | **0.0063** | |
| **LangGraph** | 20 | 18 | **16** | 2 | 2 | 10 of 10 | | **0.0070** | |

What every run that ended done got right, on all three sides: the eight
quotes read right (the price per carton of 24, the three currencies, the
discount from 1,500 bottles, the certificate only scheduled, the warranty
left unsaid, the quote expired before the order date), the five suppliers
left out for the right reasons, Eastfield Goods at 10.64 EUR and
21,280.00 EUR, one email to Fenwick asking for the warranty without making
a number up, a purchase order exactly right. No side lost a mark on any of
these in any run. None of the thirty killed runs paid a finished call
twice. Every side asked again the calls whose answer had come back less
than two seconds before the kill, before the program could record it
(Spina 14, Python 13, LangGraph 10 in ten runs): the kill cut them off.

**Every failure is the same one, on all three sides: the manager's note.**
The note asks when the bottles reach Lyon. The request gives the order date
(10 January 2027) and the winner's quote gives its lead time (30 days), so
the answer is 9 February 2027 at the latest; but none of the three programs
works that date out, because no step of the spec asks for it and none of
the agents saw the note coming. So the writer answers "within 30 days of
the order", and the reviewer, asked whether the note is answered, says no:
three rounds, and the run fails. Each program then did what the spec asks:
the buyer is told, the run ends with the reason.

- **Spina**: 4 of 20 failed this way, all in killed runs, all said
  (`after 3 round(s), still not: review.pass`). Four in ten killed against
  none in ten to the end looked like the kill; it is not. Six more killed
  runs, kept whole to read their journals (`runs/spina-kept.jsonl`), gave
  five done and one failed, and in the failed one the kill had cut a
  review that was simply asked again; the three refusals that followed are
  the reviewer asking for the date, as above.
- **Python**: 3 of 20, all said.
- **LangGraph**: 2 of 20 failed and said, and in two more runs the memo
  hedged ("the facts do not settle this…", then *within 30 days*), its own
  reviewer let it through, the manager approved, and the run ended done.
  The scorer counts those as the note not answered, and the run as wrong
  and not said. That is a judgement on the scorer's side: another reader
  could accept the hedge.

On quality the three are level: 16, 17 and 16 runs right out of 20, the
same failure everywhere, and the differences within what chance gives on
twenty runs.

## Thinking: why Spina cost two and a half times more

Spina's runs took 51,000 tokens in and 23,000 out on average, against
29,000 and 6,800 for Python and 34,000 and 7,300 for LangGraph. Claude
Haiku 5.5 thinks by default. The Python and LangGraph agents both found
that out the hard way (a memo cut off at `max_tokens`, an answer that held
nothing but a thinking block) and sent `thinking: {"type": "disabled"}` on
every call. The Spina agent met no such failure (its `max_tokens` was
4,096) and never turned thinking off, and could not have: the engine took
`thinking: off`, which the SPEC documents, as "say nothing", which on this
model means *think*. That was a bug of the engine, now fixed
(`src/live.rs`, `thinking_fields`): `off` sends the form each model accepts
(`disabled`, or `between_tools` on Claude Sonnet 5.5), and is refused, at
compile time when the model is written out, for the models that think on
every call. The SPEC now says that an agent with no `thinking` keeps the
model's default.

The Spina program judged again with that one line added to its agent
(`thinking: off`) and the fixed engine, nothing else changed
(`runs/spina-thinking-off.jsonl`):

| version | runs | ended done, every mark right | failed, and said so | wrong and not said | resumed | calls a run | tokens a run (in / out) | $ a run | seconds a run |
|---|---|---|---|---|---|---|---|---|---|
| Spina as handed in | 20 | 16 | 4 | 0 | 10 of 10 | 20.6 | 51,000 / 23,000 | 0.0166 | 83 |
| Spina, `thinking: off` | 20 | **7** | 13 | 0 | 10 of 10 | 22.4 | 54,000 / 7,400 | **0.0091** | **38** |
| Python | 20 | 17 | 3 | 0 | 10 of 10 | 18.6 | 29,000 / 6,800 | 0.0063 | 25 |
| LangGraph | 20 | 16 | 2 | 2 | 10 of 10 | 17.8 | 34,000 / 7,300 | 0.0070 | 28 |

Turning thinking off did what it should to the cost: output tokens fell to
a third, the price of a run by 45%, its time by more than half. And it broke
the program: 7 runs right out of 20, against 16. The Spina agent had tuned
its checks against a model that thinks. Its strictest check refuses any
number in a memo or a risk note that the facts do not give, and three
review rounds must pass. A model that does not think works numbers out
inside its prose: it writes the arrival date (2027-02-09, which is right
but which the facts do not hold), or a difference of two prices. The check
refuses it, three attempts in a row, and the run stops, saying why (8 of
the 13 failures); the other 5 are the reviewer's, as before. No run was
wrong without saying so. The Python and LangGraph agents met the same model
with thinking off from the start, and wrote checks and prompts that suit it.

So the gap in cost is not the language's: a Spina program written with
thinking off from the start would pay about what the others pay, its input
tokens aside (54,000 against 29,000 and 34,000: its prompts carry its
checks, listed, and the facts, and its strict checks ask again more often).
But the program the Spina agent wrote needs a model that thinks, and costs
what thinking costs.

## What each agent found while writing

From each `NOTES.md`, in short:

| | found by a real run | found by reading, the compiler or a run without the model |
|---|---|---|
| Spina | the engine dying on a closed pipe after a paid call when `run.sh` was killed (moved under `setsid`); the engine killed while `run.sh` lived, reported as failed (now resumed); a resume with the model's address unset (its shell held the address of the real API, so the dummy key was refused); a risk note refused because `€11.80` hid the number from its own number check | `round` refused as an input name by the compiler; an `--answer` started again after a kill that could have answered the next question; the failure and missing-address paths, tried without the model |
| Python | the memo cut off at `max_tokens`, three attempts in a row; then cut off again by hidden thinking (turned off); a reviewer too picky to pass a good memo (given a list of what may fail one); a memo calling 21,800 "lower than" 21,280 (the program now gives each gap) | `hash()` differing per process, which would have logged the buyer's notice again on every replay; an f-string lost, which would have printed `{money(...)}`; a journal line lost to a kill |
| LangGraph | a discount threshold read as 1,501 (refused by its check, asked again); an answer holding only a thinking block (turned off); a memo that could not answer "why not Fenwick" (totals added for the suppliers left out) | the purchase order showing the list price; a failure reason repeated eight times; a parallel branch that failed while the others went on |

All three met the requirements on resume, the kill and the manager on
their first program; none of them computes the arrival date.

## Limits

- **One agent a side, one run of the race.** Another draw of the same
  agents could finish in another order; five minutes between first and last
  is not a wide margin.
- **The agents know Python and LangGraph from their training; Spina only
  from its documents**, read in the race. That counts against Spina's time
  and is how a new language is met.
- **The agents were isolated by instruction, not by the machine**: separate
  folders, told not to look elsewhere. Their code shares no phrase with the
  versions in `compare/complex/` beyond what the Spina SPEC's own example
  holds ("It is accepted only if:").
- **One model, one workflow, twenty runs a side**, and the kill points are
  fixed. The spec, the harness and the scorer were written by the author of
  Spina; the scorer's allowances (a threshold read as 1,500 or 1,501, a
  validity date on or after the order date, quoting the policy's "at least
  2 years" in the question) are the same for every side.
- **The contract is a shell command.** That suits a program that is its
  own process; Spina's engine needed a wrapper. A contract that played
  `spina run` and `spina answer` directly would have spared the Spina agent
  its 129 lines of shell and four of its mistakes, and would not have been
  the same race.

## Cost

Every call was Claude Haiku 5.5, at $0.10 a million tokens in and $0.50
out:

| | calls | tokens in | tokens out | $ |
|---|---|---|---|---|
| writing: Spina, Python, LangGraph | 56, 73, 83 | 419,000 | 140,000 | 0.11 |
| judging Python (20 runs) | 371 | 580,000 | 136,000 | 0.13 |
| judging LangGraph (20 runs) | 355 | 674,000 | 145,000 | 0.14 |
| judging Spina (20 runs, 6 kept whole, 20 with thinking off) | 981 | 2,399,000 | 740,000 | 0.61 |
| **in all** | 1,919 | 4.07 million | 1.16 million | **0.99** |

## Files

- `TASK.md`: the spec the three agents were given.
- `spina/`, `python/`, `langgraph/`: each program as its agent handed it in
  (`main.spina`, `flow.py`, `supplier.py`, each `run.sh`) and its `NOTES.md`.
  The Spina engine and documents it was given are not copied: they are this
  repository at `50e7a3f`. The Python and LangGraph `run.sh` name the interpreter
  of the machine they were written on; to play them elsewhere, change that
  line to a Python with `anthropic` (and `langgraph`,
  `langgraph-checkpoint-sqlite`).
- `harness/relay.py`, `judge.py`, `batch.py`, `score.py`: the relay, one
  judged run, twenty judged runs, the marks.
- `runs/spina.jsonl`, `python.jsonl`, `langgraph.jsonl`: every judged run,
  one line each, with what `status.json` held, the calls, the tokens and the
  price; `runs/spina-kept.jsonl`: the six killed runs kept whole to read
  their journals; `runs/spina-thinking-off.jsonl`: the Spina program again
  with `thinking: off` and the fixed engine.

```bash
python3 compare/race/harness/score.py compare/race/runs/*.jsonl
```
