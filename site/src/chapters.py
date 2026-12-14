from lib import *
import diagrams as D

CH = []
def chapter(id_, title, short, lede, body):
    md = "## %s\n\n%s\n\n%s\n" % (title, mdtext(lede), "\n\n".join(getattr(x, "md", "") for x in body))
    CH.append(dict(id=id_, title=title, short=short, lede=lede, body="".join(body), md=md))

# ------------------------------------------------------------------ 1 install
chapter("install", "Install", "Install", "Get the `leash` command on your PATH: one line on Linux, or a build from the repository.", [
 h3("installer", "The installer"),
 p("The script finds your system, downloads the matching archive from the [latest release](https://github.com/nooticr/leash/releases/latest), checks its SHA-256 against the release's `SHA256SUMS`, and puts `leash` in `~/.leash/bin`. It also adds that folder to your `PATH` (pass `--no-modify-path` to skip); in the terminal you installed from, run `. ~/.leash/env` or open a new one."),
 code("shell", "bash", "curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh"),
 p("The release holds Linux x86_64 today (a static binary that runs on any distribution). macOS, Windows and Linux ARM follow; until then, build from the repository."),
 h3("from-source", "From the repository"),
 p("Leash is written in Rust and builds with `cargo`. From a checkout of the repository:"),
 code("shell", "bash", "cargo install --path .          # puts `leash` on your PATH\nleash help                      # every command"),
 h3("first-run", "What the first run fetches"),
 p("A workflow that asks nothing of an agent needs no agent, no key and no network. A workflow that uses a model on this machine needs two things, and the engine fetches both the first time and keeps them:"),
 ul(["the model, from Hugging Face, at a pinned commit and checked against a SHA-256;",
     "the model's server, [llama.cpp](https://github.com/ggml-org/llama.cpp)'s `llama-server`. A `llama-server` already on the machine is used as it is. Otherwise the engine builds one, and fetches its own CMake and compiler if the machine has none."]),
 code("shell", "bash", "leash prepare examples/start    # do that waiting ahead of the first run\nleash doctor  examples/start    # the keys and servers this program needs, and which are missing"),
 h3("keys", "Keys"),
 p("Keys live in a `.env` file beside the program, never in the program. A line is `NAME=value`. `--env-file FILE` wins over both the environment and `.env`. `leash doctor <program>` lists the keys a program names and says which are missing."),
 code("examples/welcome/.env", "text", "ANTHROPIC_API_KEY=…"),
])

# ------------------------------------------------------------------ 2 quick start
chapter("quick-start", "Quick start", "Quick start", "Make a program, test it, run it, answer a question it asks, and check that every step was played.", [
 h3("hello", "A program with no model"),
 code("shell", "bash", "leash new hello          # a program to start from\nleash test hello         # plays its test: no model, no key, no network\nleash run  hello         # plays `main`: Hello, world!\nleash run  hello name=Ana"),
 p("`leash new` writes `hello/main.leash`. Its comments are trimmed here:"),
 code("hello/main.leash", "leash", '''// A Leash program. `leash run` plays the workflow named `main`.
workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}

test "it greets whoever it is given" {
  run main(name: "Ana")
  expect done
  expect result == "Hello, Ana!"
}'''),
 h3("first-agent", "A first agent"),
 p("`--agent` makes a program that asks a model, with a test that needs no key."),
 code("shell", "bash", "leash new note --agent anthropic    # or: --agent local\nleash test note                    # passes at once: scripted answers"),
 p("[`examples/welcome`](#welcome-example) is the same idea with a person's yes before the note is sent. It is the program the rest of this page keeps coming back to."),
 h3("welcome-example", "The welcome example"),
 code("examples/welcome/main.leash", "leash", '''agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

use roles { owner }

workflow welcome(name: Text, company: Text) -> Text {
  agent: writer
  on fail {
    retry 2
    ask owner "The note is not getting there" { retry | provide | abort }
  }

  note: Text = task draft {
    goal: "A two-sentence welcome note for {name}, who just joined {company}"
    ensure note.contains(name)   else "the note names the person"
    ensure note.words >= 8       else "two sentences, not a name"
    ensure note.words <= 40      else "at most forty words"
  }

  ask owner -> ok: Approval { label: "Send this note?" show: note }

  ensure note.exists
  return note
}'''),
 h3("plan", "The plan comes first"),
 p("The compiler turns the program into a fixed plan. Every step has an address, and the plan has a fingerprint. A run refuses to continue on a program whose plan changed."),
 code("leash plan examples/welcome", "bash", "leash plan examples/welcome"),
 code("output", "out", "plan 76222b476381\n1               welcome                    workflow  \n1.1               draft                    task      tools=[] ensure x3\n1.2               ok                       ask       owner decides"),
 h3("run-it", "Run it, answer it, prove it"),
 p("The journal is the run. Kill the process at any point and the same command resumes it: steps already played are not played again."),
 code("shell", "bash", '''leash test examples/welcome     # 1 test, 0 failed: no model, no network

leash run examples/welcome name=Ana company="Atelier Nord" --journal run.jsonl
                                               # stops at 1.2: the owner is asked
leash answer run.jsonl 1.2 approve --as owner
leash run examples/welcome --journal run.jsonl # picks up where it stopped
leash audit examples/welcome run.jsonl         # was the whole plan played?'''),
 p("In a terminal, `leash run` draws the run as its plan, a tree of every step, kept up to date as it goes. A question opens in the tree where it was asked and is answered right there. In a pipe or a log, or with `--view lines`, the run is one line per event."),
 code("shell", "bash", "leash status .leash/runs/main-20261213-104711.jsonl   # where a run stands, who is awaited, what it cost\nleash status run.jsonl examples/welcome --watch yes   # kept up to date until it ends"),
 note("**Exit codes.** `0` done, `2` waiting for a human, `3` cancelled, `1` failed or refused."),
])

# ------------------------------------------------------------------ 3 agents
chapter("agents", "Agents and models", "Agents & models", "An agent is a model behind a provider. It does the work inside a step. It cannot choose the next step or declare itself done.", [
 h3("hosted", "A hosted model"),
 p("`provider` is `anthropic`, `openai` (any compatible server, local models included), or `http`. Two more are for the engine's own models and for other Leash programs: `local` and `remote`. A key is the name of a variable, read from the environment or `.env`."),
 code("agent with a price", "leash", '''agent worker {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  price { input: "0.10" output: "0.50" currency: USD }   // per million tokens
}'''),
 p("A `price` is what lets the policy limit money: every agent needs one in that currency."),
 h3("local", "A model on this machine"),
 p("`provider: local` runs an open model through llama.cpp on this machine. The engine downloads the model once, starts its server when the run needs it, and stops it when the run is over."),
 code("examples/start/main.leash", "leash", '''// The model: fetched once, then read from a cache on this machine.
let model = await hub::text::qwen_0_5b

agent here(company: Text) {
  provider: local
  model: model
  system: "You write for {company}: short, warm, and never more than asked."
  on fail {
    retry 2
    notify owner "The note for {company} did not get there"
    abort
  }
}'''),
 code("shell", "bash", "leash test examples/start       # 1 test, 0 failed\nleash run  examples/start       # first time: builds the server (a few minutes), downloads ~0.5 GB"),
 h3("catalogue", "The catalogue"),
 p("A model is named from a small catalogue of open models that run on a laptop: Qwen, Gemma 3 and 4, Phi-3 and Phi-4, Llama 3.2, SmolLM2. `leash models` lists it. An editor offers it after `hub::`. A model not in the catalogue is written out by its Hugging Face repository."),
 rows([
   ("hub::text::qwen_0_5b", "Qwen2.5, 0.5B. The smallest that follows an instruction.", "491 MB"),
   ("hub::text::qwen_3b", "Qwen2.5, 3B. Tools and longer results.", "2.1 GB"),
   ("hub::text::qwen3_4b", "Qwen3, 4B. The most able of the list on a machine without a graphics card.", "2.5 GB"),
   ("hub::text::smollm_360m", "SmolLM2, 360M. To try a workflow end to end in seconds.", "386 MB"),
   ("hub::text::gemma4_e4b", "Gemma 4 E4B. A system role; thinks when let.", "5.0 GB"),
 ], "cmds"),
 code("other kinds of model", "leash", '''agent other  { provider: local  model: hub::text("bartowski/Llama-3.2-1B-Instruct-GGUF", "Q4_K_M") }
agent ear    { provider: local  model: hub::speech_to_text::whisper_tiny }
agent voice  { provider: local  model: hub::text_to_speech::tiny_voca }
agent brush  { provider: local  model: hub::text_to_image::sdxs }'''),
 p("The path says what the model does: answer in words, write down a recording, read a text aloud, draw. Each kind is served by its own open server (llama.cpp, whisper.cpp, stable-diffusion.cpp), which the engine starts, stops and builds the first time. `leash models lock` writes a `models.lock` so that a repository that changes under a model changes nothing that runs."),
 h3("inputs", "Inputs, several agents, and one agent from another"),
 p("An agent takes inputs, as a workflow does. A workflow can name several agents; the first does every task that names nobody. An agent can carry its own `on fail`. An agent is also a value of type `Agent`, handed to a workflow or chosen by a task."),
 code("examples/variants", "leash", '''agent qwen from haiku {            // everything else is Haiku's
  provider: local
  model:    hub::text::qwen3_1_7b
  key:      none                   // `none`: say nothing, whatever the base says
  price:    none
}'''),
 p("An agent can say what its model holds and cannot do (`context: 4096`, `tools: none`). A turn that cannot fit is not asked, and goes up to the agent behind it."),
 h3("inferentia", "AWS Inferentia"),
 p("llama.cpp does not use an Inferentia chip. On an `inf2` instance the chip is reached through AWS's Neuron SDK and a server built on it, vLLM for Neuron, which speaks the OpenAI protocol. That server is started once and kept running, apart from the program, because loading a compiled model onto the chip takes minutes. The agent names its address:"),
 code("agent for a Neuron server", "leash", '''agent small {
  provider:   openai
  url:        "http://127.0.0.1:8000/v1"
  model:      "Qwen/Qwen3-4B"          // the name the server serves it under
  tool_calls: json
  thinking:   off
  max_tokens: 1024
}'''),
 ul(["`model` is the name the server serves. vLLM answers 404 for any other.",
     "A model compiled for Neuron has a fixed length, often 2048 or 4096 tokens, prompt and answer together. Give `max_tokens`, keep `max_turns` low, and give a task little to read.",
     "AWS keeps models compiled ahead of time: Qwen3 (0.6B to 8B), Qwen2.5, Llama 3, Granite 3.1, SmolLM3, Phi-3 mini. Gemma is not among them."]),
 h3("remote", "A remote agent"),
 p("`provider: remote` is a task handed to a workflow that another Leash program exposes. The answer is held to this task's type and `ensure`s like a local model's, and a failure there is a failed attempt here. [`examples/sdr`](#expose) and `examples/handoff` are the two sides."),
])

# ------------------------------------------------------------------ 4 tasks
chapter("tasks", "Tasks and ensure", "Tasks & ensure", "A task is done when its checks pass. The agent's word does not count.", [
 h3("task", "A task"),
 p("A task has a goal, the tools it may use, and its checks. It hands in a value of a declared type."),
 code("examples/start/main.leash", "leash", '''use tools { word_count }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  tools: [word_count]
  ensure note.contains(name)               else "the note names the person"
  ensure note.contains(company)            else "it names the company"
  ensure note.words <= 30                  else "at most thirty words"
  ensure note.lower.contains("welcome")    else "it welcomes them"
}'''),
 h3("ensure", "ensure: what \"done\" means"),
 p("The engine runs every `ensure` itself. If one fails, the engine refuses the result, tells the agent what it measured, and the agent tries again. After the tries are spent, `on fail` plays. A check is an expression, a call the engine makes itself (`check fetch_page(…)`), or a judge."),
 fig(D.ensure_loop(), "The loop of a task. The agent never decides that it is done.", wide=True),
 ul(["The compiler refuses a task written out with no `ensure`, and one that rests on a judge alone.",
     "A result that is the task said again (the goal or one of its checks handed back) is refused by the engine.",
     "A run that ends `done` on a text no check read says so at its end, and fails on request with `--unchecked fail`. The line `unchecked: ok` silences it."]),
 code("a check that calls a tool, and a named rule", "leash", '''rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")

task research -> fact: Text {
  goal:  "One fact about {who.company}, from https://{who.company}.example/about"
  tools: [fetch_page]
  ensure check fetch_page(url: "https://{who.company}.example/about").contains(fact)
}'''),
 h3("short", "The short form"),
 p("A task written as a call has its goal where its name would be. It is held to its type and to having something in it, and is reported as held to nothing more. Braces after the goal take what any task takes."),
 code("examples/chain", "leash", '''agent writer { provider: local  model: hub::text::qwen_3b }

main(report: Text) {
  let figures = task "The figures of this report, one a line:\\n{report}"
  let sorted  = task "These lines, the largest figure first:\\n{figures}" {
    ensure sorted.lines.len == figures.lines.len
  }
  return task "A markdown table of:\\n{sorted}"
}'''),
 p("A program with one agent need not name it. One that writes no `on fail` gets three attempts, then fails with its reason and tells whoever started the run."),
 h3("open-tasks", "Open tasks, fixes, small models"),
 code("several candidates, one kept", "leash", '''task draft -> line: Text {
  goal:    "An opening line for {first}, built on this fact: {fact}"
  tools:   []
  explore: 3
  pick:    "the most specific to the company"
  ensure brief(line, 25)
  ensure line.contains(first)
}'''),
 p("`fix:` repairs a result before it is checked, for example `fix: line.first_words(5)`. A type can be one of a few texts (`type Kind = \"billing\" | \"bug\" | \"question\"`), which small models answer well."),
 h3("holes", "What the checks would let through"),
 p("A check holds what it reads and no more. `note.contains(name)` alone is passed by \"Ana\". So `leash test` also plays wrong results against each task's checks and says which would pass."),
 code("output of leash test", "out", "checks that would let a wrong result through (...):\n  welcome/draft\n      `note` would pass as its input `name` given back (Ana)"),
 p("`ensure note.words >= 8` closes that one. `--holes fail` makes an open hole a failure, for CI. `--holes ask` puts them to the program's judge, for real."),
 note("**Judges.** What a text means takes a model: `ensure judge \"...\"`. On the machine the authors tried, models under 3B were not good judges. `leash test --holes ask` measures the one a program has."),
 h3("explain", "Nothing the agent is told is hidden"),
 p("`leash explain` plays the tests and prints each turn as the engine made it: the message word for word, the shape the model is held to, and what a refusal adds to the next attempt. It begins with what the program leaves to the engine and no line of it says: who does a task, what holds its result, what happens when it fails."),
])

# ------------------------------------------------------------------ 5 tools
chapter("tools", "Tools", "Tools", "A tool comes from an MCP server or a plain HTTP API. It is written like a function: what it takes, what it answers, and the words the agent is told about it.", [
 h3("mcp", "An MCP server"),
 code("tools from an MCP server", "leash", '''tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of a site."
}'''),
 h3("api", "An HTTP API"),
 code("api tools", "leash", '''api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool find_contact(email: Text) -> Contact     get "/contacts/{email}"       "Find a contact by its email."
  tool add_note(id: Int, body: Text) -> Text once   post "/contacts/{id}/notes"   "Add a note to a contact."
}

type Contact { id: Int, name: Text, company: Text }'''),
 p("`once` marks a tool that must not run twice. Every tool call carries a stable key, so a service can refuse to do the same thing twice, even if the run is killed and resumed."),
 h3("call", "Using a tool without a model"),
 p("`call` uses a tool directly. No model turn is spent."),
 code("call and use", "leash", '''use tools { calc, word_count }

call find_contact(email: email) -> who: Contact
call calc(expression: "{quantity} * {unit_cents}") -> total: Text'''),
 h3("engine-tools", "Tools the engine brings"),
 p("Exact arithmetic (`calc`), word and character counts, cutting a text to a length, files kept to the program's directory (`read_file`, `write_file`, `find_files`, `grep`), and programs of the machine when they are listed, run without a shell. No server, no key, no lock. Every model task is offered `calc` without asking. With `run_python` the model writes Python and the engine runs it confined: no network, an empty environment, limits on time and memory, Linux."),
 code("the machine", "leash", "use tools { read_file, write_file, find_files, grep }\ntools cli { allow: [git] }"),
 h3("verified", "Verified tools"),
 p("A tool gets a contract in the program. The agent reads the program's words for it, never the server's, and arguments and answers are held to its types. `leash tools lock` records what each MCP server says of its tools, and a run does not begin if that changed."),
 code("examples/verified", "leash", '''tools web {
  url: "http://127.0.0.1:7900/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of a company's site."
}

policy { only verified tools }'''),
 code("shell", "bash", "leash tools lock  examples/verified    # writes tools.lock\nleash tools check examples/verified    # has a locked tool changed on its server?"),
 p("With `only verified tools` the compiler refuses any tool without a contract, a test that calls it, and a lock entry."),
 h3("untrusted", "Text from outside"),
 p("A customer's mail may tell a model what to do. The program says what it does not trust (`Text untrusted`), what its tools do (`acts`, `once`, `post`) and what a call may hold (`require`). The compiler follows the text: a tool that acts is refused a value the mail reached."),
 code("examples/inbox", "leash", '''type Mail { id: Text, from: Text, body: Text untrusted }

tool refund(order: Text, cents: Int) -> Text once post "/refund" "Refund an order."
  require cents > 0 && cents <= 20000   else "a refund is at most 200.00"

policy {
  approve tool_call shop.refund by owner
  limit total shop.refund.cents to 50000
}'''),
])

# ------------------------------------------------------------------ 6 workflows
chapter("workflows", "Workflows", "Workflows", "The order of the text is the order of execution. Loops, branches and nested workflows are all on the plan before anything runs.", [
 h3("run-step", "Steps in order"),
 p("`let`, `say`, `task`, `ask`, `call` and `run` are steps. `run` plays another workflow as one step. Both branches of an `if` are in the plan. The one played is decided by a value and written to the journal."),
 code("if and match give a value", "leash", '''tone = if line.words > 15 { yield "long" } else if line.words > 8 { yield "medium" } else { yield "short" }

verdict = match report.outcome {
  Sent(to, at) => {
    task thank -> t: Text { goal: "Thank {to}"  ensure t.exists }
    yield "thanked {t}"
  }
  Bounced(reason, _) => { yield "bounced: {reason}" }
  Skipped            => { yield "nothing" }
}'''),
 p("A `match` that leaves a value with no arm is refused by the compiler."),
 h3("loops", "Loops"),
 code("for, in parallel", "leash", '''contacts = for lead in leads parallel 5 {
  workflow one_contact -> contact: Contact { … }
  yield contact
}'''),
 p("With `parallel N`, up to N items run at once. Results are gathered in the order of the list. An item waiting for a person does not hold the others back. A failure stops the loop, unless it is `isolated`."),
 code("different steps side by side", "leash", '''parallel {
  task summary -> s: Text { … }
  task tags    -> t: List<Text> { … }
  run enrich(lead) -> extra
}'''),
 h3("isolated", "isolated: items that fail alone"),
 p("A mailbox of fourteen emails should not stop at the fifth because one reply never got past its checks. `isolated as name` makes each item a run of its own as far as failure goes."),
 code("examples/desk", "leash", '''let handled = for t in open parallel 4 isolated as lost {
  task reply -> text: Text { … on fail { retry 2  notify owner "{t.id} is left for a person"  abort } }
  yield text
}
let report = lost.map((n, why) => "{open.at(n).id}: {why}")      // (position, reason)'''),
 ul(["An item that fails is set aside. The others go on. Its own `on fail` still plays first, so the people it names are told.",
     "`handled` holds what the other items yielded, in order. `lost` holds the position of each failed item, from 1, with its reason.",
     "Each failure is on record (`item.failed`) and one `notify.sent` goes to those who decide.",
     "What belongs to the run is not set aside: a `limit turns` or `limit money` reached, or a run told to stop."]),
 h3("repeat-until", "repeat until"),
 p("`repeat up to N until …` runs at most N rounds. The condition is read at the end of each round. If it still does not hold after the last round, the workflow fails. Each round's tasks are told the condition, the round number, and what every earlier round produced."),
 code("a bounded loop", "leash", '''code = repeat up to 4 until verdict.evaluation == "PASS" {
  let attempt: Attempt = task "Write it: {job}"
  let verdict: Verdict = task "Evaluate this code: {attempt.response}"
  yield attempt.response
}'''),
 p("`repeat until …` with no `up to` ends the first time the condition holds, after one round or a thousand. What carries a value from one round to the next is `previous(name)`. It is none the first time."),
 code("a loop with no ceiling of its own", "leash", '''reached = repeat until n == 1 {
  let n = collatz(previous(n) ?? start)     // `previous(n)` is none the first time
  yield n
}'''),
 p("There is no `while`. A `repeat until` over a value carried with `previous` is a `while` that can end. How such a loop is held is in [Turing complete, and its limits](#limits)."),
 code("a chain: each item works on the one before", "leash", '''made = for step in steps {
  task apply -> out: Text { goal: "{step}:\\n\\n{previous(out) ?? text}" ensure out.exists }
  yield out
}
return made.last ?? text'''),
 h3("background", "Not waiting: start, await, spawn"),
 code("start / await / spawn", "leash", '''start enrich(lead) -> job          // begins now; what follows goes on beside it
task draft -> note: Text { … }
await job -> profile               // waits here; its result is `profile`

spawn archive(note) -> child       // a run of its own; this one does not wait'''),
 p("`start` without an `await` in the same block does not compile. `spawn` begins a separate run with its own id, journal and audit. A workflow cannot spawn itself."),
 h3("schedule", "Starting on its own: schedule"),
 code("schedules", "leash", '''workflow digest(topic: Text = "the week") -> Text {
  schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner   // weekdays at nine
  schedule every 6h as owner
  schedule at "2027-01-04T09:00" zone "Europe/Paris" as owner // once
  schedule every 1d as owner with (topic: "yesterday")       // what the run is given
  …
}'''),
 p("`leash serve` is what begins them, from the moment it starts. What was due while it was down is not made up for. While the last run a schedule began has not ended, the next moment is skipped; add `overlap allow` to begin it anyway. `leash schedule <program>` says when each fires next."),
 h3("modules", "A program over folders"),
 p("Every `.leash` file under a program's directory is part of it. A file in a folder is a module named by its path. What a module declares is its own unless it says `public`."),
 code("layout", "text", "main.leash                    the program's top: model, agents, roles, main\nworkflows/email.leash         workflows::email\ntasks/writing.leash           tasks::writing\ntools/search/web.leash        tools::search::web"),
])

# ------------------------------------------------------------------ 7 limits
chapter("limits", "Turing complete, and its limits", "Turing complete & limits", "Leash can compute anything a machine can. What a run may spend is bounded anyway, and each limit says so when it is reached.", [
 h3("complete", "What makes it complete"),
 p("A value that can grow without end (a list, a text, an `enum` that holds itself), a choice (`if`, `match`), and a step that may be repeated as often as the data says: an `fn` that calls itself, or a `repeat until` with no `up to`. `examples/universal` is a Brainfuck interpreter and a machine of counters written in the language, and the test suite plays them, an Ackermann function, and a recursion a hundred thousand calls deep."),
 code("examples/universal", "leash", '''enum Cells { End  Cell(value: Int, next: Cells) }
type Tape { left: Cells, here: Int, right: Cells }

fn peek(c: Cells) -> Int = match c { End => 0  Cell(v, _) => v }
fn rest(c: Cells) -> Cells = match c { End => End  Cell(_, n) => n }'''),
 code("shell", "bash", 'leash run examples/universal brainfuck program="+++++++++[>++++++++<-]>."'),
 p("Like any language run on a machine, it is Turing complete up to what the machine has: a whole number is 64 bits, and a result too large for it is an error, not a wrap. A workflow cannot run itself, directly or through another. What a recursive workflow would do, a `repeat until` or an `fn` does."),
 h3("bounds", "The limits"),
 p("A program that was meant to end and does not must not hold a server or a bill for ever. Limits count what the program does, not what the machine has, so the same program reaches the same limit at the same call on a laptop and on a server."),
 rows([
  ("limit steps", "The expressions one evaluation works out (a `let`, a condition, a goal's text, an `ensure`).", "default 200 000 000 · `limit steps N` or `unlimited`"),
  ("limit depth", "The calls of `fn`s open at once. A call in tail position is not counted.", "default 250 000 · `limit depth N` or `unlimited`"),
  ("limit rounds", "The rounds of one `repeat until` with no `up to`.", "default 1 000 if its steps call a model, a tool or a person; 1 000 000 if they only compute"),
  ("up to N", "The rounds of one `repeat up to N until`.", "its own number"),
  ("limit turns", "Model turns per run.", "none by default; 1 000 when a model loop has no `up to` and no `limit turns`"),
  ("limit money", "What a run spends. Every agent needs a `price` in that currency.", "none by default · `limit money \"2.00\" USD`"),
  ("budget", "Credits and time of one workflow.", "none by default"),
  ("a stop", "The owner telling the run to stop.", "`leash cancel`"),
 ], "cmds"),
 code("policy", "leash", '''policy {
  limit steps 100000000
  limit depth 250000
  limit rounds 5000
  limit turns 300
  limit money "2.00" USD
}'''),
 p("A limit is not a failure of the language but of the program. A policy that says `limit steps unlimited` and `limit depth unlimited` allows everything a machine can do."),
 h3("long-loops", "Long loops and the journal"),
 p("Every round of a `repeat until` is on the journal, about 150 bytes for a round that only computes. A loop of a million rounds is a journal of 150 megabytes. The journal is not compacted, on purpose: it is the proof that every step was played. To keep no record of each round, put the work in an `fn` and loop outside it, or `spawn` a run for each batch."),
 p("Pure code (`fn`, `rule`, any expression) writes nothing to the journal. A computation that goes on is stopped from outside like any step, and the run ends `cancelled`."),
])

# ------------------------------------------------------------------ 8 people
chapter("people", "People and approvals", "People & approvals", "A person can be a step, a gate in front of a tool call, or the owner of a failure. The run waits without holding a process.", [
 h3("roles", "Roles, autonomy, access"),
 code("access and autonomy", "leash", '''use roles { owner, admin, member }

autonomy: auto      // runs and goes on
autonomy: notify    // runs, goes on, tells those who decide
autonomy: ask       // waits for approval before running

access {
  run:    [owner, admin]            // who may start it
  watch:  [owner, admin, member]    // who may follow it
  decide: [owner]                   // who answers questions
}'''),
 p("A nested workflow may narrow its parent's access, never widen it. There is no \"skipped\" state: a step ends `done`, `waiting` or `failed`."),
 h3("ask", "ask: stopping for a person"),
 p("`ask` is a step. The run stops until a person of that role answers. While it waits, no model is called."),
 code("an ask with a timeout", "leash", '''ask owner -> ok: Approval {
  label: "Approve the contacts before sending"
  show:  unique
  timeout 48h then notify admin "Still unanswered"   // or: then abort
}'''),
 p("A question in an `on fail` offers closed choices: `retry` grants one more attempt, `provide` lets the person supply the output (held to the same `ensure`), `abort` stops."),
 code("answering from the command line", "bash", "leash answer run.jsonl 1.2 approve --as owner\nleash answer run.jsonl <ask-id> provide --as owner --value JSON"),
 p("In a test, the answer is written in the test: `answer ok with approve`."),
 h3("policy", "policy: rules for every run"),
 p("The policy is written once and holds everywhere, whatever a workflow or a task says."),
 code("policy block", "leash", '''policy {
  approve tool_call mail.* by owner timeout 24h         // a person says yes to each call
  gate tool_call linkedin.* { require quota.week < 400 } // a condition, everywhere
  limit tool_call mail.* to 20                           // calls per run
  limit total shop.refund.cents to 50000                 // what one input adds up to, per run
  limit turns 300                                        // model turns per run
  limit money "2.00" USD                                 // per run
  limit money "20.00" USD per day                        // every run together
  tools verified only                                    // no tool that was not verified
}'''),
 p("Each line can also be written as the sentence it is. Both spellings mean the same."),
 code("the same, as sentences", "leash", '''policy {
  owner approves crm.add_note within 24h
  at most 20 calls to crm.add_note
  at most 2.00 USD
  at most 20.00 USD per day
  only verified tools
}'''),
 ul(["**`approve`**: no such call goes out before a person has said yes to that very call, tool and arguments. On a no, the task fails there and then, and nothing is sent. With `timeout`, a question nobody answered is a no.",
     "**`gate`**: a condition read at the moment of the call. It may read the team's figures.",
     "**`limit total`**: the sum of one whole-number input of one tool over a run. A `require` holds one call; this holds the run.",
     "**`keep journals 90d`** and **`redact emails, cards after 7d`**: how long what a run held is kept."]),
 h3("stop", "Stopping a run"),
 code("shell", "bash", 'leash cancel examples/welcome run.jsonl --as owner --reason "wrong customer"'),
 p("Nothing new begins, every workflow under way plays its `on cancel`, and the run ends `cancelled`, which is neither `done` nor `failed`. `--spawned yes` also stops the runs it began."),
])

# ------------------------------------------------------------------ 9 teams
chapter("teams", "Teams and signals", "Teams & signals", "Several workflows work towards one goal. One says what happened, others begin because of it. Agents never talk to each other.", [
 h3("team", "A team"),
 p("A team is the workflows of one program. Each has its own job, its own agent, its own plan, and each run is guaranteed as any run is. Three things make them a team: signals, figures and a goal."),
 fig(D.signals(), "Signals begin runs. Figures are the shared state. Nothing else passes between workflows, and all of it is typed and on record.", wide=True),
 code("examples/company", "leash", '''signal signup_spike: Spike

team {
  goal: "More people signing up, on a platform that stays up"
  metric signups_this_week: Int = 0
  metric open_incidents:    Int = 0
  target signups_this_week >= 500
  target open_incidents == 0
}

// in one workflow
post signups_this_week += stats.signups
if stats.signups > 100 { emit signup_spike(Spike { day: stats.day, signups: stats.signups }) }

// in another
workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing
  …
}'''),
 ul(["**Signals.** `emit name(value)` says that something happened. Every workflow with `on signal name as role` begins a run of its own, with the value as its first input. The emitter does not wait. The compiler checks what is emitted and what each listener expects. A ring of signals does not compile.",
     "**Figures.** `metric`s are an `Int`, a `Text` or a `Bool`. `post name = value` sets one, `post name += value` adds to it. A post is applied once, whatever is retried.",
     "**The goal.** Every agent is told the team's `goal`, the `target`s, and where the figures stand."]),
 code("from outside", "bash", "leash emit examples/company signup_spike --as owner --value '{\"day\": \"Thursday\", \"signups\": 120}'\nleash team examples/company --runs runs/     # the goal, figures, targets and runs"),
 h3("wait-signal", "wait for signal"),
 p("A run can wait for one signal that belongs to it. It is parked on its journal: no process holds it."),
 code("wait for signal", "leash", '''signal customer_replied: Reply

task write_to_customer -> note: Text { … }
wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
// `reply` is a Reply, or none when the three days went by'''),
 fig(D.parked(), "A run parked and woken. What came before the wait is read back from the journal, not done again.", wide=True),
 ul(["The `timeout` is 1 second to 90 days and is written as a moment on the journal.",
     "A signal reaches a run once, however often the run is played. Its own id (`--id`, the body's `id`, or `Idempotency-Key`) makes a retried delivery one signal.",
     "`wait 3d` parks the same way. A wait of an hour or less is slept through by the process; a longer one, up to 90 days, is parked."]),
 h3("gather", "gather, at most, skip"),
 code("events that do not flood", "leash", '''workflow triage(batch: List<Review>) -> Text {
  on signal review_received as owner gather 2m at most 6 per hour skip r when r.stars >= 4
  …
}'''),
 p("`skip … when` is read for each signal before anything else: no model, tool or person is asked. `gather 2m` keeps signals and, once the first has waited two minutes, begins one run given the list."),
 h3("watch", "watch"),
 code("a watcher that costs no model", "leash", '''watch r: Review in list_reviews() every 10m as owner by r.id from now emit review_received(r)'''),
 p("A `watch` is a workflow of its own. It calls the tool, reads each item's key with `by`, compares the keys with those it has seen, and tells each new item with `emit`. `from now` (the default) only notes what is there on the first look; `from start` tells everything. `every` is 1 minute to 1 day."),
 h3("follow", "follow"),
 code("follow a tool until a condition holds", "leash", '''follow get_pr(id: pr.id) -> now: Pr every 30m for 2d until now.checks == "green"
       wake on pr_updated as u where u.id == pr.id {
  say "still {now.checks}"
}'''),
 p("The tool is called at once, then after each interval, until the condition holds or the two days are over. Between looks the run is parked; with `wake on`, a signal that fits brings the next look forward."),
])

# ------------------------------------------------------------------ 10 outlive
chapter("outlive", "What outlives a run", "What outlives a run", "A run reads its inputs and its journal. Two things carry across runs: a workflow's notes, and work that was not finished.", [
 h3("notes", "Notes"),
 p("A workflow that begins a run may declare `notes`. Each is typed, read by its name like an input, and written with `note name = value`. A number or a list can be added to with `+=`."),
 code("notes in a workflow", "leash", '''workflow desk(scan: List<Fix> = []) -> Text {
  on ready fixes as ops
  notes {
    last_run: Text = ""                  // its type, and what it is before any run has written it
    themes:   List<Text> = []
    runs:     Int = 0
  }
  say "run {runs + 1}; the last was {last_run}"
  …
  note last_run = today
  note runs += 1
}'''),
 ul(["Read at the start and recorded: a run played again reads its own first line, not the store.",
     "Each `note` step is one transaction, written once.",
     "Two runs at once: `note x = v` writes only if the note is still at the version this run last read. Otherwise the step fails and says who wrote it. `note x = v anyway` writes over it, and `note x += v` is applied to what is there.",
     "A note is at most 64 KB as JSON. No workflow reads another's notes; what they share goes through a figure, a signal or a queue."]),
 h3("queues", "Carried work"),
 p("A `queue` carries items that were not finished and must not be forgotten or found a second time. Each item is named by a field, so the same store is the same item whichever run finds it."),
 code("a queue", "leash", '''queue fixes: Fix by store                // `store` names an item
rule connected(store: Text) = check store_status(store: store) == "connected"

for f in scan {
  defer fixes f until connected(f.store) "waiting for the store"
}
for f in fixes.ready limit 20 {
  if f.attempts > 3 {
    close fixes f blocked "tried {f.attempts - 1} times; last: {f.reason}"
  } else {
    call repair(store: f.store, problem: f.problem) -> out: Text
    close fixes f done "repaired: {out}"
  }
}'''),
 rows([
  ("add fixes item", "Carries the item, ready at once."),
  ("defer fixes item until 2027-01-04", "Ready on that date. Also `for 1d`, or `until connected(item.store)` when a rule holds."),
  ("for f in fixes.ready { … }", "Takes what is ready, oldest first (`limit N`: at most N). Two runs never take the same item."),
  ("close fixes f done", "Ends the item. `blocked \"why\"` ends it and says why."),
 ], "cmds"),
 p("An item a run does not close is let go as the run ends, ready again with its attempts one more. `on ready fixes as ops` begins a run when an item is ready; `leash serve` looks every ten seconds."),
 h3("keeping", "Showing, editing, keeping"),
 code("shell", "bash", "leash notes   <program> [workflow]\nleash notes   <program> <workflow> set NAME JSON\nleash carried <program>                       # queues, and what is in each state\nleash carried <program> fixes release ID"),
 code("how long things are kept", "leash", "policy {\n  keep notes 180d        // a note nobody has written for this long is cleared\n  keep carried 30d       // an item is dropped this long after it was closed\n  redact emails after 7d\n}"),
 p("What is still open (ready, deferred or taken) is the work itself, and is never dropped by `redact`."),
])

# ------------------------------------------------------------------ 11 failures
chapter("failures", "Failures", "Failures", "A failure retries, then notifies or asks a declared role. The compiler refuses an `on fail` that tells nobody.", [
 h3("on-fail", "on fail"),
 p("Where a program writes none, a task is tried three times, then the run fails with its reason and whoever started it is told. `on fail` can sit on a workflow, an agent or a task. The nearest one plays."),
 code("a plain on fail", "leash", '''on fail {
  retry 2
  ask owner "The note is not getting there" { retry | provide | abort }
}

on fail { retry 2 then escalate to senior then notify owner "…" then abort }'''),
 p("`escalate to` hands the task to another agent, whose own `on fail` plays from there."),
 h3("kinds", "Failure kinds"),
 p("A credential that lapsed, a service that is briefly down and a call that was written wrongly are not mended the same way. The engine reads each failure of a tool or a model into one of eight kinds, and `on fail` can say what each does."),
 code("on fail by kind", "leash", '''on fail transient { retry 3 backoff 2s }
on fail auth      { ask owner "Reconnect {source}" { retry | abort } }
on fail quota     { wait 1h  retry }
on fail validation, capability { notify owner "{failed_tool}: {failure_reason}"  abort }
on fail { retry 2  notify owner "…"  abort }          // every other failure'''),
 rows([
  ("transient", "Passing: asked again later, it works.", "408, 425, any 5xx; a timeout, a reset connection, \"overloaded\""),
  ("auth", "The credential is missing, expired or refused.", "401, 403, 407; \"unauthorized\", \"token expired\""),
  ("quota", "A limit is reached. There is room later, not now.", "402, 429; \"rate limit\", \"too many requests\""),
  ("validation", "The call was malformed: the same call fails the same way.", "400, 409, 413, 415, 422; \"missing required\""),
  ("capability", "The tool cannot do this.", "404, 405, 410, 501; \"not supported\", \"unknown tool\""),
  ("unavailable", "The tool is not connected, or its server is not there.", "\"not connected\", connection refused, host not found"),
  ("output", "The model's own result was refused: wrong type, or an `ensure` that does not hold.", "the engine, not a service"),
  ("other", "None of these: a gate that is shut, a person's no, a policy limit.", ""),
 ], "cmds"),
 p("The status is read first, then the words. The kind is on the journal, in `leash status`, and in the trace as `leash.failure.kind`. A message in an `on fail` can read `failure`, `source`, `failed_tool`, `failure_status` and `failure_reason`."),
 ul(["**Sections.** In a section, in order: `retry n` with `backoff 2s`, `wait 1h`, then `notify`, then one `ask` or `abort`. `wait` and `backoff` hold the work before each retry; a hold of more than five minutes parks the run.",
     "**Which one plays.** The nearest level with a section for the kind, else its plain `on fail`. A section in a workflow does not take a task's plain `on fail` from it.",
     "**One question per source.** An `ask` in a section is put once for the kind and source, however many tasks meet the failure.",
     "**A tool that is not connected is not called again** in that run."]),
 h3("tool-fails", "A tool can say how its failures read"),
 code("fails", "leash", '''tool add_note(id: Int, text: Text) -> Text once post "/notes/{id}" "Add a note."
  fails 409 as ok                       // the note was already there: that is the answer
  fails "plan limit" as quota
  fails 423 as transient'''),
 h3("transport", "The engine's own retries"),
 p("A service that answers 429, 500, 502, 503 or 529 is asked again by the engine itself before the run hears of it: up to six tries of an `api` tool, four of a model. That is the transport's patience. An `on fail transient` with `backoff` is for the longer wait that follows."),
 h3("hooks", "Hooks"),
 p("`before`, `after`, `on event`, `on fail` and `gate` hold for everything a workflow contains. `on error` and `on finalize` hold for the workflow that declares them. `on cancel` plays when the run is told to stop, and holds only `log`, `notify` and `call`. `on error` observes a failure; it does not turn it into a success."),
])

# ------------------------------------------------------------------ 12 tests
chapter("tests", "Tests and evals", "Tests & evals", "A test plays a whole run with no model and no network. An eval plays it on real models and counts how often they get it right.", [
 h3("test", "test"),
 p("The agents and the people are written in the test. The engine is the real one: same plan, same `ensure`, same resumes, same hooks."),
 code("examples/welcome", "leash", '''test "a note that is too long is refused, then accepted" {
  run welcome(name: "Ana", company: "Atelier Nord") as owner
  task draft
    returns "Welcome Ana, we are so very glad, and so on, … well past forty words."
    then returns "Welcome, Ana. Atelier Nord is glad you are here."
  answer ok with approve
  expect done
  expect event ensure.failed in draft
}'''),
 code("shell", "bash", "leash test examples/welcome\n# ok    a note that is too long is refused, then accepted  (20 events)\n# 1 test(s), 0 failed"),
 rows([
  ("task NAME returns …", "What the agent hands in. `then returns …` is the next attempt."),
  ("tool NAME returns …", "What a tool answers. A `when` picks a line by the call's arguments."),
  ("answer ask with approve", "What the person answers."),
  ("later 49h", "Time goes by, when nobody answers."),
  ("signal name(…)", "Sends the signal while the run waits."),
  ("given quota = {…}", "The context, a team figure, or a note as an earlier run left it."),
  ("expect done", "`done`, `failed`, `waiting`, `cancelled` or `refused`. Also `expect result …`, `expect called tool`, `expect event ensure.failed in step`, `expect begun workflow`."),
 ], "cmds"),
 p("A test cannot pass by accident. It is refused at compile time if it names a task, tool, input or step that does not exist, and it fails if a task ran without the test saying what it does, or if one of its answers was never asked for."),
 h3("eval", "eval"),
 p("An `eval` plays a workflow on the real models for each case of a dataset, as many times as asked, and scores each run."),
 code("examples/triage", "leash", '''eval "the desk sorts each message right" {
  cases from "evals/messages.json"
  run main(subject: case.subject, body: case.body) as support
  times 3
  answer go with approve
  score "kind": result.starts_with(case.kind) at least 90%
  score "a refund only when one is asked": result.contains("refund") == case.refund
}'''),
 code("output", "out", '''$ leash eval examples/triage --parallel 4
eval "the desk sorts each message right": 8 case(s), 24 run(s) of `main`
  ended done                       24/24
  kind                             24/24  100.0%  (at least 90%: met)
  a refund only when one is asked  24/24  100.0%
  cost: 0.003401 USD in all; 24 model turns, 4536 tokens in, 3970 out
  time: 2.2 s a run'''),
 p("It exits with 1 when a score is under its `at least`, so it can hold a program in CI. `--model` plays every agent on another model, to compare."),
 h3("compare", "The same work on several models"),
 p("An eval can be a template over an agent. `against brain: [haiku, qwen35, lfm3]` hands each, in turn, to the workflow's `brain: Agent` input, and the report is one table of scores, cost, time, and tokens a second, with the cheapest agent that holds every `at least`."),
 code("examples/variants", "leash", '''eval desk(brain: Agent, rounds: Int = 3) {
  cases [ { message: "Charged twice for May", kind: "billing" } ]
  run sort(message: case.message, brain: brain) as owner
  times rounds
  score "the kind": result == case.kind at least 90%
}

eval "on Haiku"      = desk(haiku)
eval "on Qwen3 1.7B" = desk(qwen)
eval "on Opus, once" = desk(opus, rounds: 1)'''),
])

# ------------------------------------------------------------------ 13 running
chapter("running", "Running and deploying", "Running & deploying", "A run is its journal. The same command resumes it, a server runs many of them, and a parked run finishes on the version of the program it began on.", [
 h3("journal", "The journal"),
 p("Every event goes to an append-only journal. Resuming walks the plan again and skips what the journal already holds. A run played again calls no model and no tool that it had not already called."),
 code("shell", "bash", "leash history run.jsonl                       # the points a run can go back to\nleash fork examples/welcome run.jsonl --to new.jsonl --at 7\nleash trace run.jsonl --to http://localhost:4318 --service support-desk"),
 p("`fork` makes a new run of the run as it stood after event N, or with `--set STEP=JSON` a step's result changed. `trace` writes the run as OpenTelemetry spans (OTLP/JSON, `gen_ai.*` attributes)."),
 h3("audit", "audit: the proof"),
 p("`leash audit` reads a journal against the plan and says whether every step was played, in order. A finished run can be proved."),
 code("shell", "bash", "leash audit examples/welcome run.jsonl"),
 h3("serve", "The server"),
 p("An application starts runs, follows them and answers their questions over HTTP. Set `LEASH_TOKEN` to require a token. There is no TLS in the server: put it behind a proxy."),
 code("shell", "bash", '''leash serve examples/outreach --port 7700 --runs runs/

curl -X POST localhost:7700/runs -d '{
  "workflow": "outreach",
  "inputs":   {"segment": {"name": "Industrial SMEs"}, "n": 5},
  "as":       "owner"
}'                                                   # -> {"id": "r…"}

curl "localhost:7700/runs/r…?as=owner"               # where it stands, who is awaited, the cost
curl -N "localhost:7700/runs/r…/events?as=owner"     # the live feed
curl -X POST localhost:7700/runs/r…/answers \\
  -d '{"ask": "1.4", "answer": "approve", "as": "owner"}\''''),
 h3("expose", "A door for others: expose"),
 p("The routes above are the owner's. A door for others is written in the program, on the workflow it opens. Every caller acts as the role you name."),
 code("examples/sdr", "leash", '''workflow main(goal: Text, seller: Text = "Atelier Nord") -> Outreach {
  expose "/sdr" as client {
    key:     SDR_KEY                        // or  open: yes
    limit:   30 per hour
    origins: ["https://app.example.com"]
  }
  access { run: [owner, client]  decide: [owner] }
  …
}'''),
 code("shell", "bash", '''curl localhost:7700/.well-known/leash.json           # what this server exposes
curl -H "Authorization: Bearer s3cret" localhost:7700/sdr/openapi.json
curl -X POST "localhost:7700/sdr?wait=20" -H "Authorization: Bearer s3cret" \\
  -H "Idempotency-Key: order-118" \\
  -d '{"inputs": {"goal": "Forge Sud, they make bikes"}}\''''),
 p("A caller sees its run's state, result, the workflow's own `say`, and the questions put to its role. It never sees the steps, the prompts or another caller's run. The same `Idempotency-Key` never begins two runs. The limit answers `429`."),
 h3("docker", "In a container"),
 p("The engine is one image, and a program is another on top of it."),
 code("shell", "bash", '''docker build -t leash .                    # the engine, once, from the repository
docker run --rm -v "$PWD/examples/hello:/app" leash run /app name=Ana

leash docker my-program/                   # writes Dockerfile, .dockerignore, compose.yaml
cd my-program && docker compose up --build # serves it on :7700, runs kept in a volume'''),
 ul(["The program's image is not built if the compiler refuses it or one of its tests fails. Both are played during the build, with no model and no network.",
     "Keys are given to the container when it starts and never copied into the image. `.env` stays out of it.",
     "What a program reaches on `127.0.0.1` is not there inside a container. Write the address as a variable (`url: MODEL_URL`).",
     "Set `LEASH_TOKEN`: the server listens beyond the container."]),
 h3("versions", "Versions pinned for waiting runs"),
 p("A run may park for ninety days. The program may be edited, and the server restarted, meanwhile. The run goes on under the program it began with: the engine copies that version beside the run's journal, named by its plan."),
 fig(D.versions(), "A parked run finishes on its own version. New runs begin on the newest.", wide=True),
 ul(["New runs, schedules, signal listeners and exposed paths use the newest version.",
     "`leash versions <program>` lists the versions kept and how many runs are on each. `leash versions prune` removes those no run needs.",
     "`leash migrate <program> <journal>` carries a parked run over to the program as it is now, if what it waits for is in it and compatible. `--dry-run yes` only says."]),
 h3("protect", "What the engine protects"),
 ul(["What it downloads is what was named: pinned versions, checked against a SHA-256 or a commit hash.",
     "A key goes where the program addressed it: to `https://` or to this machine, never in the clear to another machine, and never into a journal or an error (it is replaced by `[secret:NAME]`).",
     "Journals are created `0600`. `keep journals 90d` and `redact` with `leash prune` delete finished runs and take personal data out of them.",
     "Without a `LEASH_TOKEN` the server answers the programs of this machine and no browser page."]),
 h3("not-yet", "What it does not do yet"),
 ul(["Schedules fire only while `leash serve` is up.",
     "No TLS in the server.",
     "Roles are announced, not proved: the server checks the token, the calling application says who is acting.",
     "A workflow's own `budget` is still in credits and time. Money is limited by the policy only.",
     "A judge is as good as its model."]),
 p("The full list is in SPEC §14."),
])

# ------------------------------------------------------------------ 14 cli
chapter("cli", "CLI reference", "CLI reference", "Every command of `leash help`. A program is a `.leash` file, or a directory holding a `main.leash`.", [
 h3("check-run", "Check, test and play"),
 rows([
  ("leash check <program>", "What the compiler refuses."),
  ("leash analyze <program> [--json yes] [--deny warnings]", "Every error at once, and what is legal but probably not meant: each with a code and a place."),
  ("leash test <program> [--holes fail|off|ask]", "Plays the program's `test` blocks, then says which wrong results its checks would let through."),
  ("leash eval <program> [--eval NAME] [--times N] [--parallel N] [--model MODEL] [--against A,B,C] [--out REPORT.json]", "Plays the `eval` blocks on the real models. Exits 1 when a score is under its `at least`."),
  ("leash plan <program> [--workflow NAME]", "The plan, its addresses and its fingerprint."),
  ("leash explain <program> [--test NAME] [--task NAME] [--unsaid yes]", "What the program leaves to the engine, then what each agent is sent, word for word."),
  ("leash new <dir> [--agent anthropic|local]", "A program to start from."),
  ("leash run [program] [workflow] [name=value …]", "Plays a workflow. `--as ROLE`, `--input JSON`, `--context JSON`, `--journal RUN.jsonl`, `--quiet yes`, `--stream yes|thinking`, `--view tree|lines`, `--unchecked fail`, `--background yes`. With no program, the one in this directory; with no workflow, `main`."),
  ("leash fmt <file-or-dir> [--check yes]", "One layout for every program."),
  ("leash lsp", "A language server on stdin and stdout, for an editor."),
 ], "cmds"),
 h3("runs", "Runs"),
 rows([
  ("leash answer <RUN.jsonl> <ask-id> <approve|reject|retry|provide|abort> --as ROLE [--value JSON]", "A person's answer to a waiting question."),
  ("leash cancel <program> <RUN.jsonl> --as ROLE [--reason TEXT] [--spawned yes]", "Stops a run. Each workflow under way plays its `on cancel`."),
  ("leash status <RUN.jsonl> [program] [--watch yes] [--view tree|lines]", "Where a run stands. `--watch` keeps it up to date until the run ends."),
  ("leash audit <program> <RUN.jsonl>", "Was the whole plan played?"),
  ("leash history <RUN.jsonl>", "The points of a run one can go back to."),
  ("leash trace <RUN.jsonl> [--to URL] [--out FILE] [--service NAME]", "The run as OpenTelemetry spans (OTLP/JSON). `leash run --trace URL` sends it when the run ends."),
  ("leash fork <program> <RUN.jsonl> --to NEW.jsonl (--at EVENT | --set STEP=JSON) [--as ROLE]", "A new run: this one as it stood after an event, or with a step's result changed."),
  ("leash migrate <program> <RUN.jsonl> [--as ROLE] [--dry-run yes]", "Carries a waiting run over to the program as it is now."),
  ("leash versions <program> [--runs DIR]", "The versions of the program that runs are on, and how many."),
  ("leash versions prune <program> [--runs DIR] [--dry-run yes] [--ended yes]", "Removes the versions no run needs."),
  ("leash prune <program> [--runs DIR] [--dry-run yes]", "Carries out `keep journals` and `redact` on finished runs."),
 ], "cmds"),
 h3("serve-cli", "Serving, schedules and teams"),
 rows([
  ("leash serve <program> [--port 7700] [--host 127.0.0.1] [--runs DIR] [--stream yes] [--open yes]", "The HTTP server. It also fires schedules."),
  ("leash schedule <program>", "When each scheduled workflow begins next."),
  ("leash team <program> [--runs DIR]", "The team's goal, figures, targets and runs."),
  ("leash emit <program> <signal> --as ROLE [--value JSON] [--id ID] [--runs DIR]", "Says from outside that something happened. It begins what listens and wakes the runs waiting for it. `--id` makes a retried delivery one signal."),
  ("leash tick <program> [--runs DIR]", "Begins the runs of signals gathered over their window. `leash serve` does it by itself."),
  ("leash notes <program> [workflow]", "The notes of every workflow, or one. `set NAME JSON` and `clear [NAME]` edit them."),
  ("leash carried <program> [queue]", "The queues and what is in each state. `release`, `ready`, `drop` and `close` act on an item."),
  ("leash docker <program> [--name NAME] [--port 7700] [--force yes]", "Writes a Dockerfile, a .dockerignore and a compose.yaml beside the program."),
 ], "cmds"),
 h3("machine", "Keys, models and tools"),
 rows([
  ("leash doctor <program>", "The keys and addresses this machine must hold, and the model servers it needs."),
  ("leash models", "The models a program can name: `hub::text::qwen_0_5b`, …"),
  ("leash models lock <program>", "Writes `models.lock`: each model of the hub as it is today (file, commit, sha256)."),
  ("leash models check <program>", "Has a locked model changed on the hub?"),
  ("leash prepare <program> [--rebuild yes]", "Fetches the models and builds their servers now, not at the first run."),
  ("leash tools lock <program>", "Writes `tools.lock`: each MCP tool as its server describes it today."),
  ("leash tools check <program>", "Has a locked tool changed on its server?"),
 ], "cmds"),
 note("**Exit codes.** `0` done, `2` waiting for a human, `3` cancelled, `1` failed or refused. `leash run --unchecked fail` ends in `4` when the run took a text no check read. Keys and addresses come from the environment, from a `.env` beside the program, or from `--env-file FILE`, which wins over both."),
])
