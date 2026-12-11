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

A breach of one of these is a **violation**: a bug in the engine. A run that
ends `failed` is not one. A model may fall short; the language promises that
it never does so silently, and never passes a result its checks refuse.

## The pieces

| File | What it is |
|---|---|
| `programs/research` | a tool, an exact quote, two tasks side by side, a loop, a `repeat`, a branch |
| `programs/ledger` | a tool that writes, a sub-workflow per order, two at a time |
| `programs/triage` | structured results, a `judge`, and a person asked in the middle |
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
