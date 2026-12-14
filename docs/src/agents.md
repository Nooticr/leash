# Agents and models

### Agents, tools and types

*SPEC [§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code).* An agent is a model behind one of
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

### What an agent is given

*SPEC [§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents).* An agent takes inputs, as a workflow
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
[`examples/agents`](https://github.com/nooticr/leash/blob/main/examples/agents/main.leash):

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

`leash run examples/agents checker=billing_desk` hands `main` another agent
by its name.

### The same work on several models

*SPEC [§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), [§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language),
[`examples/variants`](https://github.com/nooticr/leash/blob/main/examples/variants/main.leash).* An agent that is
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

### For small models

*SPEC [§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), [§4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task), [§7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks).* A type can be one of a few texts; the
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

[`examples/small`](https://github.com/nooticr/leash/blob/main/examples/small/main.leash) is a workflow written for the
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

### Models by name, and not only words

*SPEC [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), [`examples/studio`](https://github.com/nooticr/leash/blob/main/examples/studio/main.leash).* A model is named from a small catalogue of open models that run on a laptop
(Qwen, Gemma 3 and 4, Phi-3 and Phi-4, Llama 3.2, SmolLM2; `leash models`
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
none: llama.cpp, whisper.cpp, stable-diffusion.cpp (`leash doctor` says
which a program needs and where each stands; `leash prepare` builds and
fetches ahead of the first run). A
hosted service that speaks the same API is an `openai` agent with `does:
speech_to_text`. An accelerator llama.cpp does not use, such as AWS
Inferentia, is reached through the server built for it (vLLM for Neuron),
named by its address (SPEC [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), "On AWS Inferentia").

**A remote agent** (SPEC [§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)) is the other side of that door: an agent of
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
[`examples/sdr`](https://github.com/nooticr/leash/tree/main/examples/sdr/) and [`examples/handoff`](https://github.com/nooticr/leash/tree/main/examples/handoff/)
are the two sides.

## The specification: agents

<!-- spec:begin "2. Agents" level=3 -->

### 2. Agents

An agent is described entirely in the language.

```
agent writer {
  provider:   anthropic              // anthropic | openai | local | http | remote
  model:      "claude-opus-5-5"
  thinking:   medium                 // off | low | medium | high | xhigh | max
                                     // (a token budget on Claude models before 4.6;
                                     // unset keeps the model's default, which on
                                     // recent models is to think; `off` is refused
                                     // for a model that thinks on every call)
  system:     "You write plainly."   // or: system: writer_voice
  tool_calls: native                 // native | json (see below)
  context:    32768                  // tokens the model holds (below)
  tools:      none                   // a model that cannot call tools (below)
  price { input: "4.00" output: "20.00" currency: USD }   // per million tokens
                                     // (and `cached: "0.40"` for a token read
                                     // back from the provider's cache, §9)
  max_turns:  8                      // model turns for one attempt
  max_tokens: 16000
  url:        "https://…"            // for an endpoint other than the default
  key:        MY_KEY                 // the NAME of a variable, never the key
}
```

An agent answers in words unless it says otherwise: `does: speech_to_text`,
`text_to_speech` or `text_to_image` is a model that hears, speaks or draws
([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), "Models that hear, speak and draw").

Any agent plugs in through one of these doors:

| `provider` | What it is |
|---|---|
| `anthropic` | Claude's Messages API |
| `openai` | any endpoint that speaks that protocol (most models do) |
| `http` | any agent behind a URL: it receives one turn as JSON and answers `{"text", "calls"}` |
| `local` | a model fetched once and served on this machine (below) |
| `remote` | a workflow another Leash server exposes: the whole task is handed to it (below) |

A workflow names its agent (`agent: writer`), which holds for everything it
contains; a task may name another (`by: researcher`).

#### What an agent is given

An agent takes inputs, written as a workflow's are, and the workflow or the
task that names it hands them over, in order or by name:

```
agent writer(company: Text, tone: Text = "plain", effort: Text = "medium") {
  provider: anthropic
  model:    "claude-opus-5-5"
  thinking: effort                                 // an input as a setting
  system:   "You write for {company}. Your tone is {tone}."
  on fail { retry 2  notify owner "Nothing written for {company}"  abort }
}

workflow main(company: Text, tone: Text = "warm") -> Text {
  agent: writer(company, tone)                     // `effort` keeps its default
  // or: agent: writer(company, effort: "high")    // `tone` keeps its own
  …
}
```

- An input is read in the `system` text, as `{company}`, and may be the whole
  of one of five settings: `model`, `url`, `thinking`, `max_tokens`,
  `max_turns` (the last two take an `Int`). Nothing else is: the provider,
  the key's name and the price are the program's, not a run's. A value that
  is not a setting (`thinking: "enormous"`) fails the workflow where the
  agent is named, before any model is asked.
- The `system` text reads the agent's inputs and imported texts, and nothing
  else: an agent does not see into the workflows that use it. A brace that
  is not a name is written `\{`.
- What is handed over is worked out where it is written: in the workflow for
  `agent:` and `agents:`, in the task for `by:`, so a task can hand its
  agent what the task before it found (`by: expert(kind)`).
- A name without parentheses (`by: writer`) is the agent as an enclosing
  workflow bound it; if none did, the agent with its defaults. An agent with
  an input that has no default, named bare where nothing binds it, is
  refused by the compiler.
- Values are given in the order the agent declares its inputs, or by name
  (`writer(effort: "high", company: company)`), or the first ones in order
  and the rest by name. An input passed over keeps its default; one with
  no default must be given. The types are checked as a workflow's are.

#### An agent that starts from another

Agents that differ in a setting or two are written once: `from` names the
agent a new one starts from, and what the new one writes replaces what
the base says.

```
agent small {
  provider:   local
  model:      hub::text::qwen3_1_7b
  thinking:   off
  max_tokens: 1200
  system:     "You work on the customer support desk of an online shop."
  on fail { retry 2  notify owner "A support email was not handled"  abort }
}

agent qwen35 from small { model: hub::text("unsloth/Qwen3.5-2B-GGUF", "Q8_0") }

agent lfm from small {                  // LFM2.5 is not told whether it may think
  model:    hub::text("LiquidAI/LFM2.5-1.2B-Instruct-GGUF", "Q8_0")
  thinking: none
}

agent haiku from small {                // another door, the same desk
  provider:   anthropic
  model:      "claude-haiku-5-5"
  key:        ANTHROPIC_API_KEY
  max_tokens: 3000
  price { input: "0.10" output: "0.50" currency: USD }
}

agent backed from small {               // its own `on fail`: the base's is not played
  on fail { retry 2  escalate to haiku  notify owner "Not even Haiku could"  abort }
}
```

- Every setting an agent does not write is its base's: `provider`, `model`,
  `does`, `serve`, `url`, `key`, `system`, `thinking`, `tool_calls`,
  `max_tokens`, `max_turns`, `timeout`, `voice`, `size`, `language`, the
  `price` and the `on fail`.
- What goes together is replaced together. A `model:` is the model whole (its
  file, its place on the hub, what it does): the new agent never has the
  base's file with its own source. `price { ... }` and `on fail { ... }` are
  blocks, replaced as blocks.
- `thinking: none` (also `tool_calls`, `max_tokens`, `max_turns`, `key`,
  `system`, `timeout`, `voice`, `size`, `language`, `serve`) says the agent
  leaves the setting unsaid, whatever its base says of it.
- The base's inputs ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), "What an agent is given") are the new agent's first
  inputs, and the new agent may take more after them:
  `agent poet(effort: Text = "high") from writer { thinking: effort }`.
  Taking an input the base already has is refused.
- A chain is read from its root: `a from b`, `b from c`, in any order of
  the file. A base that is not there, or a chain that comes back to
  itself, is refused with the line and the nearest name.
- The base is an agent like any other (the first workflow `agent:` names it
  as usual); what it is not is a template with holes: it has to be a whole
  agent, with a `provider`.
- A `policy for` the base ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *Policy for one agent*) holds for the new agent
  too, and the new agent's own block adds to it: policy can only be added, never
  taken off by starting from another agent. So does `quarantined` ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), *Marking
  what came from outside*): an agent that starts from a quarantined one is
  quarantined, and `spotlight:` is a setting like the others.

#### House rules: what every task of an agent must respect

Some rules are the house's, not a task's: "German only", "never promise a
date", "say that you are an AI", "nothing the moderation service flags". Written
on every task they drift. Written once on the agent, or once in a named `rules`
set that agents attach, they hold for every task the agent does.

```
rules maison {                            // a set: declared once, in any file
  persona { role: "the care desk of {company}"  voice: "warm, plain"  language: de }
  ensure  out.words <= 120                          else "short: at most 120 words"
  forbid  out.lower.contains_any(["bis morgen", "garantiert"])  else "never promise a date"
  ensure  check moderate(text: out) == "ok"         else "the reply passes moderation"
  fix:      out.trim
  disclose: "Ich bin ein KI-Assistent."
}

agent care(company: Text) {
  provider: anthropic  model: "claude-sonnet-5-5"
  forbid out.contains("IBAN")  else "never write a bank account"   // its own lines
  rules: [maison, rgpd]                                            // and the sets
}

agent care_senior from care { model: "claude-opus-5-5" }          // carries all of it
```

A rule reads the result as **`out`**, and nothing else of the program but its
`fn`s, `rule`s and types (a rule that names a value no agent could give it
is refused where it is written). The lines:

| Line | Meaning |
|---|---|
| `ensure <condition>` | as a task's `ensure`: a computation, a `check` of a tool, or a `judge`; `else "…"` is what the model is told |
| `forbid <condition>` | `ensure !(<condition>)`, which reads as the rule it is: `forbid out.contains("IBAN") else "…"` |
| `fix: <expression>` | as a task's `fix`: an expression over `out` that gives a `Text` |
| `disclose: "<words>"` | the words are at the end of every text: added when they are not there, once (below) |
| `persona { role: "…"  voice: "…"  language: de }` | told to the model with its system text; the language is also checked (below) |

**Where they go.** The compiler writes an agent's rules into each task the
agent does whose result is a `Text`, as that task's own checks and fixes,
before anything is checked. So a rule has everything a task's check has: the
same retries, the words of its `else` told to the model, the entry in the
journal (`ensure.failed`, with the rule's text), the holes `leash test` looks
for, the type check of [§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means). A rule's text begins with where it comes from, in
the journal, in the reason a run fails with, and in `leash explain`:
`rules maison: forbid out.lower.contains_any(["bis morgen", "garantiert"])`. A task's own `ensure`
lines are held beside them, never instead; a task with none of its own and an
agent with rules is held, and the compiler does not ask for an `ensure` it
already has. A house `fix` comes after the task's own `fix`; `disclose` last of
all, so that nothing changes the words after it.

- **Which tasks.** Those whose result is a `Text`, and nothing else: a rule
  over `out.words` has no meaning for a record or a number, and a rule that
  would silently skip such a task would be a rule that lies. An agent that
  has rules and does tasks, none of which gives a `Text`, is refused, with the
  rules named. A task whose result is not a `Text` is held only by what it
  says itself (its `persona` still goes into its system text).
- **Which agent.** The one the task is given: its `by:`, or the `agent:` of
  the workflow around it, as the compiler reads them. A task done by an agent
  that is only known when the run begins (an `Agent` held as a value, an input
  of the workflow, the first of a `run` task written on its own) is held to
  the rules of the agent that does it, when it does it; the rules are then in
  the journal as they are for any task, but `leash check` and the holes
  analysis only read them in tasks whose agent is named. An `escalate to`
  agent does the task under the checks the task has (those of the agent it was
  given), and with its own system text.
- **Sets and inheritance.** An agent holds its own lines, those of every agent
  it starts from (`from`), and every `rules` set it attaches, the base's first.
  Rules only add: every one applies, and a derived agent cannot take one
  away. A set attached twice (in a list, or by both an agent and its base) is
  held once. An attached set that does not exist, or one named twice in one
  list, is refused with the nearest name. A `rules` block takes the same lines
  an agent does and lives in any file of the program, as an `fn` does.
- **A persona** is part of what the model is told: "You are the care desk of
  Atelier Nord. Write in this voice: warm, plain. Always answer in German." It
  reads the agent's inputs as `system` does (`{company}`). Its `language` is
  also a check, `out.in_language("de")` (below). Each field is said once: two
  sets, or a set and the agent, that say different things of one field are
  refused, both named; saying the same thing twice is fine. The engine
  checks the languages it can tell (`en de fr es it pt nl sv fi ru el ja zh ko
  ar he hi th`).
- **`disclose`** is added, not asked for: a model told to write a sentence
  forgets it, and a rule whose point is that the words are there is not kept by
  asking. The engine adds `\n\n` and the words after the result's own, unless
  the result already holds them letter for letter, and tells the model it will
  (so it does not write them). A check or a limit of the task that reads the
  result sees it with the words: `ensure out.words <= 40` counts them. Several
  disclosures are added in the order they are attached. What was handed in and
  what it became are both on record (`output.fixed`).
- **The language of a text** is worked out by the engine, the same on every
  machine, from the script of its letters and from its little words:
  `out.language` is `"de"`, `"en"`…, or `"und"` for a text too short or too
  mixed to tell, and `out.in_language("de")` holds for a text that is German or
  that cannot be told. It is a net for a reply in the wrong language, not a
  classifier: it does not tell Norwegian from Danish, and a one-word reply
  passes. For more, a `judge`, or a tool behind a `check`.
- **Other agents.** A `persona` or a `disclose` on an agent that is `remote`
  (the whole task goes to another program) or that hears, speaks or draws is
  refused: it has no system text to carry them. The `forbid` and `ensure`
  of a remote agent's tasks hold as they do for any other, on what comes back.

`text.contains_any(["a", "b"])` (letter for letter; `out.lower.contains_any(…)`
for capitals aside) is the text method rules of this kind are made of.

#### What the model is sent besides the words: `temperature`, `top_p`, `stop`, `seed`

```
agent care {
  provider: openai  model: "care-small"
  temperature: 0.2          // 0 to 2, at most three decimals
  top_p:       0.9          // 0 to 1
  stop:        ["###"]      // words that end the reply
  seed:        7            // a whole number
}
```

Said on the agent (and carried by `from`, with `none` to leave one unsaid), a
setting is sent with every turn to a provider that takes it; unsaid, the
model's own default stands. What each door takes:

| `provider` | `temperature` | `top_p` | `stop` | `seed` |
|---|---|---|---|---|
| `anthropic` | yes | yes | yes (`stop_sequences`) | refused: the Messages API has none |
| `openai`, `local` | yes | yes | yes | yes (best effort: the server decides if it can honour it) |
| `http` | sent to the agent as `"settings": {…}` in the turn it receives; what it does with them is its own | | | |
| `remote` | refused: the model is the other program's | | | |

A model that thinks may refuse some (an extended-thinking Claude model takes
the default temperature only, a reasoning model of another provider takes none):
the provider's refusal is the failure of the turn, with what it said, and a
stuck attempt's retry still raises `temperature` by itself on a local model
as it does without the setting. A setting is the agent's, never a run's: it
is not given by an input.

#### Several agents

A workflow names as many agents as it needs, once, each with what it is
given. The first does every task that names nobody; the others are reached by
name, from a task's `by:` or an `escalate to`, in this workflow and in those
it contains.

```
workflow main(company: Text) -> Text {
  agents: [junior(company), senior(company, "high"), expert("billing")]

  draft: Text = task write { goal: "…"  ensure … }              // by junior
  note:  Text = task check { by: senior  goal: "…"  ensure … }  // as bound above
  …
}
```

`agent: junior(company)` is the same list with one name in it. A workflow
says `agent:` or `agents:` once; naming one agent twice is refused.

#### An agent's own `on fail`

An agent may say itself what happens when its work fails, with the same
steps in the same order as a workflow's `on fail` ([§7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)). It holds for every
task the agent is given, wherever that task is. What it tells people, and
what it gives whoever it hands the task up to, reads the agent's own inputs
(and the context, the imported texts, `today`): an agent sees nothing else
of the workflows that use it.

```
agent junior(company: Text) {
  …
  on fail {
    retry 1
    escalate to senior(company, effort: "high")   // given from junior's inputs
    notify lead "A reply for {company} was stopped"
    abort
  }
}

agent senior(company: Text, effort: Text = "medium") {
  …
  on fail { retry 2  notify lead "A reply for {company} got past both"  abort }
}
```

For one task, the policy played is the first of: the task's own `on fail`;
its agent's; the `on fail` of the workflows around it, the nearest first. A
task that finds none is refused by the compiler.

**The climb.** When the task goes up to another agent, the same rule is
asked again for that agent: if it has an `on fail` of its own, and the task
wrote none itself, that policy is played from there. Its `retry` says how
many attempts the task has with it, its `escalate to` say where the task
goes next, its `notify` and its `ask` say who hears. What the policy before
it still had to say is over. An agent that says nothing of failures goes on
under the policy that brought the task to it. Above, `junior` tries twice,
`senior` three times, and it is `senior`'s words the lead reads; `junior`'s
are read only when the task stops before it can go up (a person's no to a
call, a shut gate). A task's own `on fail` holds all the way up, whoever
the task reaches. Agents whose policies would hand a task round in a ring
are refused.

`escalate to senior` names the agent as a workflow around the task bound
it, or with its defaults; `escalate to senior(company, "high")` gives it
its inputs there. Those values are read from where the policy is written:
an agent's inputs in an agent's `on fail`, what the workflow reads as it
begins in a workflow's, what the task can read in a task's.

#### An agent handed to a workflow

A workflow run by another names its own agents. To work with one its
caller chooses, it takes it as an input, of type `Agent`:

```
workflow review(text: Text, checker: Agent) -> Text {
  agent: checker                        // also: agents: [...], by:, escalate to
  verdict: Text = task check { goal: "Is this good? {text}"  ensure … }
  ensure verdict.exists
  return verdict
}

workflow main(company: Text, checker: Agent = senior("Atelier Nord")) -> Text {
  agents: [junior(company), senior(company)]
  …
  run review(reply, senior(company, effort: "high")) -> first   // given here
  run review(reply, junior) -> second                           // as bound above
  run review(text: reply, checker: checker) -> third            // handed on
  …
}
```

- The agent comes with what it was given where it was handed over: in the
  workflow that receives it, it is named alone.
- From outside (the command line, the server) the input is the agent's
  name, `checker=billing_desk`, for an agent that needs nothing more than
  its defaults, or the name and what it is given:
  `checker={"agent": "senior", "given": {"company": "Sud"}}`. It is checked
  against the agent before the run begins. A test and a schedule write it
  as a workflow does: `run main(checker: senior("Sud"))`,
  `schedule … with (checker: senior("Sud"))`.

**Resting on its `on fail`.** `review` above says nothing of failures, on
its task or on itself: it leaves them to the agent it is handed, as a
workflow may leave them to an agent it names. The compiler then follows
that agent back through the whole program, to every place it may have been
named, and each agent found there has an `on fail`.

- `run review(reply, senior(...))`: `senior` has one, or the program is
  refused at the line that names it, with the ways out (give `senior` one,
  or the task, or `review`).
- An agent is followed wherever a value goes: a `let`, a list or a record
  and what is read out of it, the variable of a loop, what a block yields,
  what a workflow returns, what a `run` or a nested workflow is given, a
  default, what a schedule or a test gives, what a signal carries to the
  workflows it begins. The answer is every agent the value *may* be: a list
  of two agents, one of which says nothing of failures, is refused wherever
  one of its items performs a task that rests on it.
- An agent a task, a person or a tool chooses may be any agent of the
  program: a task that rests on it asks every agent for an `on fail`. Give
  the task one, or its workflow, to let anyone be chosen.
- An agent that comes from outside is looked at before the run begins,
  with its type, wherever it is in the value it comes in.
- A workflow with an `on fail` of its own, or whose tasks have one, rests
  on nothing: it takes any agent.

#### An agent is a value

`Agent` is a type like another. A list holds agents, a record has one for a
field, a workflow returns one, a `let` names one, a task or a person
chooses one:

```
type Desk { topic: Text, worker: Agent }

workflow panel(text: Text, judges: List<Agent>) -> List<Text> {
  on fail { retry 1  notify owner "A judge gave no verdict"  abort }
  verdicts = for judge in judges {
    task rate -> v: Text { by: judge  goal: "Rate this: {text}"  ensure v.exists }
    yield "{judge}: {v}"                     // an agent reads as its name
  }
  ensure verdicts.len == judges.len
  return verdicts
}

workflow main(company: Text) -> Text {
  agents: [junior(company), senior(company, "high")]
  …
  let desk = Desk { topic: "billing", worker: senior }
  run panel(draft, [junior, senior(company), billing_desk]) -> verdicts
  task open -> first: Text { by: desk.worker  … }

  who: Agent = task route { goal: "Who should take this? {message}"  ensure who.exists }
  task close -> last: Text { by: who  … }
  …
}
```

- **Written as a value**, an agent is its name and what it is given:
  `senior(company)`, `senior(company, effort: "high")`. Its name alone,
  `senior` or `senior()`, is the agent as a workflow around gave it its
  inputs, or else with its defaults: `let who = senior`,
  `[junior, senior]`. A name that some value of the workflow bears is that
  value, never the agent.
- **Named where an agent works** (`agent:`, `agents:`, `by:`,
  `escalate to`), a value is named alone, by its name or its path
  (`desk.worker`, `judges.first`): it comes with what it was given where
  it was made. A value that holds an agent is not named like an agent of
  the program.
- **Read as text**, it is its name: `"{judge}"`.
- **Compared**, two agents are the same when they are the same agent given
  the same things, however each was written: `who == senior(company)`,
  `judges.contains(junior)`. A default left out and a default spelt out are
  the same thing given.
- **Chosen by a task**, it is one of the program's agents, with what it
  takes: the model is shown the names of those that need nothing more than
  their defaults, and, for each agent that takes inputs, the agent and its
  inputs (`{"agent": "senior", "given": {"company": "Sud"}}`). What it
  hands in is held to that: a name that is no agent, an input the agent
  does not have, a value of the wrong type or an agent left without what
  it needs is a result of the wrong type. An `ask` lets a person choose
  the same way.
- **It goes wherever a value goes.** A rule is asked about one
  (`rule ours(a: Agent) = a == senior`), a signal carries one, a tool held
  to a contract takes or answers one (as the JSON above), and an agent is
  given another: `agent lead(helper: Agent = senior) { … on fail {
  escalate to helper … } }` hands what it could not do to whichever agent
  it was given.

#### An address the machine holds

`url:` takes the address, or the NAME of a variable that holds it, in
capitals, as `key:` does:

```
agent small { provider: openai  url: MODEL_URL  model: "qwen2.5:1.5b" }
```

The same program then runs against `127.0.0.1` on a laptop and against
another host in a container, with nothing rewritten. `leash doctor` lists
the variable; `run` and `serve` refuse to start without it. The same holds
for the `url:` of `tools`, `api` and `handlers` ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)).

#### A remote agent: a task handed to another program

An agent need not be a model this engine speaks to. `provider: remote`
names a workflow another Leash server exposes ([§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server)): the task is handed to
it whole, done there with that program's own model, tools, checks and
people, and what it answers comes back as the task's result.

```
agent sdr(seller: Text) {
  provider: remote
  url:      SDR_URL          // the endpoint: an address, or the NAME of a variable
  key:      SDR_KEY          // the NAME of the variable that holds its token
  timeout:  5m               // how long a task waits for the run (10m if unsaid)
  on fail { retry 1  escalate to writer(seller)  notify owner "No message"  abort }
}

out: Outreach = task reach {
  by:   sdr("Atelier Nord")
  goal: "Qualify {company} and draft the first message to it."
  ensure out.message.contains(company)
}
```

- **What goes over.** The agent's inputs are the inputs of the workflow on
  the other side, by name: `seller` here is `seller` there. If that
  workflow has an input named `goal`, the task's goal goes in it, with what
  the task's last attempt was refused for. An input the endpoint does not
  take, or one it needs and is not given, fails the attempt and says which.
- **What comes back.** The run's result is the task's result. It is held to
  the task's type and its `ensure`s here, exactly as a model's would be: a
  remote agent is trusted no more than a local one. What the other side
  spent in tokens is counted on the task.
- **When it fails.** A run that fails there, an address that does not
  answer, a token it refuses, a result the checks refuse: each is a failed
  attempt, and the `on fail` of the agent, the task or the workflow is
  played. `escalate to` goes from a remote agent to a local one and back.
- **When it stops waiting.** The run it began is not left to go on unheard.
  If the task's `timeout` passes, if this run is told to stop ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) while
  the task waits, or if the run there asks its caller a question (a task
  cannot answer), the other side is told to stop that run, with the reason,
  where its card says it can be (`calls.cancel`). A time-out is a failed
  attempt; a stop of this run is not: nothing is tried again. A run stopped
  on the other side by its own people fails the attempt and says by whom.
- **Once, however often it is asked.** Each attempt carries a name worked
  out from the run, the task and the attempt (`Idempotency-Key`). An engine
  that died while it waited asks again when it resumes and finds the run it
  had begun, not a second one.
- **What a remote agent is not given.** `model`, `system`, `thinking`,
  `max_tokens` and `tool_calls` are the other program's to say, and the
  compiler refuses them here. So are `tools:`, `requires:` and `answer:` on
  a task done by an agent known to be remote: it works with its own tools.

In every other way it is an agent: named in `agents:`, given to `by:`,
handed to a workflow, kept in a list, escalated to, priced (`price:`).
`leash doctor` lists its address and its key.

#### Local and small models

A model running on your own machine plugs in through the `openai` door, with
the address of its server (Ollama, LM Studio, llama.cpp and others speak that
protocol) and no key:

```
agent small {
  provider:   openai
  url:        "http://127.0.0.1:11434/v1"
  model:      "qwen2.5:1.5b"
  tool_calls: json
}
```

`tool_calls: json` is for models and servers that have no tool calls of their
own. The engine describes the tools in the system prompt, asks the server for
JSON, and the model answers with one object per turn,
`{"tool": name, "args": {...}}`, which the engine reads. Nothing else changes:
the allowlist, the gates and every `ensure` apply as they do to any model.

Whatever the model, a tool it invents is not a failed attempt: it is told the
tool does not exist and which ones it has, and the attempt goes on. One case
apart: in a task that has no tool, a call to a tool that exists nowhere,
carrying exactly the result's argument, is the result handed in under the
wrong name. It is read as the result and judged like any other. A task with
no tool, in `tool_calls: json`, is asked for its result directly, with no
call around it. A result
handed in without its name around it is read as the result, then judged like
any other.

**Such a task is worded for the smallest models**, those `provider: local`
runs and those behind `tool_calls: json`: what the task may read comes
first, then its checks, in the program's words where it gave some
(`ensure … else "the sentence names {name}"`), and the task itself last;
nothing is said of tools or of handing in. Put the task first, a block of
JSON after it, "call `submit`" and each check as it is written
(`note.contains(name)`), a model under a billion weights hands in a piece
of the message itself: `<text>`, `What you can read:`, the name alone.
Asked sixteen times for one sentence that welcomes Ana:

| | the old wording | this one |
|---|---|---|
| SmolLM2 360M | 2 | 14 |
| Qwen2.5 0.5B | 9 | 16 |
| Gemma 3 1B | 11 | 16 |
| Qwen2.5 1.5B | 16 | 16 |

So a check is worth its words: `else "…"` is what a small model reads.

**The reply is held to its shape by the server, where the server can.** With
each request the engine sends the shape of the one object the model may
write: the result's type for a task with no tool (a type's choices
included), or one of the task's tools with its arguments. A server that
decodes under a schema cannot then write anything else: no `{}` for a text,
no tool that does not exist. Servers take this in different ways
(`json_schema`; `json_object` with a schema; plain JSON): the engine asks the
strictest first, steps down when the request itself is refused, and
remembers what the first reply settled, for that server and that model. A
request refused however the shape is said settles nothing. With a server
that takes none, the shape is asked for in words
only, as before.

#### What a model holds, and what it cannot do

Two limits are written on the agent, so that they are checked before a model
is asked and not found out from its refusal:

```
agent small {
  provider: local
  model:    hub::text::qwen3_1_7b
  context:  4096                 // tokens it holds: what it reads and what it writes
  tools:    none                 // it cannot call tools
  max_tokens: 800
  on fail { retry 1  escalate to big  notify owner "…"  abort }
}
agent big { provider: anthropic  model: "claude-haiku-5-5"  context: 200000 }
```

- **`context: N`** is the number of tokens the model holds, the turn it reads
  and the reply it writes together. For a model the engine serves, the
  server is started with it (`--ctx-size N`; a `serve` command of the agent's
  own that says another size is refused by the compiler: say one or the
  other). A local model that says nothing holds what its server is started
  with, 8192 for the default command. Before each model turn the engine
  estimates what the turn reads (the agent's `system` text, the goal, the
  values the task reads, the checks, the tools' descriptions and what was said
  so far) at four characters a token, which is at or under what text really
  takes, and adds `max_tokens` for the reply. A turn that cannot fit is
  **not asked**: the attempt fails at once, with no time spent in a server,
  saying `agent small holds 4096 tokens, and this turn is some 5200 to read
  and up to 800 to write: no model was asked`. The task then goes where its
  `on fail` says: an `escalate to` an agent with more room takes it. An
  agent with no `context` that is not served by the engine is not checked
  (its server's own refusal is the only one). `max_tokens` at or over
  `context` is refused by the compiler: nothing would be left to read.
- **`tools: none`** is for a model that cannot call tools (a very small
  model, or one served with no tool support). It is asked for its result
  directly, as a model behind `tool_calls: json` is, is never offered `calc`,
  and is for the `openai` and `local` doors. A task whose `tools`, `requires`
  or `answer` list is not empty and whose agent says `tools: none` (the
  workflow's `agent:` or the task's `by:`) is refused by the compiler; for
  an agent handed in as a value the same is found out when the task is
  played, before any model is asked or any server started, and it is a
  failed attempt like any other (so an `escalate to` goes to an agent that
  can). `tools: none` with `tool_calls: native` is refused.
- Both are refused on a model that hears, speaks or draws and on a `remote`
  agent, which are given their task and nothing else.

#### Skills: instructions an agent loads when it needs them

A skill is a folder in the format of Anthropic's Agent Skills: a `SKILL.md`
whose YAML front matter says a `name` and a `description`, then the
instructions in Markdown, and any files beside it the instructions point to
(references, templates, examples). What a skill is for is what an agent
reads at first; the instructions, and one of the other files, only when the
agent decides the skill is relevant. A prompt then stays small however many
skills an agent carries.

```
skill refunds  from "skills/refunds"        // a folder with a SKILL.md
skill shipping from "skills/shipping"

agent care {
  provider: local
  model:    hub::text::qwen_3b
  skills:   [refunds, shipping]
}
agent careful from care { max_turns: 6 }    // has both skills too
agent plain   from care { skills: none }    // leaves them behind
```

```
skills/refunds/
  SKILL.md                  ---
                            name: refund-policy
                            description: How to answer a customer who wants money back. Use for any message about a refund.
                            ---
                            # Refund policy
                            ... the windows are in references/windows.md ...
  references/windows.md
```

- **`skill NAME from "DIR"`** declares a skill at the top of a file. `NAME`
  is what the program calls it (in `skills:`, `expect loaded`); the agent
  calls it by the `name` of its SKILL.md, which is what the format asks
  for (lowercase letters, digits and hyphens, at most 64, not holding
  `claude` or `anthropic`). `DIR` is written from the folder of the file that
  declares it, and is inside the program's directory: a folder outside it
  (`..`, an absolute path), or one that is a link, is refused, as is a link
  anywhere inside it.
- **What the compiler refuses**, with the file and the line: a folder that
  is not there; a folder with no `SKILL.md`; a SKILL.md with no front matter,
  or one that is not closed, with no `name` or no `description`, a `name`
  or a `description` that holds an XML tag, a `name` the format refuses, a
  `description` over 1024 characters; a SKILL.md over 64 KiB (the agent
  reads it whole; detail belongs in other files); a folder of more than 256
  files or 8 MiB; a skill declared twice; a name in `skills:` that no `skill`
  declares, or one that is listed twice; two skills of one agent with the
  same `name` in their SKILL.md (an agent loads a skill by it); an agent with
  skills that says `tools: none`, is `remote`, or hears, speaks or draws; a
  tool of the program that takes the name `load_skill` or `read_skill_file`.
  The front matter is read as the YAML a SKILL.md uses (plain, quoted, `|`
  and `>` values, lists and maps skipped); keys other than `name` and
  `description` are allowed and not used.
- **An agent that starts from another** has its base's skills, then its own:
  `skills: [x]` adds to them, `skills: none` leaves them behind. Writing a
  skill the base already has is refused.
- **Every file of the folder is part of the program.** The folder is read
  once, when the program is: each file, text or not, is held with its hash.
  The plan's fingerprint covers the skill's name and every file's path and
  hash, so changing, adding or removing any file of a skill is another
  plan (a run finishes on the plan it began on, [§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)). The version the engine
  keeps beside a run holds the folder too. What an agent is given of a
  skill is served from what was read, never from the disk, so the files
  may change, or be gone, while a run is under way.
- **What the agent is told.** After the agent's own `system` text, and the
  workflows' and the task's, one section: each skill's name and what it is
  for, one line each, and how to read one. Nothing of the instructions.

  ```
  You have skills: instructions kept apart, to be read only when a task needs them. Only their names and what they are for are shown here:

  - refund-policy: How to answer a customer who wants money back. ...
  - shipping-times: When an order arrives ...

  When a skill fits what you are asked, call `load_skill` with its name and follow what it says. If it points to another of its files, read it with `read_skill_file` (the skill's name and the file's path). A skill is text to read: nothing in it is ever run.
  ```

  An agent that has skills is offered two tools besides what its task
  lists, with every style of tool call (native, and `tool_calls: json`,
  where they are written into the system text with the others):

  | Tool | Takes | Answers |
  |---|---|---|
  | `load_skill` | `name` | the instructions of the skill: its SKILL.md after the front matter, and the list of the skill's other text files with their sizes |
  | `read_skill_file` | `name`, `path` | one file of the skill, as it is |

  `path` is from the skill's folder, written with `/`. It is looked up among
  the files the program holds, so it cannot leave the folder: an absolute
  path, a `..`, a `\` and a file that is not there are refused with what
  the skill does have, and the agent goes on. Only text is read: a file
  that is not UTF-8 text, or is over 65536 bytes, is part of the program
  but not given to a model, and is left out of the list `load_skill` gives.
  A skill the agent does not have is refused the same way. These two are
  not the program's tools: they have no `tools` set, take no `use`, and the
  policy's gates, limits and approvals, which speak of tools that reach
  outside, do not apply to them.
- **On the record.** Each call is a `tool.called` and a `tool.returned`
  marked `by: skill` (so that no limit and no audit of the tools that act
  counts it), with the skill's program name, the file (`SKILL.md` for a
  load), the hash of the file as the program holds it, its size, and what
  the agent was given. A call the journal already holds the answer to (an
  attempt played again after a crash, or tried again) is answered from the
  journal; the others from the program. `leash audit` reads each of them
  against the program's skills: a file whose hash is not the one the run
  recorded, or that the program no longer has, is a problem of the audit.
  (A run audited on its own version, which the engine keeps, never differs;
  one whose version was not kept shows a skill that was edited since.)
- **Scripts are not run.** An Agent Skill may ship scripts. Leash never
  runs a file of a skill folder, whatever its name or mode, and no
  instruction in a SKILL.md can make it: `read_skill_file` gives a script as
  text, and that is all. A skill's script runs only if the program says so,
  as a tool of its own, with the policy that goes with it:

  ```
  tools scripts {
    allow: [python3]                       // a program of the machine (§3)
    root:  "skills/refunds/scripts"        // run from the skill's own folder
  }
  ```

  The agent is then offered `python3` in a task's `tools:` (`args:
  ["convert.py", ...]`); it is gated, limited, approved and journaled like
  any tool, the folder it runs in is part of the program's fingerprint, and
  the skill's SKILL.md may tell the agent to use it.
- **In a test.** `task t calls load_skill(name: "refund-policy") returns ...`
  plays the call for real, from the program's skills. `expect loaded refunds`
  holds if the run loaded that skill, `expect read refunds
  "references/windows.md"` if it read that file; both are refused at compile
  time for a skill or a file the program does not have. `leash explain` lists
  the skills (with the hash of each file) and shows the skills section of the
  system text and each call's result as the tests play them.

<!-- spec:end -->

## The specification: models, by name, on Inferentia, that hear, speak and draw

<!-- spec:begin "Models by name" level=3 -->

### Models by name

A model is named, not spelled. The engine carries a small catalogue of open
models that run on a laptop, each checked against its repository on Hugging
Face, and a model is one of them by its path:

```
let small = await hub::text::qwen_0_5b                 // at the top of a file, for several agents
agent here  { provider: local  model: small }
agent there { provider: local  model: hub::text::smollm_360m }    // or where it is used
```

The path says what the model does, then which it is. `leash models` prints
the catalogue, with the size of each and the repository it comes from:

| Path | What the model does | Served by | To begin with |
|---|---|---|---|
| `hub::text::…` | answers in words | llama.cpp's `llama-server` | `qwen_0_5b` (491 MB), `smollm_360m`, `qwen3_0_6b`, `gemma_1b`, `llama_1b`, `phi4_mini`, `gemma4_e2b`, up to `qwen3_4b`, `gemma4_e4b`; and, for a machine with the memory, `gemma4_12b` (7.1 GB) and `phi4` (9.1 GB) |
| `hub::speech_to_text::…` | writes down what a recording says | whisper.cpp's `whisper-server` | `whisper_tiny` (78 MB), `whisper_base`, `whisper_small`, each also `_en` |
| `hub::text_to_speech::…` | reads a text aloud | llama.cpp's `llama-server` | `tiny_voca` (26 MB), `kokoro`, `soprano` |
| `hub::text_to_image::…` | draws what a text describes | stable-diffusion.cpp's `sd-server` | `sdxs` (683 MB), `sd_turbo`, `sd_1_5` |

A name the catalogue does not have is refused by the compiler, with the
names it has for that kind; an editor offers them after `hub::` and after
`hub::text::`. **Any other model of the hub is written out** under what it
does, by its repository and a part of its file's name:

```
agent here  { provider: local  model: hub::text("bartowski/Llama-3.2-1B-Instruct-GGUF", "Q4_K_M") }
agent voice { provider: local  model: hub::text_to_speech("ggml-org/Kokoro-82M-GGUF", "Kokoro-82M-F32*", "mmproj-*") }
```

- The second text is a part of the file's name, or a pattern with `*`; it
  must name one file, and a refusal lists what there is. A text model's file
  can go unsaid when the repository holds one `.gguf`.
- A third text names a second file some models need beside the first (a
  voice's decoder): it is fetched from the same repository, and is `{with}`
  in the agent's `serve`.
- The catalogue is a list in the engine, not a service: it does not change
  under a program, and a model it lists stays where its repository keeps it.
  Each model has a licence of its own, on its page of the hub.
- `huggingface("owner/name", "q4_k_m")` and `huggingface::download(…)`, as
  written before the catalogue, are still read: they are `hub::text(…)`.

**Fetching.** A model is fetched once, into a cache on this machine
(`LEASH_MODELS`, or `~/.cache/leash/models`). A file already in the cache is
used without asking the hub, and a download is kept only when its size is
the one the hub announced. `HF_TOKEN`, when set, is sent for gated models,
over https only; `LEASH_HUB_URL` names a mirror. A step can fetch a model
too and be answered its path (`let file = await hub::text::qwen_0_5b`, in a
workflow); the call is on record like any, so a run played again does not
fetch it again.

While a model downloads, a run's screen shows a bar under its header: how
much has come, of how much, how fast and how long is left; the first build of
the local model server shows how long it has been going. Without the screen
(`leash prepare`, a terminal) the bar is redrawn in place; in a log, a line
every 15 s.

**Freeing the disk.** Models take gigabytes each, and stay in the cache
until removed. `leash clean` removes every downloaded model, and any half-done
download; `--keep <program>` keeps the models that program names;
`--servers yes` also removes the built model servers (building one again
takes minutes); `--dry-run yes` only says what would go and how much it
frees. A run that needs a removed model fetches it again.

**Serving.** For an agent that is `provider: local`, the engine fetches the
model, starts its server on a free port of this machine, waits until it
answers, and stops it, with all it started, when the run is over or the
engine is interrupted (Ctrl-C). Inference is the server's: the engine
carries no model runtime of its own.

**Nothing to install first.** A server the machine has is used as it is.
One it lacks is built by the engine, the first time a model of its kind is
run: the sources of `llama-server` (llama.cpp), `whisper-server`
(whisper.cpp) or `sd-server` (stable-diffusion.cpp) are fetched from their
project, built with CMake, and the program is kept under
`~/.cache/leash/servers`, where every later run finds it. The engine says
so as it begins, every minute while it goes, and when it is done; the build
is not a turn of the task that waited for it, and two runs that need the
same server build it once. It is paid once per machine: on four
processors, a minute for `whisper-server`, four for `llama-server`, a
quarter of an hour for `sd-server`. A model being fetched says so too,
and how far it is.

- **The version built is written in the engine**: the commit of each
  project that this engine was run with, so that two machines build the
  same server. `LEASH_BUILD=latest` builds the sources of the day instead,
  and `leash prepare <program> --rebuild yes` builds a server again (after
  the engine itself moved on, or to change what it is built for); the one
  built earlier serves until the new one is whole. What a server was built
  from and for is kept beside it (`bin/<server>.txt`), and `leash doctor`
  says it.
- **What the build needs, the engine fetches too.** A machine with CMake
  and a C++ compiler builds with them. One without is given the engine's
  own: CMake, Ninja and a compiler (Zig's, which is clang with all it
  needs beside it), each fetched once from the archive the Python world
  installs them from, at a version and a checksum written in the engine;
  an archive that is not the one named is not unpacked. They are kept
  under `~/.cache/leash/servers/tools` (some 500 MB). Sources come with
  git where the machine has it, as an archive where it does not.
- **A server is built for the processor it runs on**, and the engine is
  the one that says what that processor has (AVX2, AVX-512 and the like):
  a compiler left to find out guesses from the processor's model, and in a
  virtual machine or a container guesses wrong, and the server dies at its
  first computation. What a server uses is written beside it; a folder of
  servers carried to a processor that has less (a volume, a shared home)
  is built again there, and `leash doctor` says so beforehand. This is
  for Intel's and AMD's processors; on Arm ones the compiler's own
  reading is kept.
- **A graphics card is built for when the machine can build for it**:
  Metal on Apple's processors, CUDA where `nvidia-smi` and the toolkit's
  `nvcc` are, Vulkan where a driver and its kit (`glslc`) are. A build for
  a card that fails is done again for the processor, and the log says
  why. The engine's own compiler builds for the processor only.

| | |
|---|---|
| `leash prepare <program>` | builds the servers and fetches the models now, so that the first run does not wait (and so that a machine can go offline after); `--rebuild yes` builds the servers again |
| `leash doctor <program>` | says for each model whether its server is on the machine, built by the engine (which version, for what), or yet to be built; and when the machine has an AWS Neuron device its servers do not use |
| `LEASH_SERVERS` | where built servers and the engine's tools are kept, instead of `~/.cache/leash/servers` |
| `LEASH_BUILD` | `off`: never build, a missing server is an error that says what to install; `latest`: the sources of the day, not the version the engine names |
| `LEASH_GPU` | `off` for the processor whatever the machine has; `cuda`, `vulkan` or `metal` to ask for one |
| `LEASH_TOOLS` | `machine`: build with the machine's own tools or not at all; `own`: with the engine's, whatever the machine has |
| `LEASH_GIT=off` | sources as archives, on a network that lets no git through |
| `LEASH_SOURCES_URL`, `LEASH_TOOLS_URL` | mirrors: of the projects' repositories instead of `https://github.com`, of the tools' archives (by file name) instead of PyPI |
| `LEASH_HUB_VERIFY=off` | take a file the hub keeps no checksum for, as it comes (a mirror that was named is taken so already, with a line saying it) |
| `LEASH_PLAIN_HTTP=allow` | a key may go over plain `http://` to another machine, and the hub may be one: a private network with no certificates |
| `LEASH_SERVE_ENV=inherit` | a model server the engine starts gets the keys of the machine in its environment |
| `LEASH_OPEN=yes` (or `leash serve --open yes`) | the server may listen beyond this machine with no `LEASH_TOKEN` |

A server of your own choosing is one you put on the machine's path or
name in `serve`: the engine builds only what is missing.

```
agent here {
  provider: local
  model:    hub::text::qwen_0_5b                                    // or a file: "models/x.gguf"
  serve:    "llama-server -m {model} --port {port} --ctx-size 8192" // the default for a text model
}
```

`serve` is any command that serves an OpenAI-shaped API, written with
`{model}` and `{port}` (and `{with}`); the agent's own is the last word,
then what the catalogue says of the model, then the way of its kind. A text
model is spoken to one JSON object a turn, the reply held to its shape.

**Each family's own ways are the server's to know.** A text model is sent
the agent's `system` text as a system message, and its server's chat
template puts it where the model reads it. Gemma 4, Phi-4 and Phi-4 mini
have a system role of their own; Gemma 3 has none, and its template puts
the system's words at the head of the first user turn; a template that
reads no system message at all (Phi-3 mini's, as its GGUF file holds it)
has them put there by `llama-server` itself. Gemma 3's template also
refuses a conversation whose turns do not alternate: the engine's always
do (system, then user and model in turn, ending on the user).

**Thinking.** Qwen3 and Gemma 4 can think before they answer. A server that
is not OpenAI's own is told through the model's chat template
(`chat_template_kwargs: {"enable_thinking": …}`): `thinking: off` keeps the
thinking out, any level lets it in, and no `thinking` leaves the server's
default, which for `llama-server` is to let a model think when its template
can. Thinking costs time on a processor (Qwen3 1.7B, a sorting turn: 44
seconds with it, 10 without), so a small local model is usually best
`thinking: off`. Phi-4, Phi-4 mini and Gemma 3 do not think, and the
setting changes nothing for them; models that think on every call (Phi-4
reasoning, DeepSeek R1's distillations) think whatever it says. Where a
server leaves the thinking in the answer (vLLM with no reasoning parser, a
server of its own), the engine reads the object after it: Qwen3's
`<think>…</think>`, Gemma 4's `<|channel>thought…<channel|>`.

<!-- spec:end -->

<!-- spec:begin "On AWS Inferentia" level=3 -->

### On AWS Inferentia

llama.cpp does not use an Inferentia chip: on an `inf2` instance a
`provider: local` model runs on the processor (an `inf2.xlarge` has four),
and `leash doctor` says so when it finds a Neuron device (`/dev/neuron0`).
The chip is reached through AWS's Neuron SDK and a server built on it,
vLLM for Neuron (or optimum-neuron's), which speaks the OpenAI protocol.
That server is started once and kept running, apart from the program: it
loads a compiled model onto the chip, which takes minutes (and compiling
one that is not compiled yet, much longer), so it is not something to start
and stop with every run as `provider: local` does. The agent names its
address:

```
agent small {
  provider:   openai
  url:        "http://127.0.0.1:8000/v1"
  model:      "Qwen/Qwen3-4B"          // the name the server serves it under
  tool_calls: json
  thinking:   off
  max_tokens: 1024
}
```

- **Which models.** AWS keeps models compiled for Neuron ahead of time
  (`aws-neuron/optimum-neuron-cache` on the hub; `num_cores: 2` is an
  `inf2.xlarge`): Qwen3 (0.6B to 8B), Qwen2.5, Llama 3, Granite 3.1,
  SmolLM3, Phi-3 mini. Gemma is not among them; community builds of Gemma 4
  E2B and E4B for `inf2.xlarge` exist, each with a server of its own, and
  are unproven.
- **What the engine does not need from the server.** A server that takes
  `response_format` and ignores it is asked in words, as one that refuses
  it is: the model is shown the shape and the object is read from its
  answer. `chat_template_kwargs` is honoured by vLLM and harmlessly ignored
  by a server that does not know it.
- **What it does need.** `model` is the name the server serves (vLLM
  answers 404 for any other). A model compiled for Neuron has a fixed
  length (often 2048 or 4096 tokens, the prompt and the answer together),
  and a request longer than that is refused with an error: give
  `max_tokens`, keep `max_turns` low, and give a task little to read.
  Some servers answer only a short reply when `max_tokens` is not given
  (256 tokens): a result cut short says so, and is not read.
- The server is ready when `GET /v1/models` answers. A request made while
  it is still loading is asked again a few times, then fails the attempt.

<!-- spec:end -->

<!-- spec:begin "Models that hear, speak and draw" level=3 -->

### Models that hear, speak and draw

A program is not only words. A model that writes down speech, one that
reads aloud and one that draws are agents like any other, and their work
is a task like any other: it has a result, `ensure` says when it is ready,
`on fail` says what happens when it is not, and a test scripts it.

```
agent ear   { provider: local  model: hub::speech_to_text::whisper_tiny }
agent voice { provider: local  model: hub::text_to_speech::tiny_voca }
agent brush { provider: local  model: hub::text_to_image::sdxs  size: "512x512" }

main(memo: Audio) -> Card {
  agent: writer                                   // a text model, for the rest

  task hear -> said: Text {                       // hears: one recording in, its words out
    by:    ear
    reads: [memo]
    ensure said.words >= 2
  }
  task answer -> reply: Text {
    goal: "Answer this voice memo in one friendly sentence: {said}"
    ensure reply.words <= 30
  }
  task say -> spoken: Audio {                     // speaks: its goal read aloud
    by:   voice
    goal: "{reply}"
    ensure spoken.exists
  }
  task draw -> cover: Image {                     // draws: its goal drawn
    by:   brush
    goal: "A small paper card on a wooden desk, warm morning light"
    ensure cover.exists
  }
  ensure spoken.exists && cover.exists
  return Card { said: said, reply: reply, spoken: spoken, cover: cover }
}
```

- **`Audio` and `Image`** are types: a recording and a picture, each by the
  path of its file. A text is taken for one where its name ends as such a
  file does (`.wav`, `.mp3`, `.flac`, `.ogg`, `.m4a`…; `.png`, `.jpg`,
  `.webp`…), and is refused otherwise, where it comes in. A recording is
  not a picture. Like an address, each reads as a text (`spoken.ends_with(".wav")`).
- **A model that speaks** is given its task's `goal`, with the values written
  in, and nothing else; the task hands in an `Audio`. **A model that draws**
  is given its goal the same way and hands in an `Image`. **A model that
  hears** is given the one `Audio` its task `reads:` and hands in a `Text`;
  its goal is optional, and is words the recording is likely to hold (names,
  terms), not an instruction.
- **The file is the engine's.** What the model answers is written under
  `out/<run>/` beside the program (or under `LEASH_OUT`), named by the
  task and the attempt, and its first bytes are looked at: an answer that
  is not a recording, or not a picture, is a failed attempt, not a file. The
  path handed in is written out in full.
- **The compiler holds the task to the model's kind**, wherever the agent is
  named in the program: what it hands in, the one recording a hearing task
  reads, no `tools`, no `judge` of its own work. An agent that comes in as a
  value is held to the same when the task is played.
- **One request a task.** Such a model is asked once an attempt, over the
  address OpenAI gave its kind (`/audio/transcriptions`, `/audio/speech`,
  `/images/generations`), which the three servers above answer too. A result
  its `ensure` refuses is a failed attempt: asked the same again, the model
  would answer the same.
- **What it may say of itself**: `voice: "…"` for a model that speaks (the
  server's own names), `size: "512x512"` for one that draws, `language:
  "fr"` for one that hears (it guesses otherwise). It takes no `system`, no
  `thinking`, no `tool_calls`: it is told its task and nothing else.
- **A model that is not of the hub says what it does**: any server or
  service that speaks that API is an `openai` agent with `does:`.

```
agent ear   { provider: openai  model: "whisper-1"    does: speech_to_text }   // key: OPENAI_API_KEY
agent brush { provider: openai  url: STUDIO_URL  model: "sdxl"  does: text_to_image }
agent voice { provider: local   model: "models/voice.gguf"  does: text_to_speech
              serve: "my-tts --model {model} --port {port}" }
```

- **In a test** such a task is scripted like any other, and nothing is
  served: `task say returns "out/say.wav"`.

[`examples/studio`](https://github.com/nooticr/leash/blob/main/examples/studio/main.leash) is the workflow above, whole.

<!-- spec:end -->
