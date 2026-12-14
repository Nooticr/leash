<p align="center"><img src="assets/logo-256.png" alt="Spina" width="128"></p>

<h1 align="center">Spina</h1>

<p align="center"><b>A programming language for agent workflows.</b><br>
The engine holds the order of the work and decides when a task is done. The agent never does.</p>

---

An agent that is given a list of steps will skip one, stop early, or say "done"
when it is not. A longer prompt does not fix that: the model is still the one
holding the list.

In Spina the list is the program. The compiler turns it into a fixed plan, the
engine walks that plan one step at a time, and a task is finished only when the
checks written beside it pass. The agent does the work inside a step. It cannot
choose the next step, drop one, or declare itself done.

```
// 1. The model: fetched once, then read from a cache on this machine.
let model = await hub::text::qwen_0_5b

// 2. The agent that runs it. The engine starts the model's server, and
//    stops it when the run is over. An agent takes inputs, as a workflow
//    does, and says itself what happens when its work fails.
agent here(company: Text) {
  provider: local
  model: model
  system: "You write for {company}: short, warm, and never more than asked."
  on fail {
    retry 2
    notify owner "The note for {company} did not get there"
    abort
  }
}

// 3. A tool and a task. The task says what "done" means; the engine refuses
//    anything else and asks again.
use tools { word_count }
use roles { owner }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  tools: [word_count]
  ensure note.contains(name)               else "the note names the person"
  ensure note.contains(company)            else "it names the company"
  ensure note.words <= 30                  else "at most thirty words"
  ensure note.lower.contains("welcome")    else "it welcomes them"
}

// 4. What `spina run` plays. It hands the agent what the agent asks for.
main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: here(company)

  run welcome(name, company) -> note
  ensure note.exists
  return note
}
```

Four parts, in the order you read them: the model, the agent that runs it, a
tool and a task, and `main`, which `spina run` plays and which hands the
agent its `company`. The engine downloads the
model once, starts it on this machine, and asks it for the note. If the note
runs to 60 words, the engine refuses it, tells the model what it measured, and
the model tries again. After two more refusals the owner is told. Nothing ends
in silence.

The same language is short when the work is simple. Three calls in a row
are three lines, and each is still tried again when it fails, kept on
record, and played by a test with no model:

```
agent writer { provider: local  model: hub::text::qwen_3b }

main(report: Text) {
  let figures = task "The figures of this report, one a line:\n{report}"
  let sorted  = task "These lines, the largest figure first:\n{figures}"
  return task "A markdown table of:\n{sorted}"
}
```

Held to nothing but its type, a task lets a wrong answer through, and
`spina test` says so, task by task. Braces after the goal are where it is
held to more: `{ ensure sorted.lines.len == figures.lines.len }`.

## Contents

- [Start in a minute](#start-in-a-minute)
- [A first agent](#a-first-agent)
- [What the language promises](#what-the-language-promises)
- [The language at a glance](#the-language-at-a-glance)
- [A program over folders](#a-program-over-folders)
- [Running for real](#running-for-real)
- [In a container](#in-a-container)
- [What the engine protects](#what-the-engine-protects)
- [How far it has been pushed](#how-far-it-has-been-pushed)
- [What it does not do yet](#what-it-does-not-do-yet)
- [In this repository](#in-this-repository)

## Start in a minute

Spina is written in Rust and builds with `cargo`.

```bash
cargo install --path .          # puts `spina` on your PATH

spina new hello && cd hello     # a program to start from
spina run                       # plays its workflow `main`: Hello, world!
spina run name=Ana              # with an input
cd ..

spina new note --agent anthropic   # or `--agent local`: a first agent, with a test that needs no key
spina test note                    # passes at once: scripted answers, no model, no network
```

The program at the top of this page is [`examples/start`](examples/start/main.spina).
Its test plays the whole loop with scripted answers, so it needs no model and
no network. To run it for real there is nothing to install first: the engine
fetches the model, and builds the model's server
([llama.cpp](https://github.com/ggml-org/llama.cpp)'s `llama-server`) if the
machine has none. Both happen once, at the first run, and are kept:

```bash
spina test examples/start       # 1 test, 0 failed
spina run  examples/start       # first time: builds the server (a few minutes), downloads ~0.5 GB; then writes the note
spina prepare examples/start    # or do the waiting ahead of the first run
```

A `llama-server` already on the machine is used as it is. A machine with no
CMake or no C++ compiler is not asked to install one: the engine fetches
its own, checked against the checksums it knows, and keeps them with what
it builds. Where the machine can build for its graphics card (Metal, CUDA,
Vulkan), the server is built for it, and for the processor otherwise: the
engine tells the build what that processor has, so a server built in a
container or a virtual machine runs there.

A workflow that asks nothing of an agent needs no agent, no key and no
network. [`examples/hello`](examples/hello/main.spina) computes and prints with
`let`, `say`, `if`, `for` and lists only:

```bash
spina run examples/hello times=3
```

## A first agent

[`examples/welcome`](examples/welcome/main.spina) is the same note with a hosted
model and a person's yes before it is sent. Its test is written in Spina and
plays the whole loop with scripted answers in place of the model:

```
test "a note that is too long is refused, then accepted" {
  run welcome(name: "Ana", company: "Atelier Nord") as owner
  task draft
    returns "Welcome Ana, we are so very glad, and so on, … well past forty words."
    then returns "Welcome, Ana. Atelier Nord is glad you are here."
  answer ok with approve
  expect done
  expect event ensure.failed in draft
}
```

```bash
spina test examples/welcome     # 1 test, 0 failed: no model, no network
spina plan examples/welcome     # the fixed plan: 1.1 draft, 1.2 ok, and its fingerprint
```

A check holds what it reads and no more: `note.contains(name)` alone is
passed by "Ana", and a real model handed in just that. So `spina test` also
says which wrong results a task's checks would let through. It makes them
from the right result the test hands in (an input given back, an answer
beside the point, one word, a thousand words) and plays them with no model:

```
checks that would let a wrong result through (...):
  welcome/draft
      `note` would pass as its input `name` given back (Ana)
```

`ensure note.words >= 8` closes that one, and the example has it. The engine
itself refuses what is never a result (the task's goal or one of its checks
handed back as the answer). What a text means takes a model, `ensure judge
"..."`, and `spina test --holes ask` asks that judge for real whether it can
say no. `--holes fail` makes an open hole a failure, for CI.

To play it with a real model, put `ANTHROPIC_API_KEY=…` in
`examples/welcome/.env`, then:

```bash
spina run examples/welcome name=Ana company="Atelier Nord" --journal run.jsonl
                                               # stops at 1.2: the owner is asked
spina answer run.jsonl 1.2 approve --as owner
spina run examples/welcome --journal run.jsonl # picks up where it stopped
spina audit examples/welcome run.jsonl         # was the whole plan played?
```

The journal is the run. Kill the process at any point and the same command
resumes it: steps already played are not played again.

A test says the program does what it is written to do; an `eval` says how
often the models get it right, and what that costs. It plays a workflow on
the real models for each case of a dataset, as many times as asked, and
scores each run:

```
eval "the desk sorts each message right" {
  cases from "evals/messages.json"
  run main(subject: case.subject, body: case.body) as support
  times 3
  answer go with approve
  score "kind": result.starts_with(case.kind) at least 90%
  score "a refund only when one is asked": result.contains("refund") == case.refund
}
```

```
$ spina eval examples/triage --parallel 4
eval "the desk sorts each message right": 8 case(s), 24 run(s) of `main`
  ended done                       24/24
  kind                             24/24  100.0%  (at least 90%: met)
  a refund only when one is asked  24/24  100.0%
  cost: 0.003401 USD in all; 24 model turns, 4536 tokens in (27860 read back, 5572 written to the cache), 3970 out
  time: 2.2 s a run
```

It exits with 1 when a score is under its `at least`, so it can hold a
program in CI; `--model` plays every agent on another model, to compare.

To choose between models, one eval can be played by several agents:
`against brain: [haiku, qwen35, lfm3]` hands each, in turn, to the
workflow's `brain: Agent` input, and the report is one table (scores, cost,
time, tokens a second) and the cheapest agent that holds every `at least`.
A model on this machine is loaded once for all its runs. An agent can also
say what its model holds and cannot do (`context: 4096`, `tools: none`): a
turn that cannot fit is not asked, and goes up to the agent behind it
(SPEC.md §2, §9).

In a terminal, `spina run` shows the run as its plan: every step of it, as
a tree, from the first instant, kept up to date as it goes.

```
◆ outreach  LinkedIn outreach                          credits 63/200 · 4m12s/30m
├─ ✓ find                     Find the people · 2 ensure passed             1m08s
├─ ⠋ prepare                  Prepare the contacts · parallel 5        ▰▰▰▰▱▱▱  2 of 7
│  ├─ ✓ one_contact[0, 1]     2 done
│  ├─ ↻ one_contact[3]
│  │  └─ ↻ research           by researcher                            try 2 · turn 1
│  │        ✗ ensure failed: fact.source.host == lead.company_domain  → asked again
│  ├─ ⠋ one_contact[2]
│  └─ ○ 2 more, not begun · waiting for a slot
└─ ○ ask owner                Approve the contacts before sending
```

A refused try says what was measured; a question for a person opens in the
tree, where it was asked, and is answered right there: the run then goes on
in the same view. To answer it later, `q`: the run is kept in
`.spina/runs/`, and the line printed says how to answer it and go on. In a
pipe or a log, or with `--view lines`, the run is one line an event, as
before.

The keys: `↑↓` pick a step, `⏎` opens it (its goal, its agent and model,
the checks of this try and why one refused, its tool calls, the agent's
last words, what it cost), `e` shows its system prompt and goal, `esc`
closes it. A question is answered with one key, the first letter of the
choice. `ctrl-c` stops the run; it is kept, and the same command with its
`--journal` goes on with it.

A run begun elsewhere, or with `--background yes`, is drawn the same way:

```bash
spina status .spina/runs/main-20261213-104711.jsonl              # this directory's program
spina status run.jsonl examples/welcome --watch yes              # kept up to date until it ends
```

A run that should not go on is told to stop, whoever plays it:

```bash
spina cancel examples/welcome run.jsonl --as owner --reason "wrong customer"
```

Nothing new begins in it, every workflow under way plays its `on cancel`,
and it ends `cancelled`, which is neither `done` nor `failed` (SPEC §11).

## What the language promises

1. **The order is fixed before anything runs.** A program compiles to a plan in
   which every step has an address (`1.2[3].1`). The plan has a fingerprint, and
   a run refuses to continue on a program whose plan changed.
2. **A task is done when its checks pass.** A result must have the declared
   type and satisfy every `ensure`. A check is an expression, a call the engine
   makes itself (`check fetch_page(…)`), or a judge. The compiler refuses a task
   written out with no `ensure`, and one that rests on a judge alone; a task
   written as a call (`let x = task "..."`) is held to its type and to having
   something in it, and reported as held to nothing more. A result that is
   the task said again is refused by the engine, and `spina test` says which
   wrong results the checks of each task would still let through. A run
   that ends `done` on a text no check of its task read says so at its
   end, names the text, and fails on request (`--unchecked fail`); the one
   way to silence that is a line of the program, `unchecked: ok`.
3. **Nothing is skipped without a person knowing.** A failure retries, then
   notifies or asks a declared role. The compiler refuses an `on fail` that
   tells nobody; where a program writes none, a task is tried three times,
   then the run fails with its reason and whoever started it is told.
4. **A run survives a crash.** Every event goes to an append-only journal.
   Resuming walks the plan again and skips what the journal already holds.
   Every tool call carries a stable key, so a service can refuse to do the same
   thing twice.
5. **A finished run can be proved.** `spina audit` reads a journal against the
   plan and says whether every step was played, in order.

What it does not promise: that the model is clever. A model that cannot meet a
check fails the task, loudly, and a person is told. The guarantee is that this
is never mistaken for success.

## The language at a glance

Every snippet below comes from [`examples/tour`](examples/tour/main.spina) or
[`examples/verified`](examples/verified/main.spina), which the test suite
keeps compiling. [`SPEC.md`](SPEC.md) is the reference.

**Agents, tools and types** (SPEC §2, §3). An agent is a model behind one of
three doors: `anthropic`, `openai` (any compatible server, local models
included) or `http`. A tool comes from an MCP server or from a plain HTTP API,
and is written like a function: what it takes, what it answers, and the words
the agent is told about it.

```
agent worker {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  price { input: "0.10" output: "0.50" currency: USD }   // per million tokens
}

tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of a site."
}

api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool find_contact(email: Text) -> Contact     get "/contacts/{email}"       "Find a contact by its email."
  tool add_note(id: Int, body: Text) -> Text once   post "/contacts/{id}/notes"   "Add a note to a contact."
}

type Contact { id: Int, name: Text, company: Text }
```

**What an agent is given** (SPEC §2). An agent takes inputs, as a workflow
does: the workflow that names it hands them over, in order or by name, and
a task may hand its own. A workflow names as many agents as it needs; the
first does every task that names nobody. Each agent can carry its own
`on fail`, which a task plays unless it wrote one itself, and which takes
over when a task climbs to that agent by `escalate to`. An agent is also a
value, of type `Agent`: handed to a workflow by the one that runs it, kept
in a list or a record, chosen by a task. A workflow that says nothing of
failures rests on the `on fail` of the agent it is handed, and the compiler
checks every place that hands it one. An address can be the name of a
variable of the machine. These lines are from
[`examples/agents`](examples/agents/main.spina):

```
agent junior(company: Text, tone: Text = "plain") {
  provider:   openai
  url:        MODEL_URL              // the NAME of a variable, as a key is
  model:      "qwen2.5:1.5b"
  tool_calls: json
  system:     "You answer the customers of {company}. Your tone is {tone}."
  on fail {
    retry 1
    escalate to senior(company, effort: "high")   // senior's own `on fail` from there
    notify lead "A reply for {company} was stopped"
    abort
  }
}

agent expert(kind: Kind) { … }

workflow review(text: Text, checker: Agent) -> Text {   // works with the agent it is handed,
  agent: checker                                        // and rests on its `on fail`
  …
}

workflow main(message: Text, company: Text, tone: Text = "warm",
              checker: Agent = senior("Atelier Nord")) -> Text {
  agents: [junior(company, tone: tone), expert("question")]

  kind: Kind = task sort { … }                       // by junior, the first
  advice: Text = task advise { by: expert(kind) … }  // given what `sort` found
  run review(text: reply, checker: checker) -> verdict

  // Written inside another, a workflow says what it is given where it stands.
  workflow second_look(text: Text = reply, readers: List<Agent> = [checker, billing_desk])
      -> notes: List<Text> {
    notes = for reader in readers {
      note: Text = task read { by: reader  goal: "One remark on this reply: {text}"  … }
      yield "{reader}: {note}"                       // an agent reads as its name
    }
    …
  }
  …
}
```

`spina run examples/agents checker=billing_desk` hands `main` another agent
by its name.

**The same work on several models** (SPEC §2, §9,
[`examples/variants`](examples/variants/main.spina)). An agent that is
another with one setting changed starts from it, and an eval that is
another played with a different agent is made of a template, so a
comparison of seven models is seven lines, not seven blocks:

```
agent qwen from haiku {            // everything else is Haiku's
  provider: local
  model:    hub::text::qwen3_1_7b
  key:      none                   // `none`: say nothing, whatever the base says
  price:    none
}

eval desk(brain: Agent, rounds: Int = 3) {
  cases [ { message: "Charged twice for May", kind: "billing" } ]
  run sort(message: case.message, brain: brain) as owner
  times rounds
  score "the kind": result == case.kind at least 90%
}

eval "on Haiku"      = desk(haiku)
eval "on Qwen3 1.7B" = desk(qwen)
eval "on Opus, once" = desk(opus, rounds: 1)
```

**Tasks and what "done" means** (SPEC §4, §5). A task gets a goal, the tools it
may use and its checks. A condition used in several places is named once with
`rule`. A task can be left open: several candidates, one kept.

```
rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")

task research -> fact: Text {
  goal:  "One fact about {who.company}, from https://{who.company}.example/about"
  tools: [fetch_page]
  ensure check fetch_page(url: "https://{who.company}.example/about").contains(fact)
}

task draft -> line: Text {
  goal:    "An opening line for {first}, built on this fact: {fact}"
  tools:   []
  explore: 3
  pick:    "the most specific to the company"
  ensure brief(line, 25)
  ensure line.contains(first)
}
```

**Short when the work is simple** (SPEC §4, [`examples/chain`](examples/chain/main.spina)).
A task written as a call has its goal where its name would be, and is named
after what it makes: `let figures = task "..."`, `let kind: Kind = task
"..."`, `return task "..."`. A program with one agent need not name it, and
one that writes no `on fail` gets three attempts and a failure that is
told. Braces after the goal take what any task takes (`tools`, `ensure`,
`fix`, `on fail`). The cookbook's five workflows written this way are half
the lines of their Python ([`compare/`](compare/README.md)); played for
real they were as wrong as the Python where nothing checks a result, and
said so no more than it does. Short is for starting; what holds a result is
still an `ensure`. The same page has the other face-off: the checks
written in Python by hand, on Claude Haiku 5.5. It does as well to one run
in twenty-five, in as many lines and a helper of 58; what the language
spares is the helper and what its first version got wrong.

**Large texts** (SPEC §6, [`examples/report`](examples/report/main.spina)). A
long prompt is a text between three quotes, indented with the code and
sent without its margin, or a file imported with what it reads: an input
the file never reads is refused, and so is a name it reads and is not
given. A long document is read in pieces (`doc.pieces(600)`, cut between
paragraphs) by a loop, side by side. A long result is held by its plan:
`report.headings`, `report.section("Risks")`, `report.paragraphs`. A long
text a task writes out is sent to the model once, and an answer cut at
the model's limit is refused as cut, never taken for a short one.

```
import "prompts/report.md" as brief(period: Text, reader: Text, notes: Text)

main(doc: Text, period: Text = "third quarter", reader: Text = "the board") {
  let notes = for piece in doc.pieces(600) parallel 4 {
    let note = task """
      The facts of this passage that a {period} report needs, one a line:

      {piece}
      """ {
      ensure note.lines.len <= 8   else "at most eight lines"
    }
    yield note
  }
  report: Text = task report {
    goal: brief(period, reader, notes.join("\n"))
    ensure report.headings == ["Summary", "Risks", "Next steps"]   else "the three headings, in that order"
    ensure report.section("Risks").words >= 10                     else "the risks, in ten words or more"
  }
  return report
}
```

**Nothing the agent is told is hidden** (SPEC §11). `spina explain` plays
the tests and prints each turn as the engine made it: the message word for
word, the shape the model is held to, and what a refusal adds to the next
attempt. It begins with what the program leaves to the engine and no line
of it says: who does a task, what holds its result, what happens when it
fails, what a loop tells its tasks (`--unsaid yes` for that part alone).
What the engine adds after a goal, the goal may say itself: `{checks}` is
the list its result is held to and, in a `repeat`, `{rounds}` what the
loop aims for with what the earlier rounds handed in. Each is put where
the goal names it, and a reader of the file alone then knows what the
model is told.

**Values with a shape** (SPEC §5, [`examples/triage`](examples/triage/main.spina)).
Four things borrowed from Rust, for the part of a program that works values
out instead of asking a model:

```
enum Verdict {                              // one of several shapes
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)         // `?`: may not be there
  Escalate(to: Text, why: Text)
}

fn hours(kind: Kind, urgent: Bool = false) -> Int {   // a value with a name
  let usual = match kind { "billing" => 4  "bug" => 8  "question" => 24 }
  if urgent { usual / 2 } else { usual }
}

outcome = match sorted.verdict {            // each arm is in the plan
  Answer(reply)                   => { yield "replied: {reply}" }
  Refund(amount, _) if amount > 50 => {
    ask owner -> go: Approval { label: "Grant this refund?"  show: amount }
    yield "refund granted"
  }
  Refund(amount, order)           => { yield "refund on {order ?? "no order"}" }
  Escalate(to, why)               => { yield "handed to {to}" }
}
```

An `fn` is pure and typed at both ends, and may call itself. An `enum`
travels as JSON (`{"is": "Refund", "amount": 20}`): a model is shown its
shapes and held to them. `if` and `match` give a value wherever one goes. The
compiler refuses a `match` that leaves a value with no arm, an arm nothing
reaches, and what may be none read as if it were there; `??`, `?.` and
`!= none` are the ways through.

**Types that take types, methods and traits** (SPEC §5,
[`examples/outline`](examples/outline/main.spina)). The rest of what is
borrowed, for programs whose values have more to them:

```
type Section { title: Text, parts: List<Section> }   // a type that holds itself
type Page<T> { items: List<T>, more: Int }           // a type that takes a type

trait Summary {                                      // what several types can do
  fn line(self) -> Text
  fn bullet(self) -> Text = "- {self.line()}"        // written once, for all
}

impl Section {                                       // methods: called with a `.`
  fn size(self) -> Int = 1 + self.parts.map(p => p.size()).sum
}
impl Summary for Section { fn line(self) -> Text = "{self.title} ({self.size() - 1} below)" }
impl Summary for Source  { fn line(self) -> Text = "{self.name}, {self.year}" }

fn listed<T: Summary>(items: List<T>) -> Text = items.map(i => i.bullet()).join("\n")
fn widest(parts: List<Section>) -> (Text, Int) { … }  // a tuple: two values at once

let (title, size) = widest(outline.parts)
```

Which method a call means, and which type an `fn` like `listed` is used
with, is settled by the compiler: by the time a run is played there are only
plain values and plain `fn`s, so a run played again from its journal does the
same. A model asked for a `Section` is shown the shape and held to it however
deep its answer goes; a `Page<Lead>` and a `(Lead, Int)` are described to a
model and by an endpoint like any type written out by hand. A `match` on a
tuple or on what a shape carries is refused when it leaves something out, and
told what: `(false, false)`.

**Steps that need no model** (SPEC §6). `call` uses a tool directly, with no
model turn spent. `let`, `if`/`else if`, `for`, `repeat up to N until`,
`repeat until` (no ceiling of its own: the policy's `limit rounds` stands
over it), `parallel { }`, `say`, `wait` and `fail` are ordinary control
flow, and workflows nest: `run` plays another workflow as one step. An `fn`
may call itself as deep as the policy allows (a call that comes last costs
no depth): the language is Turing complete, and `examples/universal` runs a
Brainfuck interpreter written in it. What a run may still spend is in the
policy (SPEC §6, *Computing without a bound*).

```
call find_contact(email: email) -> who: Contact
let first = who.name.split(" ").first

tone = if line.words > 15 { yield "long" } else if line.words > 8 { yield "medium" } else { yield "short" }
```

**People** (SPEC §8). Roles are declared, and a workflow says who may start it,
follow it and decide. `ask` stops the run until a person answers.

```
use roles { owner, marketing }

on fail {
  retry 2
  notify owner "The note did not get there"
  abort
}
```

**Rules for every run** (SPEC §8). The policy is written once and holds
everywhere: approvals before a tool call, ceilings on calls, turns and money.

```
policy {
  owner approves crm.add_note within 24h
  at most 20 calls to crm.add_note
  at most 2.00 USD
  at most 20.00 USD per day
}
```

**Verified tools** (SPEC §3, §8, [`examples/verified`](examples/verified/main.spina)).
A tool gets a contract in the program: the agent reads the program's words for
it, never the server's, and arguments and answers are held to its types.
`spina tools lock` records what each MCP server says of its tools; a run does
not begin if that changed. With `only verified tools`, the compiler refuses
any tool without a contract, a test and a lock entry.

```
tools web {
  url: "http://127.0.0.1:7900/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of a company's site."
}

policy { only verified tools }
```

**Text from outside** (SPEC §3, §8, [`examples/inbox`](examples/inbox/main.spina)).
A customer's mail may tell a model what to do. The program says what it does
not trust (`body: Text untrusted`), what its tools do (`acts`, `once`, a
`post`) and what a call may hold (`require`), and the compiler follows the
text: a tool that acts is refused a value the mail reached, and a task that
reads the mail is refused a tool that acts. A model that reads it answers
one of a few words, and the program acts on the word. The policy holds the
rest: a person's yes to each call, and what a run may add up to.

```
type Mail { id: Text, from: Text, body: Text untrusted }

tool refund(order: Text, cents: Int) -> Text once post "/refund" "Refund an order."
  require cents > 0 && cents <= 20000   else "a refund is at most 200.00"

policy {
  approve tool_call shop.refund by owner
  limit total shop.refund.cents to 50000
}
```

**For small models** (SPEC §2, §4, §7). A type can be one of a few texts; the
engine can fix a result before checking it; a task a small model cannot do
goes up to a larger one; and where the model server can, the reply is held to
its shape while it is written. A task with no tool is put to such a model
the way the smallest ones read best: what it may read, its checks in the
words the program gave them (`ensure … else "…"`), and the task last.

```
type Kind = "billing" | "bug" | "question"

task slogan -> line: Text { goal: "…" tools: [] fix: line.first_words(5) ensure line.words <= 5 }

on fail { retry 2 then escalate to senior then notify owner "…" then abort }
```

[`examples/small`](examples/small/main.spina) is a workflow written for the
smallest models: one small question a task, every shape held by the server,
the arithmetic done by the engine. A 0.5B model served on a laptop plays it
end to end. Three more aids for such models:

```
receipt: Text = task save {
  goal: "Save this line as a note on contact {who.id}: {line}"
  tools: [add_note]
  requires: [add_note]        // no handing in before the tool has answered
  example: "saved"            // the form, shown once
}
```

**The machine itself** (SPEC §3, [`examples/machine`](examples/machine/main.spina)).
Files through the engine's own tools, kept to the program's directory;
programs of the machine when they are listed, run without a shell; and a
model fetched from Hugging Face and served on the machine by the engine.

```
use tools { read_file, write_file, find_files, grep }
tools cli { allow: [git] }

let model = await hub::text::qwen_0_5b

agent here { provider: local  model: hub::text::qwen_0_5b }
```

**Models by name, and not only words** (SPEC §3, [`examples/studio`](examples/studio/main.spina)).
A model is named from a small catalogue of open models that run on a laptop
(Qwen, Gemma 3 and 4, Phi-3 and Phi-4, Llama 3.2, SmolLM2; `spina models`
lists it; an editor offers it after `hub::`), or written
out for any other model of Hugging Face. The path says what the model does:
answer in words, write down a recording, read a text aloud, draw.

```
agent writer { provider: local  model: hub::text::qwen_0_5b }
agent other  { provider: local  model: hub::text("bartowski/Llama-3.2-1B-Instruct-GGUF", "Q4_K_M") }
agent ear    { provider: local  model: hub::speech_to_text::whisper_tiny }
agent voice  { provider: local  model: hub::text_to_speech::tiny_voca }
agent brush  { provider: local  model: hub::text_to_image::sdxs }

task hear -> said: Text    { by: ear    reads: [memo]             ensure said.words >= 2 }
task say  -> spoken: Audio { by: voice  goal: "{reply}"           ensure spoken.exists }
task draw -> cover: Image  { by: brush  goal: "A small paper card" ensure cover.exists }
```

A recording and a picture are values like any other (`Audio`, `Image`: a
file, by its path), a task that makes one is checked, retried and tested
like any other, and the compiler holds each task to what its model does.
Each kind is served on the machine by its own open server, which the
engine starts and stops, and builds the first time if the machine has
none: llama.cpp, whisper.cpp, stable-diffusion.cpp (`spina doctor` says
which a program needs and where each stands; `spina prepare` builds and
fetches ahead of the first run). A
hosted service that speaks the same API is an `openai` agent with `does:
speech_to_text`. An accelerator llama.cpp does not use, such as AWS
Inferentia, is reached through the server built for it (vLLM for Neuron),
named by its address (SPEC §3, "On AWS Inferentia").

**Tools the engine brings** (SPEC §3). Exact arithmetic, word and character
counts, cutting a text to a length, finding a word: things a small model gets
wrong and a program gets right. No server, no key, no lock.
Every model task is offered `calc` without asking: exact sums, rounding as
accounts round, and dates (`round(2645.71 * 0.92, 2)`, `2027-03-30 + 15`).
What it answered is in `worked_out`, so a check can tell a figure worked out
from one made up. The program does the same math itself: `scaled("1 060,00
€", 2)` is 106000 cents, `div_round`, `grouped(106050, 2)` is `"1,060.50"`,
`add_days`, `days_between`, `weekday`, `date_in("8 mars 2027")`, `csv_rows`,
`json_at`. And as in Rust, values have their `.to_*` and `.is_*`:

```
let total = doc.stated_total.to_cents ?? 0        // "1 060,00 €" is 106000
let due   = doc.date.to_date?.add_days(doc.net_days)
say "pay {total.to_money} by {due ?? "?"}"         // "pay 1,060.00 by 2027-04-07"
if !doc.iban.is_iban || !doc.number.is_digits { ... }

let invoice = read("data/invoices/hp-77812.pdf")     // PDF and Word read as text
let iban    = invoice.to_iban                        // checked (mod 97), or none
let orders  = OrderLine.from_csv(read("data/orders.csv"))   // typed rows, by column name
let biggest = docs.max_by(d => d.cents)
let (paid, open) = docs.partition(d => d.paid)          // Rust's iterators
for (i, f) in files.enumerate parallel 3 { ... }        // counted from 1
let verdict = { rule, detail, ok: false }               // field shorthand
let cents = lines.map(l => { let c = l.qty * l.unit_cents  c.to_money })   // block bodies
type Line {
  unit_price: Text   /// "1250.50": told to the model that fills a Line in
}
call write_file(path: "status.json", text: { state: "done", ...summary }.to_json) -> saved: Text
```

```
use tools { calc, word_count }

call calc(expression: "{quantity} * {unit_cents}") -> total: Text   // no model asked
task slogan -> line: Text { goal: "…" tools: [word_count] ensure line.words <= 5 }
```

**Code the model writes** (SPEC §3). With `run_python` the model works out
anything exact (a date, a difference, a percentage) in Python it writes; the
engine runs it confined (no network, an empty environment, limits on time
and memory, Linux) and gives back what it printed, or the traceback to
mend. In a task's checks, `worked_out` is what its tools answered, so a
figure the code printed counts as given:

```
use tools { run_python }

memo: Text = task recommend {
  goal: "… A figure the facts do not give, work out with run_python and write as it printed."
  tools: [run_python]
  ensure memo.numbers.all(n => facts.numbers.contains(n) || worked_out.numbers.contains(n))
}
```

**Time and background work** (SPEC §6). A workflow can start on a schedule,
beside another step, or as a run of its own.

```
schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner
schedule every 1d as owner with (topic: "yesterday")   // what the run is given

start note_for(email) -> job      // goes on beside what follows
post signups += count
await job -> note
spawn celebrate(Spike { day: day, signups: count }) -> child   // a run of its own
run welcome(name, company: "Atelier Nord") -> note             // values in order, or by name
```

**A run every morning on a mailbox** (SPEC §6, §11,
[`examples/desk`](examples/desk/main.spina)). Three things a production
workflow asks that are not about the model: items that fail alone, timers of
days, and a trace.

```
let handled = for t in open parallel 4 isolated as lost { ... }   // one email's failure does not stop the others
let report  = lost.map((n, why) => "{open.at(n).id}: {why}")      // (position, reason), told to those who decide
wait 3d                                                           // the run is parked on its journal, not a process asleep
```

```
spina trace run.jsonl --to http://localhost:4318 --service support-desk   # the run as OpenTelemetry spans
```

**Teams** (SPEC §8, [`examples/company`](examples/company/main.spina)). Several
workflows work towards one goal. One says what happened, others begin because
of it, and all read and move the same figures. Agents never talk to each other.

```
signal signup_spike: Spike

team {
  goal: "More people signing up"
  metric signups: Int = 0
  target signups >= 500
}

post signups += count                                   // in one workflow
if count > 100 { emit signup_spike(Spike { day: day, signups: count }) }

on signal signup_spike as marketing                     // in another
```

## A program over folders

Every `.spina` file under a program's directory is part of it; nothing is
imported. A file in a folder is a module, named by its path:

```
main.spina                    the program's top: model, agents, roles, main
workflows/email.spina         workflows::email
tasks/writing.spina           tasks::writing
tools/search/web.spina        tools::search::web
```

A file reads by its plain name what is declared in its own module or in any
folder above it, so everything in `main.spina` is visible everywhere. It
reaches anything else by its path. What a module declares is its own, and so
are the modules below it, unless it says `public`:

```
// tasks/writing.spina
public task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}"
  ensure note.contains(name)
}

task polish(t: Text) -> better: Text { ... }      // only tasks::writing and below

// workflows/email.spina
public workflow welcome_mail(name: Text, company: Text) -> Text {
  agent: here                                     // from main.spina, by its plain name
  on fail { notify owner "The welcome mail failed"  abort }
  run tasks::writing::welcome(name, company) -> note
  ...
}
```

Reaching `tasks::writing::polish` from `workflows::email` is refused, and the
error says to mark it `public`. A folder with a `main.spina` of its own is
another program and is not read. [`examples/project`](examples/project/) is
laid out this way.

## Running for real

**Keys** live in a `.env` file beside the program, never in the program.
`spina doctor <program>` lists the keys a program needs and says which are
missing.

**Commands**

| Command | What it does |
|---|---|
| `spina new <name>` | a program to start from |
| `spina check <program>` | what the compiler refuses, with the reason |
| `spina test <program> [--holes fail\|off\|ask]` | plays the tests written in Spina, then says which wrong results each task's checks would let through; `ask` puts them to the program's judges, for real |
| `spina explain <program> [--test NAME] [--task NAME] [--unsaid yes]` | what the program leaves to the engine, then what each agent is sent, word for word, as the tests play it: the task as the engine words it, the shape it hands in, what it is told after a refusal |
| `spina plan <program>` | the plan, its addresses and its fingerprint |
| `spina run [program] [workflow] [name=value…]` | plays a workflow; `name=@file` gives the text of a file; `--journal` keeps the run so it can resume, `--background yes` returns at once, `--view tree\|lines` the live tree (the default in a terminal) or one line an event, `--stream yes` the models' answers as they come (`thinking`: their thinking too; one line an event then) |
| `spina answer <journal> <ask> <answer> --as <role>` | a person's answer to a waiting question |
| `spina cancel <program> <journal> --as <role>` | tells a run to stop; `--reason`, and `--spawned yes` for the runs it began |
| `spina status <journal>` | where a run stands, who is awaited, what it cost |
| `spina audit <program> <journal>` | whether the whole plan was played |
| `spina trace <journal> [--to URL] [--out FILE]` | the run as OpenTelemetry spans (OTLP/JSON, `gen_ai.*` attributes): printed, written, or sent to a collector; `spina run --trace URL` sends it when the run ends |
| `spina history <journal>` | the points a run can go back to: each step that ended, each question, each round |
| `spina fork <program> <journal> --to NEW --at N` | a new run of the run as it stood after event N, or with `--set STEP=JSON` a step's result changed; played on, it asks only what comes after |
| `spina serve <program>` | the HTTP server, which also fires schedules; `--stream yes` sends the models' answers on the owner's feed as they come |
| `spina schedule <program>` | when each schedule fires next |
| `spina team <program>` | the team's goal and figures |
| `spina emit <program> <signal> --as <role>` | a signal from outside |
| `spina migrate <program> <journal> [--as ROLE] [--dry-run yes]` | carries a parked run over to the program as it is now, when what it waits for is in it and compatible (a run otherwise finishes on the version it began on, kept beside its journal) |
| `spina versions <program> [--runs DIR]` | the versions runs are on, how many runs each has; `spina versions prune` removes those no run needs |
| `spina fmt <program>` | one layout for every program |
| `spina analyze <program>` | every error at once, then what is legal but probably not meant; `--json yes` for a tool |
| `spina lsp` | the same, as a language server for an editor |
| `spina doctor <program>` | the keys and addresses this machine must hold, and the model servers it needs |
| `spina models` | the models a program can name: `hub::text::qwen_0_5b`, … |
| `spina prepare <program>` | builds the servers of its models and fetches the models, ahead of the first run |
| `spina tools lock <program>` | writes `tools.lock`: each MCP tool as its server describes it today |
| `spina tools check <program>` | whether a locked tool has changed on its server |
| `spina docker <program>` | writes a `Dockerfile`, a `.dockerignore` and a `compose.yaml` beside the program |

**The server** (SPEC §12). An application starts runs, follows them and answers
their questions over HTTP. Set `SPINA_TOKEN` to require a token.

```bash
spina serve examples/outreach --port 7700 --runs runs/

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
```

[`examples/outreach`](examples/outreach/) is the complete program behind this:
several files, Markdown prompts, seven tests. It points its tools at local
addresses (`127.0.0.1:7801`, `:7802`); replace them with your own.

**Open to the outside** (SPEC §12). The routes above are the owner's. A door
for others is written in the program, on the workflow it opens:

```
workflow main(goal: Text, seller: Text = "Atelier Nord") -> Outreach {
  expose "/sdr" as client {
    key:     SDR_KEY                        // or  open: yes
    limit:   30 per hour
    origins: ["https://app.example.com"]
  }
  access { run: [owner, client]  decide: [owner] }
  …
}
```

The agent behind `main`, with its tools, tasks and checks, now answers at
`/sdr`, and every caller acts as `client`, whatever it sends. Every exposed
workflow of every Spina program is called the same way (the contract is
named `spina.endpoint/1`), over REST or one WebSocket:

```bash
SDR_KEY=s3cret spina serve examples/sdr --port 7700

curl localhost:7700/.well-known/spina.json           # what this server exposes
curl -H "Authorization: Bearer s3cret" localhost:7700/sdr               # what /sdr takes and answers
curl -H "Authorization: Bearer s3cret" localhost:7700/sdr/openapi.json  # the same, as OpenAPI 3.1

curl -X POST "localhost:7700/sdr?wait=20" -H "Authorization: Bearer s3cret" \
  -H "Idempotency-Key: order-118" \
  -d '{"inputs": {"goal": "Forge Sud, they make bikes"}}'
# -> 201 {"id": "e…", "state": "running" | "waiting" | "done" | "failed" | "cancelled",
#         "result": …, "asks": […], "said": […], "usage": {…}}

curl    -H "Authorization: Bearer s3cret" "localhost:7700/sdr/runs/e…?wait=20"   # held until it moves
curl -N -H "Authorization: Bearer s3cret" localhost:7700/sdr/runs/e…/events      # as it happens
curl -X POST -H "Authorization: Bearer s3cret" localhost:7700/sdr/runs/e…/answers \
  -d '{"ask": "1.2", "answer": "approve"}'           # what the run asked its caller
curl -X DELETE -H "Authorization: Bearer s3cret" localhost:7700/sdr/runs/e…      # the caller stops its run
# ws://localhost:7700/sdr/socket carries all of it: auth, start, events, answer, cancel
```

A caller sees its run's state, result, the workflow's own `say`, and the
questions put to its role. It never sees the steps, the prompts or another
caller's run. The inputs are checked before a run exists; the same
`Idempotency-Key` never begins two runs; the limit answers `429`.

**A remote agent** (SPEC §2) is the other side of that door: an agent of
this program that is a workflow exposed by another.

```
agent sdr(seller: Text) {
  provider: remote
  url:      SDR_URL       // http://…/sdr
  key:      SDR_KEY
  on fail { retry 1  escalate to writer(seller)  notify owner "No message"  abort }
}

out: Outreach = task reach {
  by:   sdr("Atelier Nord")     // or a local agent: who does a task is a value
  goal: "Qualify {company} and draft the first message to it."
  ensure out.message.contains(company)
}
```

The task goes over whole, is done there, and its answer is held to this
task's type and `ensure`s like a local model's. A failure there is a failed
attempt here, and the `on fail` is played. A task that stops waiting (its
`timeout`, or this run told to stop) tells the other side to stop the run
it began there.
[`examples/sdr`](examples/sdr/) and [`examples/handoff`](examples/handoff/)
are the two sides.

**From Rust.** Spina is also a crate: `Program::load`, `Program::test`,
`Engine`, `spina::answer`, `spina::status`. In a `build.rs`,
`spina::build_check("flows")` makes `cargo build` fail when a program is
refused or one of its tests fails.

**The analyzer** (SPEC §13). `spina check` is the compiler's verdict and stops
at its first pass that objects. `spina analyze` is for writing: every error
the passes can still find, each with a code, the line and the characters it
is about; then, on a program that compiles, what is probably a slip.

```
warning[unused]: `extra`, an input of fn `twice`, is never read
  --> main.spina:16:18
    16 | fn twice(n: Int, extra: Int = 0) -> Int = n * 2
       |                  ^^^^^

warning[open-door]: `/desk` is open to anyone and has no `limit`: nothing bounds what a caller may have workflow `main` begin
  --> main.spina:20:11
    20 |   expose "/desk" as visitor { open: yes }
       |           ^^^^^
```

It finds what is declared and never used, inputs and `let`s nothing reads,
conditions that are always the same, a key pasted into the program or sent
over plain http, an open endpoint with no limit, and workflows no test
plays. `--json yes` gives the same to a tool, and `--deny warnings` fails a
build on them.

**In the editor.** `spina lsp` is the analyzer as a language server: the
remarks appear as the text is typed, with hover, go to definition, find
references, rename, an outline, formatting and completion. A name is found
the way the compiler finds it, so renaming the field `title` leaves the
`let` and the word of the same letters alone, and follows the field into
the other files, the `{...}` of a prompt and the values a test hands in. A
step is renamed with what tests say of it, a metric where it is posted and
read, a set of tools in `tools.lock` too. A rename is tried first: the
program is read again under the new name, and one the compiler would refuse
is not offered. What is offered while typing fits the place: after
`lead.`, the fields and methods of a `Lead`; after `agent:`, the agents;
at the beginning of a line of a test, the words a test begins with.
[`editors/vscode`](editors/vscode/)
colours `.spina` files, gives them their icon and starts the server; its
README says how to do the same in Neovim and Helix.

## In a container

The engine is one image, a program is another on top of it (SPEC §13).

```bash
docker build -t spina .                    # the engine, once, from this repository
docker run --rm -v "$PWD/examples/hello:/app" spina run /app name=Ana

spina docker my-program/                   # writes Dockerfile, .dockerignore, compose.yaml
cd my-program && docker compose up --build # serves it on :7700, runs kept in a volume
```

The program's image is not built if the compiler refuses the program or one
of its tests fails: both are played during the build, with no model and no
network. Keys and addresses are given to the container when it starts and
never copied into the image; `.env` stays out of it. Runs live in a volume,
so a container that replaces another resumes what was in progress and keeps
the questions people have yet to answer. Two things to know:

- What a program reaches on `127.0.0.1` is not there inside a container.
  Write the address as a variable (`url: MODEL_URL`) and give it to the
  container; `spina docker` names the addresses that are in that case.
- Set `SPINA_TOKEN`: the server listens beyond the container.

One run and no server: `docker run --rm -e ANTHROPIC_API_KEY my-program run /app name=Ana`.

## What the engine protects

The engine runs where keys are, and its journals hold customers' words
(SPEC §3, *What the engine fetches, sends and keeps*).

- **What it downloads is what was named.** Build tools, model-server sources
  and models are fetched at a pinned version and checked against a SHA-256 or
  a commit hash; a model comes from the commit the hub listed it at and is
  kept only if it is the file the hub holds. `spina models lock` writes a
  `models.lock` beside the program, so that a repository that changes under
  it changes nothing that runs.
- **A key goes where the program addressed it.** To `https://` or to this
  machine; never in the clear to another machine, never after a redirect, and
  never into a journal or an error: its value is replaced by `[secret:NAME]`.
- **Journals are private, and as short-lived as the policy says.** Created
  `0600`; `policy { keep journals 90d  redact emails, cards after 7d }` and
  `spina prune` delete finished runs and take personal data out of them.
- **The server is not a page's to use.** Without a `SPINA_TOKEN` it answers
  the programs of this machine and no browser page, and it will not listen
  beyond this machine without one (`--open yes` says it is meant).

`deny.toml` holds the crates the engine may be built from (`cargo deny
check`, run in CI).

## How far it has been pushed

Real models, a real MCP server and injected faults, all recorded in
[`stress/README.md`](stress/README.md) with the way to run it again.

| Campaign | Runs | Result |
|---|---|---|
| 14 Claude models, from the newest to the smallest Haiku, with the engine killed 312 times | 1,143 | 1,136 finished; no duplicate among 1,640 ledger writes |
| Teams, signals and shared figures, Haiku 5.5 and 4.5, 20 of them with faults | 58 | 58 as expected, after one fix (48 before it) |
| `api` tools, `call`, open tasks, approvals and limits, with faults, Haiku 5.5 | 40 | 40 finished with the right result |

The first pass of the first campaign is worth knowing about: all fourteen
models failed it. The engine refused their results without saying which check
had failed or what it had measured. The fault was the engine's, and it now
tells the agent its checks up front and the measured values on a refusal.

Six independent code reviews found defects that the tests had missed, among
them a failure that told nobody and a reader that truncated a file it was only
meant to read. Each fix landed with a test where one could be written. The
suite is about a hundred tests, and there is no CI yet.

## What it does not do yet

- **Schedules fire only while `spina serve` is up.** What was due while it was
  down is not made up for.
- **No TLS in the server.** Put it behind a proxy.
- **Roles are announced, not proved.** The server checks the token; the calling
  application says who is acting.
- **Money is limited by the policy only.** A workflow's own `budget` is still
  in credits and time.
- **An open task needs every candidate to pass** before one is picked.
- **In a test, a spawned or signalled workflow is recorded, not played.**
- **A judge is as good as its model.** On this machine, models under 3B
  were not good judges (one said yes to every wrong result it was shown):
  `spina test --holes ask` measures the one a program has.

SPEC §14 has the full list.

## In this repository

| Path | What is there |
|---|---|
| [`SPEC.md`](SPEC.md) | the language reference |
| [`examples/start`](examples/start/) | a first agent: a model from Hugging Face, run on this machine |
| [`examples/hello`](examples/hello/) | computing and printing, no agent |
| [`examples/welcome`](examples/welcome/) | the same note with a hosted model and a person's yes |
| [`examples/chain`](examples/chain/) | three calls in a row, in three lines: the short way to ask an agent |
| [`examples/report`](examples/report/) | large texts: a document read in pieces, a prompt kept in a file, a report held to its plan |
| [`examples/brief`](examples/brief/) | a brief from a page of notes: facts read, a plan, sections written side by side, a lead and a title. Eight model calls, the program played and killed for real in `compare/` |
| [`examples/tour`](examples/tour/) | every construct on this page, in one program |
| [`examples/verified`](examples/verified/) | tools under contract, with their lock |
| [`examples/inbox`](examples/inbox/) | a mailbox whose mail cannot reach a tool that acts: untrusted text, `acts`, `require`, `limit total` |
| [`examples/small`](examples/small/) | a workflow written for the smallest models |
| [`examples/triage`](examples/triage/) | `enum`, `fn`, `match` and `?`: a desk that sorts what comes in |
| [`examples/outline`](examples/outline/) | a type that holds itself, `Page<T>`, a tuple, methods and a trait: an outline measured by the program |
| [`examples/agents`](examples/agents/) | several agents in one workflow, each with its inputs and its own `on fail` |
| [`examples/variants`](examples/variants/) | the same work on several models: agents that start from one another, and one eval made into three |
| [`examples/machine`](examples/machine/) | files, programs and a model from the hub |
| [`examples/studio`](examples/studio/) | a voice memo heard, answered, read aloud and given a picture: four small models, each of a kind |
| [`examples/sdr`](examples/sdr/) | an agent exposed to the outside at `/sdr`, over REST and a socket |
| [`examples/handoff`](examples/handoff/) | a task handed to a remote agent, with a local one behind it |
| [`examples/project`](examples/project/) | a program over folders: workflows, tasks and tools as modules |
| [`examples/outreach`](examples/outreach/) | a complete program in several files |
| [`examples/company`](examples/company/) | a team: signals, shared figures, a goal |
| `src/parser.rs`, `src/check.rs`, `src/types.rs` | from text to a checked program |
| `src/plan.rs`, `src/runtime.rs`, `src/journal.rs`, `src/audit.rs` | the plan, the engine, the journal, the proof |
| `src/live.rs` | real models, MCP servers, HTTP APIs |
| `src/catalogue.rs`, `src/hub.rs`, `src/serve_local.rs` | the models a program can name, fetching one, serving it on this machine |
| `src/server_build.rs`, `src/tools.rs` | building a model's server the machine does not have, once; the build tools the engine fetches for itself |
| `src/media.rs` | models that hear, speak and draw: the three requests, and the files they make |
| `Dockerfile`, `src/container.rs` | the engine's image, and what `spina docker` writes for a program |
| `src/serve.rs`, `src/schedule.rs`, `src/board.rs` | the server, schedules, the team's figures |
| `src/endpoint.rs` | what an exposed workflow answers: the card, OpenAPI, the socket's frames |
| `src/flow.rs` | where each agent value goes, and whether its failure would be heard |
| `src/taint.rs` | where text from outside goes, and the tools that act it must not reach |
| `src/analyze.rs`, `src/lsp.rs` | the analyzer, and the language server that speaks for it |
| `src/names.rs` | where a name is written, and the changes that give it another (find references, rename) |
| `src/offers.rs` | what could be written at a place (completion) |
| `src/testing.rs` | the tests written in Spina |
| [`stress/`](stress/README.md) | the test bench for real models, and its results |
| [`compare/`](compare/README.md) | five published agent workflows in four versions (the published Python, Spina's short forms, Python with checks, Spina with checks), each played for real on two models and marked the same way: what was right, what it cost, and what readers new to the language could and could not read in it |
| [`compare/complex/`](compare/complex/README.md) | one workflow of real size (eight quotes, a policy, a review loop, a manager asked twice) in Spina, Python and LangGraph, played sixty times and killed thirty: what each got right, what it cost, how much code the requirements took, and what went wrong while writing it |
| [`compare/race/`](compare/race/README.md) | the same workflow written by three agents from one spec, each alone, in Spina, Python and LangGraph: who handed in first, how each program did when played forty times by a harness it never saw, and what each agent found while writing; then the Spina program tuned with `run_python` and `worked_out`, right in 20 runs of 20 with thinking on and with it off |
| [`editors/vscode`](editors/vscode/) | syntax colouring and the file icon |

```bash
cargo test      # the examples' tests and the language's edge cases
```
