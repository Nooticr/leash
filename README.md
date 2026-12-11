<p align="center"><img src="assets/logo-256.png" alt="Spina" width="128"></p>

# Spina

A language for agent workflows, written to be read by people: agents declared
in the file, a fixed plan, completion checked by the engine, tests written in
the language, and a server you call.

- The specification: [`SPEC.md`](SPEC.md)
- A complete program: [`examples/outreach/`](examples/outreach/), to read from `main.spina`

```
agent writer {
  provider: anthropic
  model:    "claude-opus-5-5"
  system:   writer_voice            // a Markdown file, imported
}

workflow outreach(segment: Segment, n: Int = 5) -> List<Contact> {
  agent: writer
  on fail { retry 2 then ask owner "Not getting there" { retry | provide | abort } }

  task write -> note: Text {
    goal:  "A connection note for {lead.name}"
    tools: []
    ensure note.len <= 300            // "done" is the engine's verdict, not the agent's
  }
  …
}
```

## Try it

```bash
cargo build
S=target/debug/spina

$S new hello && cd hello        # a program to start from
$S run                          # plays its workflow `main`: Hello, world!
$S run name=Ana --quiet yes     # an input; only what the program says
cd ..
$S run examples/hello times=3   # computing and saying, with no agent at all

$S check  examples/outreach     # what the compiler refuses
$S test   examples/outreach     # plays the tests written in Spina (no model, no network)
$S plan   examples/outreach     # the plan and its fingerprint
$S fmt    examples/outreach     # one layout for every program
$S doctor examples/outreach     # the keys this machine must hold

cargo test                      # the example's tests and the language's edge cases
```

## Run real agents

```bash
cp examples/outreach/.env.example examples/outreach/.env   # then put the keys in it
$S doctor examples/outreach                                # checks none is missing
$S serve examples/outreach --port 7700 --runs runs/

curl -X POST localhost:7700/runs -d '{
  "workflow": "outreach",
  "inputs":   {"segment": {"name": "Industrial SMEs"}, "n": 5},
  "context":  {"quota": {"week": 120}},
  "as":       "owner"
}'                                                   # -> {"id": "r…"}

curl "localhost:7700/runs/r…?as=owner"               # where it stands, who is awaited, the cost
curl -N "localhost:7700/runs/r…/events?as=owner"     # the live feed
curl -X POST localhost:7700/runs/r…/answers \
  -d '{"ask": "1.4", "answer": "approve", "as": "owner"}'

$S audit examples/outreach runs/r….jsonl             # was the whole plan played?
```

`spina run <program> --as owner --input '{…}'` does the same without a server,
for a quick try.

A workflow can also start on its own, and run without being waited for
(SPEC.md §6):

```
schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner   // begun by `spina serve`

start enrich(lead) -> job      // asynchronous: goes on beside what follows
await job -> profile
spawn archive(note) -> child   // background: a run of its own
```

A condition used in several places is given a name once (SPEC.md §5):

```
rule brief(t: Text, most: Int) = t.words <= most
…
ensure brief(note, 40)
```

Several workflows can work as a team (SPEC.md §8, `examples/company`): one
says what happened, others begin because of it, and all read and move the same
figures towards one goal. Agents never talk to each other.

```
signal signup_spike: Spike
team {
  goal: "More people signing up"
  metric signups: Int = 0
  target signups >= 500
}
…
post signups += stats.signups                 // in one workflow
emit signup_spike(Spike { … })
…
on signal signup_spike as marketing           // in another
```

A tool does not have to be an MCP server: an `api` block turns plain HTTP
requests into tools (SPEC.md §3), and `call` uses any tool with no model in
between.

```
api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool find_contact { get "/contacts/{email}" input { email: Text } }
}
…
call find_contact(email: lead.email) -> who: Contact
```

A task can be left open: several candidates written side by side, one kept
(SPEC.md §4).

```
task draft -> text: Text { goal: "…" explore: 3 pick: "the most specific" ensure text.words <= 30 }
```

What must hold for every run goes in one place, the policy (SPEC.md §8):

```
policy {
  approve tool_call mail.* by owner     // never a mail without a person's yes
  limit money "2.00" USD               // never more than this per run
}
```

`spina run … --journal run.jsonl --background yes` begins a run and returns at
once; `spina schedule <program>` says when each schedule fires next.

How far this was pushed on real models, and how to do it again, is in
[`stress/`](stress/README.md).

A model running on your own machine works too: `provider: openai`, the `url` of
its server and, for small models, `tool_calls: json` (SPEC.md §2).

The example points its tools and its application at local addresses
(`127.0.0.1:7801`, `:7802`): replace them with your MCP servers and your
application.

## From a Rust program

Spina is also a crate: `Program::load`, `Program::test`, `Engine`,
`spina::answer`, `spina::status`. In a `build.rs`,
`spina::build_check("flows")` makes `cargo build` fail if the program is refused
or one of its tests fails.

## The code

| File | Role |
|---|---|
| `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` | from text to tree |
| `src/check.rs` | what the compiler refuses |
| `src/plan.rs` | the addresses and the plan's fingerprint |
| `src/runtime.rs` | execution: the agent loop, `ensure`, hooks, people |
| `src/journal.rs` | the events, the resume |
| `src/audit.rs` | the proof that a run played its whole plan |
| `src/host.rs` | what the engine asks of the outside world |
| `src/live.rs` | real models (Anthropic, OpenAI-compatible, HTTP), MCP, handlers |
| `src/testing.rs` | the tests written in Spina |
| `src/serve.rs` | the HTTP server |
| `src/format.rs`, `src/migrate.rs` | the formatter, carrying a run over to a changed program |
| `src/lib.rs` | the Rust API, imports, keys |
| `editors/vscode/` | colouring in the editor |

`SPEC.md` §13 lists the commands, §14 what this version does not do yet.
