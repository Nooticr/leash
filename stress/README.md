# The stress kit

Unit tests prove what the engine does with a scripted model. This kit proves
what it does with real ones, on a real tool server, while things break.

It runs three programs on any list of models, many times, and after every run
checks four things that must hold whatever happened:

1. A run ends `done`, `failed`, or waiting on a person. Nothing else.
2. `done` means the whole plan was played: `leash audit` agrees.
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

python3 stress/run.py --leash target/release/leash --env-file .env --out /tmp/stress \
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
| `leash serve` with `schedule every 1m` | the run began at its minute, was approved over HTTP, ended; its spawned run ended on the same server |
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

On `leash serve`, once: two watchers begun over HTTP, a spike and an incident;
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
| `leash run email=…` in the program's directory, no other option | it ran as the owner and waited for its yes |
| Two processes playing the same run at once | one finished it, the other was refused and told which process held it; one note |
| A yes nobody gave, time limit one minute | failed after the minute, the owner told, nothing written |
| `limit money "0.0008" USD per day`, two runs | the first stopped at 0.000808; the second took no turn at all |
| `leash emit signup_spike` with a value | the listener began, waited for its yes, published once; `leash team` shows it begun from outside |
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
| `leash serve` with `schedule cron "38 22 * * *" zone "Europe/Paris"` and `schedule at "…T22:39"`, set for the next two minutes | each began its run at its minute, once; afterwards the cron's next moment was the day after and the one-time schedule had none |
| `wait 20s`, the process killed at 7 seconds and started again at once | the second life waited 13 seconds: 20 in all, each line said once |
| Two public services called as plain HTTP (`api`), one with `header: "X-Api-Key"` | the service saw the key in that header and no `Authorization`; the `Idempotency-Key` travelled; a record was read into its type |
| A Claude Haiku 5.5 agent given a third-party `api` tool, twice | it called the tool, handed in the title, which matched what the engine's own `call` had read |

What the second of these found: a process that was just killed is still
listed until its parent collects it, and the engine took that for a living
holder of the run. Started again at once, the run was refused. A killed
process is now seen as gone, with a test that kills and restarts without
waiting. (The kit's own kill runs had never met this: it waits for the dead
process before starting the next.)

## A small open model, on this machine (11 December 2026)

Qwen2.5 1.5B Instruct (GGUF, 4-bit, from Hugging Face), served by llama.cpp on
four processor cores, through the `openai` door with `tool_calls: json`. A job
of the plan takes `"local": "http://127.0.0.1:8090/v1"`; the kit then leaves
the checks as they are and gives the budget the machine's time (a turn takes
five to twenty seconds here).

The first pass ended 1 done out of 6, with no rule broken, and three things
the engine did badly for a model this size, each fixed with a test:

- A task with no tool was asked to "call submit". The model went looking for
  a tool to do the work (`search`, `classify`, `calculator`) for all its
  turns. Such a task is now asked for its result alone, `{"name": ...}`.
- The result's schema was shown as a schema, and `{"type": "string"}` came
  back as the answer. It is now drawn as the value, with places to fill in.
- The right total was handed in six turns running under `calculator`, `math`
  and `None`. In a task with no tool, a call to a tool that exists nowhere,
  carrying exactly the result's argument, is read as the result, and judged
  like any other.

The note an open task adds to its goal is now in brackets and addressed to
the agent: as a plain sentence, the model gave it back as its answer.

After them, 26 runs (18 clean, 8 with the engine killed): 16 done, 10 failed,
no rule broken, every failure told to its owner.

| Program | Clean | Engine killed |
|---|---|---|
| `team` | 3 of 3 | |
| `governed` | 3 of 3 | 2 of 2 |
| `desk` | 3 of 3 | 0 of 2 |
| `ledger` | 2 of 3 | 1 of 2 |
| `triage` | 2 of 3 | |
| `research` | 0 of 3 | 0 of 2 |

The ten failures are the model's: a slogan of nine words where five are
allowed, on every `research` run; a total that is not quantity times price;
every ticket marked urgent; an empty receipt. Each was refused by its check,
tried again where the program says so, and ended as a failed run. Not tried:
the tool server or the HTTP service broken, any other small model, a larger
context.

### Again, after verified tools and their review (11 and 12 December 2026)

On the engine with tool contracts and the lock, before the review's fixes: a
program with one contracted, locked tool under `tools verified only` ended 5
done out of 5. The 26-run plan was stopped at 14 runs for one broken rule,
the first on this model: on a `ledger` run the model called `record_entry`,
answered in a shape the engine did not read (`{"submit": {...}}`), and called
`record_entry` again, three times in one task. By the rule for a call asked
twice in an attempt each was a call of its own, with its own key, and the
ledger held the entry three times.

Two changes came of it. A tool's contract can say `once`: the same call is
then not made twice in a task; the agent is told it is done and nothing is
sent. `programs/ledger` now says it of `record_entry`. And `{"tool": {args}}`
is read as the call it is.

After those and the review's fixes: the contracted program again 5 of 5, and
the 26 runs (18 clean, 8 with the engine killed) ended 15 done, 11 failed, no
rule broken. `research` ended done once, for the first time. In these 26
runs the model never asked for the same entry twice, so `once` was not
called on: it rests on its test.

### With the engine's own tools (12 December 2026)

`use tools { calc }` in `ledger` and `governed` (the total is worked out with
`calc`), `use tools { word_count }` in `research` (the slogan), and an empty
text refused at its task. The same 26 runs on Qwen2.5 1.5B: 16 done, 10
failed, no rule broken.

| Program | Before | With the tools |
|---|---|---|
| `ledger` | 3 of 5 | 5 of 5 |
| `governed` | 3 of 5 | 5 of 5 |
| `research` | 1 of 5 | 0 of 5 |
| `desk`, `triage`, `team` (unchanged programs) | 8 of 11 | 6 of 11 |

`calc` was called 33 times and no total was wrong: every run that needs
arithmetic ended done. `word_count` was called 15 times and changed nothing:
the model counts, is told 22, and hands in the 22 words. Knowing the number
is not being able to write five words. An empty receipt was refused at its
task 22 times; the model then handed in `{}` or another empty text, and the
task failed there, told, where it used to fail the whole run at its last
check. `once` was never called on.

What this says: a tool that does the work for the model helps; a tool that
only measures the model's work does not help a model this small.

### Enums, a fix before the checks, a reply held to its shape, escalation (12 December 2026)

`triage` sorts into `type Kind = "billing" | "bug" | "question"`; the slogan
of `research` is cut and ended by two `fix` lines; and every reply of the
model is held to its shape by the server (llama-cpp-python takes
`json_object` with a schema, found by asking). The same 26 runs on Qwen2.5
1.5B: 22 done, 4 failed, no rule broken.

| Program | First pass | With the engine's tools | Now |
|---|---|---|---|
| `ledger` | 3 of 5 | 5 of 5 | 5 of 5 |
| `governed` | 5 of 5 | 5 of 5 | 5 of 5 |
| `research` | 0 of 5 | 0 of 5 | 4 of 5 |
| `triage` | 2 of 3 | 1 of 3 | 3 of 3 |
| `desk` | 3 of 5 | 2 of 5 | 2 of 5 |
| `team` | 3 of 3 | 3 of 3 | 3 of 3 |
| **All** | **16 of 26** | **16 of 26** | **22 of 26** |

The four failures: three empty receipts in `desk` (the model writes the note
with the tool, then hands in an empty text, three attempts running) and one
note of `research` without its tag. No reply came back in the wrong shape.

Escalation, with a real model above the small one: a program whose agent is
Qwen2.5 1.5B and whose failure policy is `retry 1 then escalate to senior`,
the senior being Claude Haiku 5.5. Three runs: each time Qwen sorted the
ticket, failed the four-word slogan twice, and Haiku wrote it on its first
attempt. About 0.0002 USD a run.

On Claude Haiku 5.5 alone, the same programs with the same features: 24 runs
(8 with the engine killed), 24 done, every result right, no rule broken,
0.03 USD.

These runs were played before the ninth review's fixes and before the
readable spellings; those rest on their tests.

### The smallest model, and the same build on three models (12 December 2026)

Added since the last table: `requires` (no handing in before a tool has
answered), `example`, what a check says of a result said in the shape (a
text not empty, lengths, a number's bounds, a list's size), `calc` reading
numbers by name, an agent going round on a failing call stopped and asked
with more variety, a typed `let`, and the readable spellings. One build, one
day:

| Model | Runs | Done | Rule broken |
|---|---|---|---|
| Claude Haiku 5.5, the six programs (10 with the engine killed) | 28 | 28 | none |
| Claude Haiku 5.5, `examples/small` | 3 | 3 | none |
| Qwen2.5 1.5B, the six programs (8 with the engine killed) | 26 | 24 | none |
| Qwen2.5 0.5B, `examples/small` | 10 | 10 | none |
| Qwen2.5 0.5B, the six programs | 12 | 5 | none |

Qwen2.5 1.5B, by program: `ledger` 5 of 5, `governed` 5 of 5, `research` 5 of
5, `triage` 3 of 3, `team` 3 of 3, `desk` 3 of 5. Both `desk` failures are
the same: the line to save had two spaces in a row, the model saved it with
one, and the check that reads the note back refused it. The note was written
once in each: the later attempts did not call the tool again.

Qwen2.5 0.5B (a 490 MB file, served by llama.cpp on four cores) plays
`examples/small` from end to end every time: a message sorted into one of
three kinds, two numbers read out of it, the total worked out by the engine,
and a sentence written, cut and checked. That program is written for it: one
small question a task, every shape held by the server, nothing exact asked
of the model. On the six programs, which were not, it ends `desk` 2 of 2,
`team` 2 of 2 and `research` 1 of 2, and fails `ledger`, `governed` (it
cannot write the sum to hand to `calc`, and goes round on the same wrong
one) and `triage` (every ticket is urgent). Those failures are told, and
none of them is taken for a result.

What Haiku 5.5 found in this round: a request whose list of tools differed
from the turn before was refused, because what the model had thought is
bound to the list it was given. `requires` no longer changes the list for a
model that calls tools natively.
