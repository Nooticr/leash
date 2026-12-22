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
