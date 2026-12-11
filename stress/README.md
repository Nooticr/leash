# The stress kit

Unit tests prove what the engine does with a scripted model. This kit proves
what it does with real ones, on a real tool server, while things break.

It runs three programs on any list of models, many times, and after every run
checks four things that must hold whatever happened:

1. A run ends `done`, `failed`, or waiting on a person. Nothing else.
2. `done` means the whole plan was played: `spina audit` agrees.
3. `failed` means someone was told.
4. A tool that writes wrote each thing once. No order is in the ledger twice,
   whatever was retried, cut or resumed; a `done` ledger run has all four.
5. Under a policy that asks a person first, nothing is written unasked; and a
   run that was spawned ends, whole, on its own.

A breach of one of these is a **violation**: a bug in the engine. A run that
ends `failed` is not one. A model may fall short; the language promises that
it never does so silently, and never passes a result its checks refuse.

## The pieces

| File | What it is |
|---|---|
| `programs/research` | a tool, an exact quote, two tasks side by side, a loop, a `repeat`, a branch |
| `programs/ledger` | a tool that writes, a sub-workflow per order, two at a time |
| `programs/triage` | structured results, a `judge`, and a person asked in the middle |
| `programs/governed` | a `policy` (a person's yes before the ledger is written, limits), `rule`s, `start`/`await`, `spawn`, a `schedule` |
| `server.py` | a real MCP server (official Python SDK, streamable HTTP): reads files, writes a SQLite ledger, honours `_meta.idempotencyKey` |
| `chaos.py` | a proxy that refuses, drops, slows, or passes a request on and then loses the answer |
| `run.py` | runs a plan, kills the engine at random when asked to, answers the questions, checks the four rules |

## Running it

```sh
python3 -m venv .venv && .venv/bin/pip install mcp httpx
cargo build --release

.venv/bin/python stress/server.py 7900 /tmp/ledger.sqlite &
.venv/bin/python stress/chaos.py 7911 http://127.0.0.1:7900 0.25 &     # tools, 1 request in 4 broken
.venv/bin/python stress/chaos.py 7912 https://api.anthropic.com 0.25 & # the model API, likewise

python3 stress/run.py --spina target/release/spina --env-file .env --out /tmp/stress \
  --tools http://127.0.0.1:7900/mcp --tools-chaos http://127.0.0.1:7911/mcp \
  --api-chaos http://127.0.0.1:7912 --db /tmp/ledger.sqlite --plan plan.json
```

`.env` holds `ANT_API_KEY=...`. `plan.json` is a list of jobs:

```json
[{"model": "claude-haiku-4-5-20251001", "price": ["1.00", "5.00"],
  "program": "ledger", "chaos": "kill", "runs": 15}]
```

`chaos` is `none`, `kill` (SIGKILL at a random moment, up to three times, then
started again on the same journal), `api` or `tools`. Add `"thinking": "low"`
to a job to set the agent's thinking.

It exits 1 if any run broke a rule, and writes one line per run to
`results.jsonl`. Every run costs real money: the summary line gives the total.

## What it found (11 December 2026)

One campaign: 1143 runs on the fourteen Claude models the API offered that
day, from Haiku 4.5 to the largest, three programs, with and without faults.
The two Haikus had 50 clean runs per program and 15 per fault; the larger
models fewer (15, 8 and 4 clean runs per program). It cost 37.34 USD.

| | Runs | Done | Notes |
|---|---|---|---|
| Nothing broken | 667 | 663 | |
| Engine killed at random (312 kills) | 153 | 152 | every cut attempt was run again in full |
| Model API broken 1 call in 4 | 156 | 155 | |
| Tool server broken 1 call in 4 | 155 | 155 | |
| **All** | **1143** | **1136** | 1640 ledger rows, 0 orders written twice |

Per model, done out of run: Haiku 4.5 310/312, Haiku 5.5 312/314, Sonnet 4.6
70/70, Sonnet 5 70/70, Sonnet 5.5 72/72, Opus 4.5 41/41, Opus 4.6 40/40, Opus
4.7 42/42, Opus 4.8 41/42, Opus 5 41/41, Opus 5.5 41/42, Fable 5 15/15, Fable
5.1 15/15, Fable 5.2 15/15. Every run that ended `done` had the right result.

The idempotency keys did their work 88 times: a call whose answer was lost, or
a step played again after a kill, reached the ledger a second time with the
same key and was written once.

The seven that did not end `done`:

- **Four failed as the language says they should**: a model that could not
  meet a check after its retries (a slogan still five words long after three
  rounds, twice; a tag written without its capital; a budget spent). Each told
  the owner and stopped.
- **Two were this kit's own mistake.** Jobs with and without `thinking` shared
  a directory and overwrote each other's journal. Fixed in `run.py`; the two
  series were not run again.
- **One was a real defect of the engine.** The tool server took a call and
  never answered, and the run sat there: a tool call had the ten-minute limit
  of a model call, three times over. Tool and handler calls now have their own
  `timeout` (60s unless set), with a test.

It also found, before the campaign, on the real server: results wrapped by the
official SDK (`{"result": …}`) read as objects instead of values; a server
restarted in the middle of a run never greeted again; a failed call given a
new key when the model asked again. All three are fixed, each with a test.

What this does not show: one day, one provider, one tool server, three
programs. Models older than Haiku 4.5 were not offered to the key and were not
run. The fixes made after the campaign were tested by the unit tests, not by a
second campaign.

## The features of 11 December, on a real model

`policy`, `rule`, `start`/`await`, `spawn`, `schedule` and `--background`
were written and unit-tested with scripted agents first. They were then run
with Claude Haiku 5.5 on the real tool server, through `programs/governed`.

By hand, each once or a few times:

| What was tried | What happened |
|---|---|
| A run up to the ledger write | it waited for the owner; the ledger held nothing |
| The owner says yes | the agent made that very call; one row; the spawned run ended on its own; both audits whole |
| The owner says no | the task failed at once, no model called, nothing written, the owner told |
| `limit money "0.0002" USD` | the run stopped, 0.000273 USD spent: one turn past, as documented |
| `limit turns 3`, three times | exactly 3 turns each time |
| `spina serve` with `schedule every 1m` | the run began at its minute, was approved over HTTP, ended; its spawned run ended on the same server |
| `--background yes` | the command returned at once; the run went on and waited for its yes |

Then through the kit: 50 runs (20 clean, 10 with the engine killed, 10 with
the tool server broken, 10 with the model API broken), 50 done, every result
right, no rule broken, 0.07 USD.

What these runs found, each now fixed and under a test:

- a rule could not be about a type of the program (the compiler looked at
  rules before it knew the types);
- after a person's no, the task was tried four more times and the model spent
  two dozen turns saying it could not go on: a no now ends the task at once;
- `limit turns 3` let a fourth turn through when two tasks ran side by side;
- the server could not show the runs it had begun itself from a schedule or a
  `spawn`, because their ids hold `-` and `_`.

What this does not show: one small model, one day, one program. `overlap
allow`, `schedule cron` and `schedule at` were fired by no server (their dates
are unit-tested); `limit tool_call` and the policy's `gate` ran only with a
scripted agent.
