# Declaring an agent

An `agent` block says, in one place, which model does a program's work and on
what terms. This section declares one for the order desk of
[Workflows](ch04-00-workflows.md): an agent that writes a customer a
thank-you sentence. It starts with two lines and grows a setting at a time.

## The smallest agent

*Listing 5-1: one agent, one task (desk/main.leash)*

```leash
agent writer {
  provider: local
  model:    hub::text::qwen_0_5b
}

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

- `agent writer` declares an agent named `writer`. Agent names are lowercase,
  like workflow names.
- `provider:` is the door the agent plugs in through. `local` means a model
  the engine fetches once, keeps in a cache, and serves on this machine.
- `model:` says which model. `hub::text::qwen_0_5b` is Qwen2.5 0.5B, the
  smallest entry of the engine's catalogue: about 500 MB, and it runs on a
  laptop with no graphics card.

`main` names no agent, and its task names none either. That is allowed in one
case: when the program has exactly one agent and that agent takes no inputs,
every task is that agent's. A second agent makes the choice yours, and the
compiler asks you to make it:

*Listing 5-2: two agents, and nobody named*

```leash,fails
agent a { provider: local  model: hub::text::qwen_0_5b }
agent b { provider: local  model: hub::text::qwen3_4b }

main(name: Text = "Ana") {
  return task "A welcome note for {name}"
}
```

```text
main.leash:5:3: task `answer` has no agent: add `by: name`, or `agent: name` on a workflow above
```

`agent: a` on the workflow gives every task inside it to `a`; `by: b` on a
task gives that task to `b`. Both are covered with tasks in
[Tasks](ch06-01-tasks.md) and with several agents in
[Variants, fallbacks and agent values](ch05-03-variants.md).

The form of the block:

```leash,fragment
agent <name>[(<input>: <type> [= <default>], ...)] [from <base>] {
  provider: <provider>
  model:    "<model id>" | hub::<kind>::<name> | <model name> | <input>
  <setting>: <value>
  ...
  price { input: "<per million>"  output: "<per million>"  currency: <CODE> }
  on fail { ... }
}
```

Inputs are below, in [Agent inputs](#agent-inputs); `from` is in
[Variants, fallbacks and agent values](ch05-03-variants.md).

## A hosted model, and its key

Most programs in production use a hosted model. Here is the same writer on
Claude Haiku, through Anthropic's API:

*Listing 5-3: an agent with a key (desk/main.leash)*

```leash
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

`model:` is now the provider's own id for the model, in quotes. `key:` is the
**name of a variable** that holds the key, never the key: the program is a
file you commit, review and share, and a key does not belong in it. The engine
reads the variable from the environment, from a `.env` file beside the
program (lines of `NAME=value`), or from the file `--env-file` names. A key
written as text is refused:

*Listing 5-4: a key written in the file*

```leash,fails
agent writer { provider: anthropic  model: "claude-haiku-5-5"  key: "sk-123" }

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:1:64: `key:` names the environment variable that holds the key, written without quotes (`key: MY_API_KEY`); the key itself is never written in a program
```

`leash doctor` lists what a program needs from the machine and what is
missing, before you try a run:

```bash
leash doctor desk
```

```text
agent writer             ANTHROPIC_API_KEY          MISSING
agent writer             anthropic claude-haiku-5-5
```

`url:` works the same way. It takes an address in quotes, or the name of a
variable that holds one (`url: MODEL_URL`), so that one program can talk to a
server on `127.0.0.1` on your laptop and to another host in production with
nothing rewritten.

## Settings

An agent takes the settings below. Each changes what the engine sends the
model, or what it checks before it sends anything. Leave a setting out and
the provider's or the model's own default stands.

**Who and where.**

| Setting | Value | What it does |
|---|---|---|
| `provider:` | `anthropic`, `openai`, `http`, `local`, `remote` | The door; see [Providers and models](ch05-02-providers.md). |
| `model:` | `"id"`, `hub::text::name`, `hub::text("owner/repo", "file")`, a model named with `let` | Which model. |
| `key:` | a VARIABLE | The name of the variable that holds the key. Left out: `ANTHROPIC_API_KEY` or `OPENAI_API_KEY`, for the maker's own address only; with a `url:` elsewhere, no key is sent. |
| `url:` | `"https://..."`, or a VARIABLE | An endpoint other than the provider's default. |

**What the model is told and how it answers.**

| Setting | Value | What it does |
|---|---|---|
| `system:` | `"text {input}"`, or an imported text | The system prompt. It may read the agent's inputs. |
| `thinking:` | `off`, `low`, `medium`, `high`, `xhigh`, `max` | How much the model thinks before it answers. Unset keeps the model's default. |
| `temperature:`, `top_p:` | `0.3`, `0.9` (three decimals at most) | Sampling, sent with every turn. Claude models from 4.7 on take neither. |
| `stop:` | `["###"]` | Words that end the reply. |
| `seed:` | `7` | A seed, for providers that take one. |
| `parameters:` | `{ service_tier: "flex"  presence_penalty: 0.4 }` | What the provider takes and Leash has no word for. It is sent as you write it, and the compiler cannot tell you that a name is misspelt. |
| `max_tokens:` | a number | The longest reply. |
| `max_turns:` | a number | Model turns in one attempt at a task (a turn that calls a tool and then answers is two); 12 where nothing is said. On its last turn the agent is told to hand in what it has. |

**What the model can hold and do.**

| Setting | Value | What it does |
|---|---|---|
| `context:` | a number | The tokens the model holds, what it reads and writes together. A task that cannot fit is not sent, and the attempt fails at once; a long conversation [makes room](#a-conversation-that-grows-long). |
| `tools: none` | | A model that cannot call tools. It is asked for its result directly. |
| `tool_calls:` | `native`, `json` | `json` for a server with no tool calls of its own: the engine describes the tools in words and reads one JSON object a turn. |
| `interface:` | `chat`, `responses`, `oci` | How an `openai` agent is asked: over one of OpenAI's two interfaces ([OpenAI's Responses API](ch05-02-providers.md#openais-responses-api)), or in the form of [Oracle's service](ch05-02-providers.md#models-that-oracles-cloud-keeps). |
| `skills:` | `[name, ...]`, or `none` | The [skills](#skills) the agent may load. |
| `can:` | `["French", "contracts"]` | What it is good for, in your own words: for the program, to [choose among several](ch12-05-who.md#whoever-can-can), and for a model that chooses. The agent itself is not told. |

**Money and failure.**

| Setting | Value | What it does |
|---|---|---|
| `price { ... }` | `input`, `output`, optional `cached`, `currency` | Per million tokens, so that runs report money and money limits can hold. |
| `on fail { ... }` | actions | What happens when a task of this agent runs out of attempts. |
| `timeout:` | a duration | How long one whole answer of the model may take. For a `remote` agent, how long a task waits (10m if unset). |
| `tries:` | 1 to 20 | How many times one request is sent at most while the provider is busy or briefly down; 4 where nothing is said. |
| `concurrent:` | 1 to 10000 | How many requests to its model may be under way at once, over every run of the process. One more waits its turn. |

**For people.** `metadata: { owner: "support"  reviewed: "2026-11-02" }` says what you
want kept beside the agent. No model reads it and no run changes by it: it stands on
the page [`leash doc`](appendix-04-cli.md) writes. An `api`, a set of `tools`, a `db` and
`handlers` take it too.

**Rules and trust**, each with a section below: `rules:` and the house-rule
lines (`persona`, `ensure`, `forbid`, `fix:`, `disclose:`), `quarantined`,
and `spotlight:`.

**Models that are not about words**, covered in
[Providers and models](ch05-02-providers.md): `does:`, `voice:`, `size:`,
`language:`, and `serve:`, the command that serves a `local` model.

There is no `effort:` setting. How hard a model works is `thinking:`, and
how long it may go on is `max_tokens` and `max_turns`. The compiler lists what
an agent takes when it meets a word it does not know:

*Listing 5-5: a setting that does not exist*

```leash,fails
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  effort:   high
}

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:5:3: an agent takes `provider`, `model`, `does`, `serve`, `url`, `key` (or a sign-in: `oauth`, `basic`, `digest`, `aws`, `oci`), `headers`, `system`, `thinking`, `tool_calls`, `interface`, `tools`, `knows`, `skills`, `context`, `long_messages`, `long_answers`, `long_conversation`, `max_tokens`, `max_turns`, `tries`, `can`, `temperature`, `top_p`, `stop`, `seed`, `parameters`, `metadata`, `timeout`, `quiet`, `poll`, `concurrent`, `rest`, `price`, `choices`, `voice`, `size`, `language`, `takes`, `hears`, `max_file`, `max_turn_files`, `rules`, `quarantined`, `spotlight`, `record`, `on fail`, and house rules (`persona`, `ensure`, `forbid`, `fix`, `disclose`), not `effort`
```

The compiler also knows which provider takes which setting. Anthropic's API
has no seed:

*Listing 5-6: a seed for a provider that takes none*

```leash,fails
agent writer { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY  seed: 7 }

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:1:7: agent `writer`: `seed` is not taken by the Anthropic provider (the Messages API has no seed): leave it out, or give the agent a provider that takes it (`openai`, `local`)
```

and a `max_tokens` at or over `context` leaves nothing to read:

*Listing 5-7: a reply larger than the model*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_0_5b  max_tokens: 9000  context: 4096 }

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:1:7: agent `writer`: `max_tokens: 9000` leaves no room to read in a `context` of 4096 tokens
```

### A conversation that grows long

An agent that works with tools reads everything they answered again on each
turn. After thirty pages read or forty records looked up, that is more than its
model holds. The agent goes on all the same: before a turn that would not fit,
the engine takes the oldest answers it has already read out of the conversation,
and leaves a note in the place of each:

```text
(You have read this answer, of 3999 characters; it was taken away to make room for what follows. Call `page` again with the same arguments if you need it.)
```

- It happens for an agent that says its `context:`, for the local models, and
  for any other once its provider refuses a turn as too long.
- The task, its inputs and its checks stay, and so does what the agent has not
  read yet. An answer too long to fit by itself is cut and says so, unless the
  task can `escalate to` an agent with more room.
- A tool that does something (one that is not in `reads:`) is not said to be
  called again: its note says that it did what was asked.
- The journal says what went, as `context.trimmed`.

What an agent must still know at the end is better handed in along the way than
left in a conversation: give each page its own task in a `for`, and the results
to one that puts them together (see [`for`](ch03-05-control-flow.md#for)).

### Summing up what is long

What was taken away is lost to the agent until it calls again. It can read a
**summary** in its place, written by a workflow of your program:

*Listing 5-7b: long answers and long conversations, summed up*

```leash
use roles { owner }

api library {
  url: "https://library.example"
  tool page(n: Int) -> Text get "/pages/{n}" "One page of the report."
}

agent small  { provider: anthropic  model: "claude-haiku-5-5" }
agent reader {
  provider: anthropic
  model:    "claude-opus-5-6"
  long_answers:      digest over 8000 characters
  long_conversation: digest over 60000 characters keep 3 turns
}

/// What an agent keeps of something long.
workflow digest(said: Text untrusted, goal: Text = "") -> Text {
  task shorten -> short: Text {
    by:   small
    goal: "Sum the text up for this work, and keep names, numbers and dates.\n\nThe work: {goal}\n\nThe text:\n{said}"
    ensure short.len < 2000
    on fail { notify owner "a long text was not summed up" }
  }
  return short
}

main(question: Text = "What does the report say about tea?") -> Text {
  task answer -> found: Text {
    by:    reader
    tools: [page]
    goal:  "{question} Read the pages from 1 on."
    ensure found.len > 10
    on fail { notify owner "no answer" }
  }
  return found
}

test "a long page is read as its summary" {
  run main() as owner
  tool page when n == 1 returns "Tea, and tea again. ".repeat(500)
  tool page returns "The end."
  task answer
    calls page(n: 1)
    then calls page(n: 2)
    then returns "It says that tea is drunk."
  task shorten when goal.contains("tea") returns "Page 1: tea is drunk."
  expect result == "It says that tea is drunk."
  expect event context.summed 1 times
}
```

```bash
$ leash test . --holes off
ok    a long page is read as its summary  (23 events)
1 test(s), 0 failed
```

`long_answers` hands every answer of more than 8000 characters to `digest`
before the model has read any of it. In place of the page, `reader` is sent:

```text
(This answer had 10000 characters. Summed up:)
Page 1: tea is drunk.
```

`long_conversation` does the same with what was said and answered so far. When a
turn would read more than 60000 characters, all but the last 3 turns go to
`digest`, together with the summary from before, if there is one. `over 20 turns`
counts turns. Until the next time it is too long, the turns after the summary stay
whole: at least 3, and more as the conversation goes on.

- `digest` is **a workflow like any other**. Its first `Text` input takes what is
  long. An input named `goal` takes the goal of the task, so that it knows what
  matters. A cheaper model can do it, and its checks, its cost and its tests are
  yours.
- **It never fails the task.** When it fails, or what it returns is no shorter,
  the agent reads what it would have read without the setting.
- Your checks still read the whole answer of a tool, not its summary.
- What a person told the agent while it worked stays word for word.
- In a talk (`speakers`, `handoffs`), what everyone said so far is summed up, by turns or by characters.
- The journal keeps each summary as `context.summed`. A run that died and is
  played again reads it there, and pays for it once.

A person may write a long text too, and a conversation may go on over many runs:

*Listing 5-7c: long messages, and what was said in earlier runs*

```leash
use roles { owner, guest }

agent small { provider: anthropic  model: "claude-haiku-5-5" }
agent clerk {
  provider: anthropic
  model:    "claude-opus-5-6"
  long_messages:     digest over 4000 characters as "Message summary: {summary}"
  long_conversation: digest over 10 turns keep 2 turns
}

/// What the clerk reads of something long. Kept for a week: said again, it is not asked again.
workflow digest(said: Text untrusted) -> Text {
  task shorten -> short: Text {
    by:    small
    reuse: 7d at most 500
    goal:  "Sum this up in a few sentences, and keep names, numbers and dates.\n\n{said}"
    ensure short.len < 1500
    on fail { notify owner "a long text was not summed up" }
  }
  return short
}

session talk by customer { window 50 turns  keep 30d }

main(customer: Text, message: Text) -> Text {
  access { run: [guest] }
  conversation: talk(customer)
  task reply -> answer: Text {
    by:   clerk
    goal: "Answer the customer: {message}"
    ensure answer.len < 2000
    on fail { notify owner "no answer" }
  }
  return answer
}

test "a long letter is read as its summary" {
  run main(customer: "ana", message: "The blue cup came broken. ".repeat(300)) as guest
  task shorten returns "Ana's blue cup came broken."
  task reply returns "We send another one."
  expect told reply "Answer the customer: Message summary: Ana's blue cup came broken."
}

test "what was said long ago is read as its summary" {
  given talk("ana") = [
    TalkTurn { user: "I am Ana, and I like tea.", assistant: "Hello Ana." },
    TalkTurn { user: "Question 2", assistant: "Answer 2" },
    TalkTurn { user: "Question 3", assistant: "Answer 3" },
    TalkTurn { user: "Question 4", assistant: "Answer 4" },
    TalkTurn { user: "Question 5", assistant: "Answer 5" },
    TalkTurn { user: "Question 6", assistant: "Answer 6" },
    TalkTurn { user: "Question 7", assistant: "Answer 7" },
    TalkTurn { user: "Question 8", assistant: "Answer 8" },
    TalkTurn { user: "Question 9", assistant: "Answer 9" },
    TalkTurn { user: "Question 10", assistant: "Answer 10" },
    TalkTurn { user: "Question 11", assistant: "Answer 11" },
  ]
  run main(customer: "ana", message: "What do I like?") as guest
  task shorten returns "She is Ana, and likes tea."
  task reply returns "Tea."
  expect told reply "She is Ana, and likes tea."
  expect !told reply "Question 9"
  expect told reply "Question 10"
}
```

`long_messages` is for a text that the task gives its agent: one in its goal, in a value or a file it
reads, or said before. Here the letter has 7800 characters, and the clerk is sent:

```text
Answer the customer: Message summary: Ana's blue cup came broken.
```

- `as "Message summary: {summary}"` is what stands around a summary. Without it, a line of the engine
  says that this is one. All three settings take it.
- The texts of the program itself, those it `import`s among them, are read as they are written. What
  such a text is given (`brief(letter)`) is summed up inside it.
- Your checks, and whatever comes after the task, still have the whole text.

`long_conversation` counts what a [session](ch12-01-memory.md) or a `history:` brings from earlier
runs by itself, before the task begins. Here the talk had eleven turns: the first nine became one
summary, and the last two stayed.

The earlier turns come again with every message, and so would the question to `digest`. `reuse: 7d at
most 500` keeps the last 500 summaries for a week, and the same text is not paid for twice (see [A
result used again](ch12-03-notes.md#a-result-used-again-reuse)). For a talk that goes on for months, a
session that is [`summarized`](ch12-01-memory.md) keeps one summary and adds to it.

A summary is a model's work, and may drop what turns out to matter. For numbers
that must be right, check the result against the tool's answer
([`ensure`](ch06-02-ensure.md)).

## Agent inputs

A program that writes for several shops wants one agent whose system prompt
names the shop. An agent takes **inputs**, written as a workflow's are, and
whoever names the agent gives them:

*Listing 5-8: an agent with inputs, settings, a price and an on fail (desk/main.leash)*

```leash
use roles { owner }

agent writer(shop: Text, tone: Text = "warm") {
  provider:    anthropic
  model:       "claude-haiku-5-5"
  key:         ANTHROPIC_API_KEY
  system:      "You write for the customers of {shop}. Your tone is {tone}."
  thinking:    off
  max_tokens:  400
  max_turns:   4
  price { input: "1.00" output: "5.00" currency: USD }
  on fail { retry 2  notify owner "Nothing was written for {shop}"  abort }
}

main(name: Text = "Ana") {
  agent: writer("Atelier Nord")
  note: Text = task thanks {
    goal: "One friendly sentence thanking {name} for an order"
    ensure note.contains(name)   else "the sentence names the customer"
    ensure note.words >= 5       else "a sentence, not a name"
  }
  return note
}

test "a thank-you note" {
  run main(name: "Ana")
  task thanks returns "Thank you, Ana, for your order!"
  expect done
}
```

What changed from Listing 5-3:

- `writer(shop: Text, tone: Text = "warm")` declares two inputs. `shop` has no
  default, so it must be given; `tone` may be.
- `system:` reads them: `{shop}` and `{tone}` are written in when the agent is
  named.
- `agent: writer("Atelier Nord")` on the workflow gives them. Values go in the
  order the agent declares its inputs (`writer("Atelier Nord", "plain")`), by
  name (`writer(shop: "Atelier Nord", tone: "plain")`), or the first ones in
  order and the rest by name. A task may name the agent with its own values
  (`by: writer("Sud")`), worked out where the task stands, so it can use what
  an earlier task found.
- `price { }` says what a million tokens cost. Runs then report money, and a
  policy can set a ceiling on it.
- `on fail { }` on the agent is the policy for every task this agent does:
  two more tries, then the owner is told and the run stops. A task's own
  `on fail` would come first, and the workflow's after. The actions are the
  subject of [`on fail`](ch10-01-on-fail.md). The agent's `on fail` reads the
  agent's inputs (`{shop}`) and nothing else of the workflows that use it.
- The task now has a name, `thanks`, a typed result and two checks; these are
  the subject of [Tasks and `ensure`](ch06-00-tasks.md). The `test` plays the
  program with a scripted answer instead of a model.

An input may also be the whole value of six settings, `model`, `url`,
`thinking`, `max_tokens`, `max_turns` and `system`, so that a workflow can
say, say, how hard the agent thinks (`agent writer(effort: Text = "low") {
thinking: effort ... }`). Nothing else takes an input. The provider, the key
and the price belong to the program, not to a run:

*Listing 5-9: a key given by an input*

```leash,fails
agent writer(shop: Text) { provider: anthropic  model: "claude-haiku-5-5"  key: shop }

main(name: Text = "Ana") {
  agent: writer("Atelier Nord")
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:1:7: agent `writer`: `key` is written out: an input can give `system`, `model`, `url`, `thinking`, `max_tokens` and `max_turns`
```

An agent with an input that has no default cannot be named bare where nothing
gives it one: `agent: writer` alone is refused with ``agent `writer` takes
inputs and nothing here gives them``.

`leash explain` shows what the agent is sent, word for word, as the tests play
it. Here the system prompt has the shop's name written in, followed by the
task's checks:

```bash
leash explain desk
```

```text
what this program leaves to the engine: no line of it says these

  every task
      the model is sent the task's goal, the values the goal names, the checks in words
      and the shape of what to hand in (below, word for word, as the tests play it)
      an answer is refused when it is not of the task's type (another shape, a value its
      type does not list, a text with nothing in it) or when an `ensure` does not hold
      a refused answer is said back to the model with the reason, and that attempt is over
  
  workflow main
    thanks
        when it fails, agent `writer`'s `on fail`: 3 attempts in all, then `owner` is told, then the run fails

test "a thank-you note"

main/thanks  (agent writer, attempt 1)
  system
    | You write for the customers of Atelier Nord. Your tone is warm.
    | 
    | `note` is accepted only if every one of these holds:
    | - note.contains(name): the sentence names the customer
    | - note.words >= 5: a sentence, not a name
  sent
    | One friendly sentence thanking Ana for an order
    | 
    | What you can read:
    | {
    |   "name": "Ana"
    | }
    | 
    | Hand in `note` when it is ready, and nothing else.
  to hand in (the shape the model is held to)
    | {"note":{"type":"string","minLength":1}}
  tools it may call: calc
  the test has the agent answer
    | submit({"note":"Thank you, Ana, for your order!"})
```

Two things are worth seeing. The agent reads only what its task mentions: the
goal names `name`, so `name` is all it is shown. And it is offered `calc`, the
engine's own calculator, though the task names no tool:
[what a task can say of its tools](ch06-01-tasks.md) tells when it is not.

A value the goal names is shown whole, whatever the goal does with it. `"Tell {c.name} that the card ending in {c.card.last_chars(4)} has expired"`
writes four digits in the goal, and sends all of the record `c` beside it, the whole card number too. What an agent must not read is left out before
the task, by a name for the part it may:

```leash,fragment
let name = c.name
let ending = c.card.last_chars(4)
let note = task "Tell {name} that the card ending in {ending} has expired"
```

`leash explain` prints what is sent, and `leash analyze` warns where a goal cuts a text that is sent whole.

## House rules

Some rules belong to the house, not to one task: "answer in English", "never
promise a delivery date", "say that an AI helped". Written on every task they
drift apart. Written once, as a named `rules` set or on the agent itself,
they hold for every task the agent does.

*Listing 5-10: a set of house rules, attached to the agent (desk/main.leash)*

```leash
use roles { owner }

rules shop {
  persona { role: "the care desk of a small pottery shop"  voice: "warm, plain"  language: en }
  forbid out.lower.contains_any(["tomorrow", "guaranteed"])   else "never promise a date"
  ensure out.words <= 40                                       else "at most forty words"
  fix: out.trim
  disclose: "(Written with an AI assistant.)"
}

agent writer {
  provider: local
  model:    hub::text::qwen_1_5b
  rules:    [shop]
  forbid out.contains("IBAN")   else "never write a bank account"
  on fail { retry 2  notify owner "No reply was written"  abort }
}

main(message: Text = "Where is my order?") {
  agent: writer
  return task "A short reply to this customer: {message}"
}

test "the promise is refused, the disclosure added" {
  run main()
  task answer
    returns "Your order arrives tomorrow, guaranteed."
    then returns "Your order is on its way and should reach you in a few days."
  expect done
  expect result.ends_with("(Written with an AI assistant.)")
  expect event ensure.failed in answer
}
```

A rule reads the result as `out`. The lines:

| Line | What it does |
|---|---|
| `persona { role  voice  language }` | Told to the model in its system prompt. The `language` is also checked: the engine tells a text's language from its script and its small words, the same on every machine. |
| `ensure <condition>` | As a task's `ensure`: the result must meet it. |
| `forbid <condition>` | `ensure !(<condition>)`, read the way the rule is meant. |
| `fix: <expression>` | Applied by the engine to the result before it is checked. |
| `disclose: "..."` | Added at the end of every text, when it is not already there. |

`rules: [shop]` attaches a set; an agent may attach several, and add lines of
its own (the `forbid` on `writer`). They only add up. The compiler writes the
rules into each task of the agent whose result is a `Text`, as that task's
own checks and fixes: the same retries, the same `else` words told to the
model, the same lines on the journal. A rule's text starts with where it came
from, so a refusal says which:

```text
main/answer  (agent writer, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: rules shop: forbid out.lower.contains_any(["tomorrow", "guaranteed"]): never promise a date (the task's `fix` had made `answer` into Your order arrives tomorrow, guaranteed.  (Written with an AI assistant.))
    | The result must get past all of these at once.
```

That is part of `leash explain desk`; the first attempt's system prompt
reads `You are the care desk of a small pottery shop. Write in this voice:
warm, plain. Always answer in English. The engine adds these words to the end
of your reply, so do not write them yourself: "(Written with an AI
assistant.)"`. A rule on an agent none of whose tasks gives a `Text` is
refused: a rule that silently skipped every task would be a rule that lies.
The full rules are in [House rules](appendix-01-reference.md#house-rules).

## Skills

A **skill** is a folder of instructions an agent loads when it decides it
needs them, in the format of Anthropic's Agent Skills: a `SKILL.md` whose
front matter gives a `name` and a `description`, then instructions, and any
files beside it. A prompt stays small however many skills an agent has: the
agent is told only each skill's name and description, and loads the rest
with the engine's `load_skill` and `read_skill_file` tools.

*Listing 5-11: an agent with two skills (from examples/skills/main.leash)*

```leash,fragment
skill refunds  from "skills/refunds"
skill shipping from "skills/shipping"

agent care {
  provider: local
  model:    hub::text::qwen_3b
  system:   "You answer customers of an online shop, briefly and kindly."
  skills:   [refunds, shipping]
}
```

`skill <name> from "<folder>"` declares one, with a folder inside the
program's directory. Every file of that folder is part of the program: it is
read with the program, and the plan's fingerprint covers it, so editing a
skill is a new version. Nothing in a skill is ever run; a script in it is
text the agent may read. To let an agent run a script, declare it as a tool
(see [Declaring tools](ch08-01-declaring.md)). A test says what was loaded:
`expect loaded refunds`, `expect read refunds "references/windows.md"`. The
example is [`examples/skills`](https://github.com/nooticr/leash/tree/main/examples/skills/),
and the rules are in [skill](appendix-01-reference.md#skill).

## `quarantined`

An agent that reads text written by a stranger, such as a customer's email,
can be talked into things by that text. The safe shape is two models: one
reads the untrusted text and can only answer in words the program chose; the
program, not that model, decides what to do. `quarantined` declares the first
one, and the compiler holds it to its part:

- it may not be offered any tool, not even `calc`;
- its result may hold no free text: a choice type, a `Bool`, or a record
  whose text fields are marked `untrusted`;
- it may not be `remote`, have skills, or `escalate to` another agent.

*Listing 5-12: a quarantined agent given a free text to write*

```leash,fails
agent reader { provider: local  model: hub::text::qwen_0_5b  quarantined }

main(mail: Text untrusted = "Please refund order A-1") {
  agent: reader
  let gist = task "What does this customer want? {mail}"
  return gist
}
```

```text
main.leash:5:7: task `gist` of `main` may be performed by `reader`, which is `quarantined`, and its result `gist` is a Text: a Text can hold any text. A quarantined agent reads untrusted text and answers in the program's words: give the task another agent, or take what the agent cannot have out of it
```

Give the task a choice type, `type Wish = "refund" | "question" | "other"`,
and it compiles: the program may then act on `wish == "refund"`, because that
word is the program's own. `spotlight: datamark` or `spotlight: delimit` on
an agent marks the text from outside in what its model reads. Both are part
of [Untrusted text and acting tools](ch08-02-untrusted.md).

## `record: result`

A run's journal holds what every agent was asked and what it said. That is how a run goes on after a
crash, and how you find out later what happened. Some talk should not be written down: a patient's, a client's.
An agent that says `record: result` leaves only what it hands in:

*Listing 5-12b: an agent whose words are not kept (main.leash)*

```leash
type Mood = "calm" | "worried" | "in danger"

agent listener { provider: local  model: hub::text::qwen_0_5b  record: result }

main(said: Text pii) -> Mood {
  agent: listener
  mood: Mood = task hear {
    goal: "How is this person? {said}"
    ensure mood.exists
  }
  return mood
}

test "only the word is kept" {
  run main(said: "I cannot sleep")
  task hear returns "worried"
  expect result == "worried"
}
```

The journal says that `hear` began, how many turns it took and what they cost, which tools were called, and
`"worried"`. The goal, the answers and what the tools were given and gave are not there.

It costs two things. A task that was stopped in the middle begins again from its first turn, since there is nothing to
take it up from. And for that reason such an agent has no tool that acts: the compiler refuses one,
which would be called twice. Do that in a `call` after the task.

The inputs of the run are the program's, and are kept: here, what the person said, on the first line. Mark them `pii` and
give the policy `redact` and `keep journals` lines ([Protecting data](ch08-03-data.md)), or have the agent fetch the
words itself, with a tool that reads.

## A policy for one agent

The program's `policy` says what holds for every run: which tool calls need a
person's yes, which are limited, which hosts may be reached (see
[Tools](ch08-00-tools.md) and [People and approvals](ch09-00-people.md)).
`policy for <agent>` adds rules for one agent. It can only tighten: the rule
for a call is the strictest of the program's and the agent's.

*Listing 5-13: two agents, two policies (desk/main.leash)*

```leash
use roles { owner, finance }

agent care    { provider: local  model: hub::text::qwen_0_5b }
agent billing { provider: local  model: hub::text::qwen3_4b }

api crm {
  url: "https://crm.example/api"
  tool find(email: Text) -> Text get "/contacts/{email}" "Find a contact."
}

api mail {
  url: "https://mail.example/api"
  tool draft(to: Text, text: Text) -> Text post "/drafts" "Write a draft."
  tool send(to: Text, text: Text) -> Text post "/mail" "Send a message."
}

policy for care {
  allow tools [crm.find, mail.draft]
}

policy for billing {
  deny tools mail.send
  approve tool_call crm.find by finance
}

main(email: Text = "ana@example.com") {
  agent: care
  on fail { retry 1  notify owner "No draft for {email}"  abort }
  text: Text = task draft {
    goal:  "Find {email} and write a draft"
    tools: [find, draft]
    ensure text.words >= 5
  }
  return text
}
```

`allow tools [...]` makes every tool it does not name off limits to `care`;
`deny tools` takes tools away; `approve`, `gate`, `limit` and `rule` work as in
the program's policy, for this agent's calls. `leash check` prints the result,
agent by agent and tool by tool:

```bash
leash check desk
```

```text
ok: 1 workflow(s), 2 agent(s), 0 test(s) in 1 file(s)
  what each agent may do with each tool (strictest of the program's policy and the agent's):
    agent    crm.find     mail.draft  mail.send
    care     auto         auto        never
    billing  ask finance  auto        never
  policy for care (line 17):
    allow tools [crm.find, mail.draft]
  policy for billing (line 21):
    deny tools mail.send
    approve tool_call crm.find by finance
```

The compiler follows every agent a task may be done by, and refuses a task
offered a tool one of them may not use. Offer `send` to the draft task and:

```text
main.leash:29:21: task `draft` of `main` is offered `mail.send`, and agent `care` may perform it: the policy for care allows only [crm.find, mail.draft]. Take `mail.send` out of the task's tools, give the task another agent (`by:`), or change the policy
```

A policy for an agent holds for every agent written `from` it. The full table
is in [Policy for one agent](appendix-01-reference.md#policy-for-one-agent).

Every agent so far had a `provider` of `local` or `anthropic`. The
[next section](ch05-02-providers.md) goes through all five, and the models each
can reach.
