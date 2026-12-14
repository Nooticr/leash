# One complex workflow, written three ways

`DESIGN.md` says what was built and why: choosing a supplier from eight
email quotes, with a purchasing policy, rates, a blocked list, a question
to a supplier, risks weighed side by side, a recommendation reviewed in a
loop, a manager who sends it back once with a note, and a purchase order.
About twenty model calls a run, a person in the middle, and a run that can
be killed anywhere. `data/truth.json` holds the right answers; the traps are
a price per carton of 24, three currencies, a discount that decides the
winner, a certificate only scheduled, a warranty left unsaid, a quote
expired before the order date, and the cheapest supplier on the blocked
list.

| Version | Where | What it is written with |
|---|---|---|
| Leash | `leash/main.leash` | the language as it is; three tests |
| Python | `python/main.py`, `python/work.py` | the Anthropic SDK and the standard library |
| LangGraph | `langgraph/main.py`, `python/work.py` | LangGraph 1.3.3: `StateGraph`, `Send`, a SQLite checkpointer, `interrupt()` |

The Python and LangGraph versions share `work.py`: the same calls, the same
prompts and the same checks, word for word those of the Leash program, and
the helper that asks, checks and asks again with the reasons. Only the
orchestration differs between them.

## Played

Each version ten times to the end and ten times killed (`SIGKILL` once 2,
4, 6, 8, 10, 12, 13, 14, 15 or 16 model steps had finished: during the
reads, at the question and the risks, in the review loop, after the
manager's first answer), then started again with the same command, on
Claude Haiku 5.5. The manager is the harness: the first recommendation
goes back with "Say in the summary when the bottles reach Lyon.", the next
is approved. Marked by `harness/score.py`, with no model. Every run is in
`runs/`.

| Version | Runs | Ended done | Read | Policy | Winner | Question | Memo | Note | Order | Resumed | Wrong, and said so | Calls | Tokens in / out | $ a run | Seconds |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Leash, to the end | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | | 0 of 0 | 18.4 | 31,893 / 17,186 | 0.0118 | 66 |
| Leash, killed | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 0 of 0 | 20.2 | 36,998 / 20,906 | 0.0142 | 84 |
| Python, to the end | 10 | 8 | 8 | 8 | 8 | 8 | 8 | 8 | 8 | | 2 of 2 | 18.9 | 26,228 / 14,690 | 0.0100 | 60 |
| Python, killed | 10 | 9 | 9 | 9 | 9 | 9 | 9 | 9 | 9 | 10 | 1 of 1 | 18.8 | 25,102 / 14,533 | 0.0098 | 60 |
| LangGraph, to the end | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | | 0 of 0 | 18.9 | 25,193 / 14,390 | 0.0097 | 57 |
| LangGraph, killed | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 10 | 0 of 0 | 18.7 | 24,690 / 14,595 | 0.0098 | 60 |

- **Every run that ended done was right on every mark**, on the three
  sides: the eight quotes read right, the five suppliers left out each for
  its reason, Eastfield Goods at 21,280.00 EUR, Fenwick asked about its
  warranty with none made up, a memo that answers the note, an order with
  the right figures.
- **Every run that did not end done said so** and told the buyer. The three
  are Python's: twice a memo that kept writing a figure the quotes do not
  give, three attempts running; once a review that never passed. LangGraph
  makes the same calls through the same `work.py` and had none in twenty:
  this is chance between two runs of the same calls, not the orchestration.
- **No killed run paid twice for a finished step**, on any side (after the
  LangGraph mistake below was fixed). A call in flight when the process
  was killed is paid again on all three.
- **Leash costs more**: 20 to 50% more input tokens and 17 to 44% more
  output than the other two (the higher figures on the killed runs), about
  $0.002 to $0.004 a run, and it is 10 to 40% slower.
  The input is the known overhead (the engine says each value by its name
  besides the goal); the output was not looked into.

## Written

| | Leash | Python | LangGraph |
|---|---|---|---|
| Lines of code (no blank, comment or test line) | 177 | 355 | 400 |
| of which only for the requirements (checks asked again with reasons, failures told, the wait for the manager, the store of finished steps, the record of the run) | 8 | 97 | 100 |
| Tests that play the whole run with no model | 3 | 0 | 0 |

The Leash lines are long (the prompts are written inline), and its 177
hold everything: the six requirements cost its `on fail`, `on error`,
`access` and `use roles` lines. In the other two they are the helper that
asks and checks (58 lines, shared), the store of finished steps and the
answers read back (Python), the checkpointer, the reading of interrupts and
the status (LangGraph). LangGraph spares the store; it does not spare the
checks, which a `RetryPolicy` cannot do: it runs a node again on an
exception, and cannot tell the model why its answer was refused.

## What went wrong while writing, and where it was found

| Version | Mistake | Found by | Loud or silent |
|---|---|---|---|
| all three | The reviewer was shown the ranking without each supplier's facts: it took Eastfield for a quote with no warranty and refused a right memo three times. Then it was not shown the request, and refused the budget and the address as "unsupported" | a run (Leash first, then Python) | loud: the run failed and said why |
| Leash | A `repeat` cannot hold another, and a round cannot read what the one before it was answered: the review loop became a workflow of its own, and the manager's three answers are written out as three asks | the compiler | loud |
| Leash | A test gives a task one script for every item of a loop and every time it is played (`then` is the next attempt, not the next call), and a tool one answer for every call: each test plays one quote, and the memo written after the note cannot differ from the first in a test | `leash test` | loud |
| Leash | The risks' points would pass "I'm sorry, I can't help with that." | `leash test`, holes report; left open | said, not closed |
| Python | The API refuses `minimum` in a JSON schema (Leash drops it before sending) | a run | loud: failed at the first call |
| LangGraph | With `max_concurrency=3`, the writes of a finished read wait behind the reads still running, and a run killed during the reads lost every read it had finished: five of five made again, seven of seven kept without it. The run ended right and said nothing; only the count of calls shows it. Fixed with a semaphore in the nodes | a kill test | **silent** |

The LangGraph one is the only mistake of the six that a run would not have
shown: the answer was right, the money spent twice. It was read from
LangGraph 1.3.3 and langgraph-checkpoint-sqlite 3.2.0 on this machine, and
reproduced once with and once without `max_concurrency`; the cause given
(the writes are handed to the executor that limit throttles) is a reading
of its source, not a confirmed report.

## What this shows, and what it does not

The question was whether the language matters more as a workflow grows.
On this one, it did not make the result more right: careful Python and
LangGraph with the same checks were right whenever they ended, and said so
when they did not, as Leash was. What changed is where the work went. In
Leash the requirements were eight lines and the mistakes came out at
compile and test time; in Python and LangGraph they were a hundred lines
each, and one of their mistakes (LangGraph's) came out only because a kill
test counted the calls. Leash paid for that in tokens and time.

It does not show more than that:

- one workflow, one model, ten runs a cell; differences of one or two runs
  in ten are within chance (Python and LangGraph, the same calls, differ by
  three);
- the author wrote the three versions, knew the traps, and wrote the
  checks once for Leash and copied them: the Python and LangGraph versions
  had the benefit of a design already found. A developer writing the
  Python from nothing would not have had the checks;
- what LangGraph does that this workflow did not need (streaming to a
  user, conversations, time travel, its tracing and hosting) is not
  measured.

```bash
python3 compare/complex/harness/play.py leash                 # one run, to the end
python3 compare/complex/harness/play.py langgraph --kill-at 5 --python <venv with langgraph>/bin/python
python3 compare/complex/harness/batch.py python compare/complex/runs/python.jsonl --python <venv>/bin/python
python3 compare/complex/harness/score.py compare/complex/runs/*.jsonl
leash test compare/complex/leash
```

The sixty runs cost $0.65 on Claude Haiku 5.5 (1.70 million tokens in,
0.96 million out).
