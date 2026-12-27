# The support and loan days again, under the same settings

Races 3 and 4 did not compare costs evenly: the Leash programs had the
model's thinking off while the Python and LangGraph programs had it on, and
the last Leash runs found the provider's cache already filled. This plays
the same programs again, unchanged, on `claude-haiku-5-5`, with

- thinking off for every side (`--thinking default`: on for every side);
- a cache that is known to be empty when a run starts, and for Leash a second
  run that finds it filled by the first;
- this checkout's Leash beside the published 2.8.0;
- no failed calls made up, as the races did.

```bash
compare/fair/run.sh --rounds 5
```

It needs Rust, Python 3 and `jq`, and an Anthropic API key: from `ANT_KEY` or
`LEASH_RACE_KEY`, or typed when asked. The key stays in the process that
relays the calls; the programs never see it. Five rounds are 50 runs,
expected to cost under a dollar, and no side is answered past its share of
`--budget` ($2 for all). `runs/<time>/summary.md` has the table, and beside
it are every run and every call with its tokens.

## What came out

22 December 2026, five rounds, $0.51 for the 50 runs. The whole table and
every call are in [`results/`](results/summary.md). Dollars a run, the mean
of five:

| | Leash 2.8.0 | Leash now | Leash now, cache filled | Python | LangGraph |
|---|---|---|---|---|---|
| Support | 0.0068 | 0.0056 | 0.0052 | 0.0061 | 0.0086 |
| Loans | 0.0171 | 0.0146 | 0.0139 | 0.0122 | (0.0113, unfinished) |
| Right, support | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| Right, loans | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 0 of 5 |

- **Leash costs 15% less than 2.8.0 on the loans, 18% less on the support.**
  All of it is in what is sent, which costs 30% less.
- **On the loans, Leash still costs 20% more than Python** (15% more when it
  finds the cache filled). It sends three times as many tokens: the checks,
  the shape of each result and the values under their names. Most are read
  back at a tenth of the price, but not all.
- **On the support, Leash costs 8% less than Python.** Its dearest run cost
  less than Python's cheapest.
- **LangGraph's loan program stopped in all five runs**, each time on the
  sorting of one company's bank transactions, which the program's own check
  refused three times. It said so and gave no wrong result; the cost of those
  runs is for part of the work. The same program finished all twenty of its
  runs in race 4, with thinking on. Turning thinking off is the likely cause;
  it was not tried here with thinking on.

What this does not say: the programs were written for the races, two of the
three for a model that thinks. One model was played. Neither Python nor
LangGraph asks the provider to keep anything; written to do so, they could
cost less than here.
