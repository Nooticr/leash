# Agents that work together

Most of the time one agent does one task, and the workflow says which agent
comes next. Sometimes who should go on is known only once the work has begun: a
customer writes to the front desk, and what they want turns out to be a refund.
This section is about a task that several agents do between them: how it goes from
one to the other, what each of them brings, and how they talk.

## What an agent brings: `tools` and `knows`

The tools of a [task](ch08-01-declaring.md#tools-an-agent-calls) are offered to
whoever does it. An agent may have tools of its own, which it has in every task
it does, and which no other agent has:

```leash,fragment
agent billing {
  provider: anthropic
  model:    "claude-haiku-5-5"
  system:   "You handle invoices and refunds."
  can:      ["invoices", "refunds"]
  tools:    [invoices, refund]
  knows:    [tariffs top 3]
}
```

- `tools: [invoices, refund]` is written as a task writes it: tools of the
  program, `notion.*` for a whole server, or workflows.
- `knows: [tariffs top 3]` is what it looks things up in before it begins
  ([Knowledge](ch12-02-knowledge.md)).
- `can` says in a few words what it is good for. The others read it when they
  choose whom to give a task to.

`tools: none` still says that the model takes no tools at all.

The rules on [untrusted text](ch08-02-untrusted.md) see all of it. A task that
reads a customer's message and may come to an agent that has `refund` is refused by
the compiler, as if `refund` were in the task's own list.

## Handing a task over: `handoffs`

```leash,fragment
handoffs: [<agent>, <agent>] up to <N>
```

The agent that has the task may hand it to one of these, with a word on why. That
agent goes on in the same conversation. It may hand it on in turn, to any of the
others or back to the first. Whoever has the task at the end hands in the result,
and the `ensure`s hold for all of them.

*Listing 8-26: a front desk with two desks behind it (main.leash)*

```leash
use roles { owner }

tools shop {
  url: "https://shop.example/mcp"
  tool invoices(who: Text) -> Text reads "The invoices of a customer."
  tool refund(invoice: Text) -> Text once "Gives the money of an invoice back."
  tool status(service: Text) -> Text reads "Whether a service is up."
}

agent triage {
  provider: anthropic
  model:    "claude-haiku-5-5"
  system:   "You are the front desk of a shop."
}

agent billing {
  provider: anthropic
  model:    "claude-haiku-5-5"
  system:   "You handle invoices and refunds."
  can:      ["invoices", "refunds"]
  tools:    [invoices, refund]
}

agent tech {
  provider: anthropic
  model:    "claude-haiku-5-5"
  system:   "You find out what does not work."
  can:      ["faults"]
  tools:    [status]
}

workflow help(who: Text, question: Text) -> Text {
  task reply -> answer: Text {
    by:       triage
    goal:     "Answer {who}: {question}"
    handoffs: [billing, tech] up to 4
    ensure answer.words <= 80 else "at most eighty words"
  }
  say "answered by {work(reply).by}"
  return answer
}

test "a refund is for billing" {
  run help(who: "ana", question: "My lamp came twice, I want my money back.") as owner
  task reply
    hands over to billing "She paid twice."
    then calls invoices(who: "ana")
    then calls refund(invoice: "inv-8")
    then returns "Your money is on its way."
  tool invoices returns "inv-7, inv-8"
  tool refund returns "refunded"
  expect result == "Your money is on its way."
  expect said "answered by billing"
  expect called refund(invoice: "inv-8")
}

test "a question the front desk can answer stays there" {
  run help(who: "ana", question: "When do you open?") as owner
  task reply returns "At nine."
  expect said "answered by triage"
  expect !event task.handed
}
```

```bash
$ leash test .
```

```text
ok    a refund is for billing  (18 events)
ok    a question the front desk can answer stays there  (9 events)
2 test(s), 0 failed
```

In a test, `hands over to billing "..."` is what an agent does, as `calls` and
`returns` are. What stands after `then` is done by `billing`.

### What the next agent reads

`leash explain . --test refund` shows what each agent is sent. This is `billing`:

```text
help/reply  (agent billing, attempt 2)
  system
    | You handle invoices and refunds.
    | 
    | `answer` is accepted only if every one of these holds:
    | - answer.words <= 80: at most eighty words (write about 60 words)
  sent
    | Answer ana: My lamp came twice, I want my money back.
    …
  tools it may call: invoices, refund, calc, hand_over
  said since, by the assistant
    | (triage hands this to billing) She paid twice.
  and, to end with
    | You are billing, and this task is yours now: triage handed it to you. What stands above was said and done before. Go on from there: what is done is not done again.
```

- It has its own `system` and its own tools, and none of the other's.
- It is sent the task as the first agent was, then all that was said and done
  since: the words of each agent under its name, the tools they called and
  what the tools answered.
- A `history:` the task has, and words [a person sends a run](ch11-05-side-by-side.md)
  while it works, go with it too.

A model hands over by calling a tool, `hand_over`, which the engine offers while
the task may still change hands. It says to whom, and why. The rest of that turn's
calls are made first.

### How often, and what is counted

`up to 4` is how many times the task changes hands, 8 when it is not said. After
that `hand_over` is not offered any more, and whoever has the task finishes it.
Two agents cannot pass a customer back and forth for ever.

Handing over is no failure. It takes nothing from the `retry` of the
[`on fail`](ch10-01-on-fail.md), and `work(reply).attempts` does not count it. An
attempt that fails is made again by the agent that had the task. When a failed task
is [escalated](ch05-03-variants.md#escalate-to-handing-a-failed-task-up), the
agent above begins it anew.

A run that stops halfway, because its server died or because a person must first
[approve a call](ch09-02-approvals.md), goes on with the agent that had the task.
What was called before is not called again.

### A conversation that stays where it went

A customer who was passed to billing expects billing to answer the next message
too. `work(reply).by` is the agent that did the task, and a later task may be `by`
it:

*Listing 8-27: whoever answered last answers next (main.leash)*

```leash
use roles { owner }

tools shop {
  url: "https://shop.example/mcp"
  tool invoices(who: Text) -> Text reads "The invoices of a customer."
  tool refund(invoice: Text) -> Text once "Gives the money of an invoice back."
}

policy { approve tool_call shop.refund by owner timeout 1h }

agent triage  { provider: anthropic  model: "claude-haiku-5-5"  system: "You are the front desk of a shop." }
agent billing { provider: anthropic  model: "claude-haiku-5-5"  system: "You handle invoices and refunds."  tools: [invoices, refund] }

type Said { person: Text, text: Text }
signal message: Said
session talk by person { window 20 turns  calls }

workflow chat(person: Text) -> Text {
  one per person
  on fail { retry 1  notify owner "{person} waits for an answer"  abort }
  last = repeat up to 100 until text == "bye" {
    let desk = previous(who) ?? triage
    wait for signal message where m.person == person timeout 1d -> m
    let text = m?.text ?? "bye"
    task reply -> answer: Text {
      by:        desk
      reads:     [talk(person)]
      history:   talk
      goal:      "{text}"
      handoffs:  [triage, billing] up to 3
      remembers: talk(person) { user: text, assistant: answer }
      ensure answer.words <= 120 else "at most 120 words"
    }
    say answer
    let who = work(reply).by
    yield who
  }
  return "{last}"
}

test "billing keeps the customer it was given" {
  run chat(person: "ana") as owner
  signal message(Said { person: "ana", text: "My lamp came twice." })
  signal message(Said { person: "ana", text: "Yes please." })
  signal message(Said { person: "ana", text: "bye" })
  task reply when text == "My lamp came twice."
    hands over to billing "She paid twice."
    then calls invoices(who: "ana")
    then returns "I see both. Shall I pay one back?"
  task reply when text == "Yes please."
    calls refund(invoice: "inv-8")
    then returns "Done."
  task reply when text == "bye" returns "Goodbye."
  tool invoices returns "inv-7, inv-8"
  tool refund returns "refunded"
  answer reply with approve
  expect result == "billing"
  expect called refund(invoice: "inv-8")
}
```

`desk` is an [agent as a value](ch05-03-variants.md): `triage` in the first round,
and then whoever answered last. The refund waits for the owner, since what a
customer writes is untrusted and a refund acts.

## Agents that talk: `speakers`

```leash,fragment
speakers: [<agent>, <agent>] up to <N>
```

In a talk, one agent leads: the one the task is `by`. It gives the floor to one of the
speakers and says what it wants of them. That agent reads all that was said and
answers in words. Then it is the leader's turn again, who gives the floor to
another or hands in the result.

*Listing 8-28: an editor, a writer and a critic (main.leash)*

```leash
use roles { owner }

agent editor { provider: anthropic  model: "claude-sonnet-5-5"  system: "You are an editor. You decide what is printed." }
agent writer { provider: anthropic  model: "claude-haiku-5-5"  system: "You write slogans."  can: ["writing"] }
agent critic { provider: anthropic  model: "claude-haiku-5-5"  system: "You say what is wrong with a text, in a sentence."  can: ["finding faults"] }

workflow slogan(product: Text) -> Text {
  task agree -> slogan: Text {
    by:       editor
    goal:     "A slogan for {product}. Have one written, hear the critic, and decide."
    speakers: [writer, critic] up to 6
    ensure slogan.words <= 5 else "at most five words"
  }
  say work(agree).log
  return slogan
}

test "the critic is heard before it is printed" {
  run slogan(product: "walking shoes") as owner
  task agree
    hands over to writer "Write a first one."
    then says "Shoes that do the walking for you."
    then hands over to critic "What do you think of it?"
    then says "Too long, and it promises too much."
    then returns "Walk on."
  expect result == "Walk on."
  expect said "(critic) Too long, and it promises too much."
}
```

- `says "..."` in a test is what a speaker answers.
- A speaker's words are held to nothing. Only the editor hands in, and only
  what it hands in is held to the `ensure`.
- A speaker has the tools it brings itself, and may use them before it answers.
  The task's own tools are the leader's.
- `up to 6` is how many times the floor is given.
- `work(agree).log` is the whole talk, each part under the name of who said it, with the tools it called. A word that
  someone sent in with `leash tell` is on the journal (`task.told`), and not in it.
- What a speaker says is what the next one reads. What its tools answered it does not see: a speaker says what
  matters of it.

## What does not go together

A task says whom it may go to by name or by a value that holds an agent. An agent
that cannot hold a conversation cannot be named there: a `remote` one, which is
given its task whole and answers once, a `quarantined` one, and one whose model
draws or hears. With `outside`, a remote agent, among the `handoffs` of Listing 8-26:

```text
main.leash:43:8: task `reply`: `handoffs` names `outside`, a remote agent, which is given its task whole and answers once: call it from a task of its own
```

`handoffs` and `speakers` do not go with `best of`, `reuse` or a given `answer` either.

## Which to choose

| When | Write |
|---|---|
| the order of the work is known | one `task` after the other, each `by` its agent |
| a `match` can tell who should do it | `by: chosen`, where `let chosen = match kind { "tax" => billing, _ => tech }`: an agent is a [value](ch05-03-variants.md) |
| parts of the work are to be done apart, and read by one agent | [workflows as tools](ch08-01-declaring.md#a-workflow-as-a-tool), each with an answer of its own |
| the work belongs to somebody else from here on | `handoffs` |
| the result is better for being talked over | `speakers` |

The first two cost least and are the easiest to test: the program decides, and no model
is asked who is next. In a talk of six turns the last speaker reads the five
before it, so the text a model is sent grows with every turn.

## Summary

An agent may bring `tools` and `knows` of its own to every task it does. With
`handoffs`, whoever has a task may give it to another agent, who goes on in the
same conversation. With `speakers`, one agent leads and the others say their words. Both
end after a number of turns the program names, are held to the same `ensure`s, and are
played in a test with `hands over to` and `says`.

The next chapter, [People and approvals](ch09-00-people.md), is about the
person who is asked.
