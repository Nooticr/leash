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
6. In a team, a signal begins exactly the workflows that listen to it, the
   figures on the board are exactly what was posted, and nothing is published
   twice, unasked, or while an incident is open.

A breach of one of these is a **violation**: a bug in the engine. A run that
ends `failed` is not one. A model may fall short; the language promises that
it never does so silently, and never passes a result its checks refuse.

## The pieces

| File | What it is |
|---|---|
| `programs/research` | a tool, an exact quote, two tasks side by side, a loop, a `repeat`, a branch |
| `programs/ledger` | a tool that writes, a sub-workflow per order, two at a time |
| `programs/triage` | structured results, a `judge`, and a person asked in the middle |
| `programs/desk` | tools that are plain HTTP requests (`api`), `call`, `let`, `say`, `else if`, an open task, a policy with a time limit and a daily limit |
| `programs/team` | three workflows as a team: a watcher that posts figures and emits signals, a writer and an analyst begun by them |
| `programs/governed` | a `policy` (a person's yes before the ledger is written, limits), `rule`s, `start`/`await`, `spawn`, a `schedule` |
| `server.py` | a real MCP server (official Python SDK, streamable HTTP): reads files, writes a SQLite ledger, honours `_meta.idempotencyKey` |
| `api.py` | a plain HTTP service (contacts and notes, SQLite, honours `Idempotency-Key`), for the `api` tools |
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

## A team on real models (11 December 2026)

`programs/team` is three workflows: a watcher that reads the platform, posts
its figures and emits signals; a writer that publishes when sign-ups jump,
once the owner agrees and unless an incident is open; an analyst that sums an
incident up. The kit plays the four kinds of hour (quiet, busy, broken, both),
follows every run the signals begin, and gives the yes the policy asks for.

58 watcher runs (34 on Haiku 5.5, 24 on Haiku 4.5; 20 of them with the engine
killed, the tool server or the model API broken), 113 runs in all with the
ones the signals began, 0.14 USD:

| | First pass | After the fix below |
|---|---|---|
| Rules broken | 0 | 0 |
| Watcher runs done | 58 of 58 | 58 of 58 |
| Every member ended as its hour says | 48 of 58 | 58 of 58 |
| Attempts refused | 24 | 0 |
| Results with braces copied in | 14 of 104 | 0 of 116 |
| Days with two posts | 0 | 0 |

What it found: a check such as `note.contains("{what.errors}")` was shown to
the agent as written. Haiku 5.5 wrote the braces into its answer, or the
number in letters, and was refused three times without being told that 60 was
what was looked for. An agent is now told what such a text comes to (`"{what.
errors}" is "60"`), before it starts and in every refusal.

On `spina serve`, once: two watchers begun over HTTP, a spike and an incident;
the writer waited for its yes, given over HTTP; `GET /team` gave 220 sign-ups,
one post, one open incident; every run's audit whole.

That server trial showed a limit: the writer began in a calm hour, an incident
was opened while it waited for its yes, and it published all the same, having
only seen the figures of its first minute. A run now reads the figures as they
stand at each step and at each gate, and the team programs guard publishing
with `gate tool_call social.publish_post { require open_incidents == 0 }`.
Played again on the server with Haiku 5.5: the campaign waited, the incident
was opened, the owner said yes, the gate stopped the call, nothing was
published, and the owner was told.

## The later pieces, on a real model (11 December 2026)

Everything added after the teams was run with Claude Haiku 5.5: the mark of a
played run, the time limit on a policy's yes, the day's spending limit, what
began a run, signals from outside, open tasks, the launch with no options,
the new steps and operations, and tools that are plain HTTP requests
(`programs/desk`, on `api.py`).

Through the kit: 40 runs of `desk` (16 clean, 8 with the engine killed, 8
with the HTTP service broken one request in four, 8 with the model API
broken), 40 done, every result right, no rule broken, 0.06 USD. In each: the
engine's own call to the service, three candidates and a pick, a yes before
the note is written, and exactly one note on the service. Then 16 team runs
again, 16 as their hour says.

By hand, once each:

| What was tried | What happened |
|---|---|
| `spina run email=…` in the program's directory, no other option | it ran as the owner and waited for its yes |
| Two processes playing the same run at once | one finished it, the other was refused and told which process held it; one note |
| A yes nobody gave, time limit one minute | failed after the minute, the owner told, nothing written |
| `limit money "0.0008" USD per day`, two runs | the first stopped at 0.000808; the second took no turn at all |
| `spina emit signup_spike` with a value | the listener began, waited for its yes, published once; `spina team` shows it begun from outside |
| The same with a value of the wrong type | refused: `Spike.day: expected Text, got 3` |

What these runs found, each fixed and under a test:

- resuming a waiting run without naming its workflow was refused when the
  workflow was not `main`: the command assumed it. A run is now resumed as
  the workflow and the role it was begun with;
- a yes nobody gave in time was reported as "a person refused its call".

What this does not show: one small model, one day; `schedule cron` and `at`
fired by no server; `wait` longer than a second; the `header:` of an `api`
and a real third-party API.

## What was still untried, tried (11 December 2026)

| What was tried | What happened |
|---|---|
| `spina serve` with `schedule cron "38 22 * * *" zone "Europe/Paris"` and `schedule at "…T22:39"`, set for the next two minutes | each began its run at its minute, once; afterwards the cron's next moment was the day after and the one-time schedule had none |
| `wait 20s`, the process killed at 7 seconds and started again at once | the second life waited 13 seconds: 20 in all, each line said once |
| Two public services called as plain HTTP (`api`), one with `header: "X-Api-Key"` | the service saw the key in that header and no `Authorization`; the `Idempotency-Key` travelled; a record was read into its type |
| A Claude Haiku 5.5 agent given a third-party `api` tool, twice | it called the tool, handed in the title, which matched what the engine's own `call` had read |

What the second of these found: a process that was just killed is still
listed until its parent collects it, and the engine took that for a living
holder of the run. Started again at once, the run was refused. A killed
process is now seen as gone, with a test that kills and restarts without
waiting. (The kit's own kill runs had never met this: it waits for the dead
process before starting the next.)
