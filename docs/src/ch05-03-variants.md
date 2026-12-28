# Variants, fallbacks and agent values

A real program rarely has one agent. It has a cheap model for the everyday
work and a larger one for what the cheap one cannot do; the same desk on
three models while you compare them; a reviewer chosen by the person who
starts the run. This section covers the four constructs for that: an agent
written `from` another, several agents in one workflow, `escalate to`, which
hands a failed task to a stronger agent, and `Agent` values.

## `from`: an agent that differs in a setting or two

Agents that share most of their settings are written once. `from` names the
agent a new one starts from; what the new one writes replaces what the base
says, and everything else is the base's.

*Listing 5-24: four agents from one (desk/main.leash)*

```leash
use roles { owner }

agent small {
  provider:   local
  model:      hub::text::qwen3_1_7b
  thinking:   off
  max_tokens: 1200
  system:     "You work on the support desk of a small pottery shop."
  on fail { retry 2  notify owner "A support email was not handled"  abort }
}

agent bigger from small {
  model:    hub::text::qwen3_4b
  thinking: none
}

agent haiku from small {
  provider:   anthropic
  model:      "claude-haiku-5-5"
  key:        ANTHROPIC_API_KEY
  max_tokens: 3000
  price { input: "1.00" output: "5.00" currency: USD }
}

agent backed from small {
  on fail { retry 2  escalate to haiku  notify owner "Not even Haiku could"  abort }
}

main(mail: Text = "Where is my parcel?") {
  agent: backed
  return task "A short, friendly reply to: {mail}"
}
```

- `bigger` is `small` on a larger model. `thinking: none` leaves a setting
  unsaid, whatever the base says: Qwen3 4B is left to its server's default.
- `haiku` is the same desk behind another door. It keeps `small`'s system
  prompt and `on fail`, and replaces the provider, the model, the reply's
  length and the price.
- `backed` replaces only the `on fail`. Its base's is not played.

What goes together is replaced together: a `model:` is the model whole, and
`price { }` and `on fail { }` are replaced as blocks, never merged. `none`
works for `thinking`, `tool_calls`, `interface`, `max_tokens`, `max_turns`, `key`,
`system`, `price`, `timeout`, `temperature`, `top_p`, `seed`, `stop`,
`voice`, `size`, `language` and `serve`. A `policy for` the base, and
`quarantined`, are inherited and cannot be taken off.

To keep what the base says and add to it, write `+=` in the place of `:`. It is there
for `system`, `tools`, `knows` and `can`:

*Listing 5-22d: a desk like the other, with more to say and one tool more*

```leash
api shop {
  url: "https://shop.example"
  tool invoices(who: Text) -> Text reads get "/invoices/{who}" "The invoices of a customer."
  tool refund(invoice: Text) -> Text once post "/refunds/{invoice}" "Gives the money of an invoice back."
}

agent desk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  system:   "You answer the customers of a lamp shop."
  tools:    [invoices]
}

agent desk_fr from desk {
  system += "Answer in French."
  tools  += [refund]
}

main(question: Text) -> Text {
  task reply -> answer: Text {
    by: desk_fr
    goal: "Answer: {question}"
    ensure answer.words <= 80
  }
  return answer
}

test "it has the tools of both" {
  run main(question: "Remboursez la facture 7")
  task reply calls invoices(who: "ana") then calls refund(invoice: "7") then returns "C'est fait."
  tool invoices returns "7"
  tool refund returns "ok"
  expect result == "C'est fait."
}
```

The words come after the base's, with a blank line between. A list takes what is not
in it yet. `parameters`, `metadata`, `headers`, `skills` and the
[house rules](ch05-01-declaring.md#house-rules) always add up, with no `+=`.

The base is a whole agent, with a `provider`, that tasks can use like any
other; it is not a template with holes. Its inputs are the new agent's first
inputs, and the new one may take more after them. Two things are refused: a
chain that comes back to itself, and an input the base already has.

*Listing 5-25: a chain that comes back*

```leash,fails
agent a from b { thinking: off }
agent b from a { max_tokens: 400 }

main(name: Text = "Ana") {
  agent: a
  return task "A welcome note for {name}"
}
```

```text
main.leash:2:7: agent `b` starts from `a`, which starts from `b` again: a -> b -> a
```

*Listing 5-26: an input taken twice*

```leash,fails
agent writer(shop: Text) { provider: local  model: hub::text::qwen_0_5b  system: "You write for {shop}." }
agent brief(shop: Text) from writer { max_tokens: 200 }

main(name: Text = "Ana") {
  agent: brief("Nord")
  return task "A welcome note for {name}"
}
```

```text
main.leash:2:7: agent `brief` takes the input `shop` again: it already has it from `writer`
```

`from` is also what makes model comparisons short. An eval played on seven
models is seven one-line agents and seven one-line evals; see
[Evals](ch14-02-evals.md) and
[`examples/variants`](https://github.com/nooticr/leash/tree/main/examples/variants/).

## Several agents in one workflow

`agent:` names one agent for a workflow. `agents:` names several: the first
does every task that names none, and the others are reached by a task's `by:`
or by an `escalate to`, in this workflow and in those inside it.

*Listing 5-27: a writer and a reviewer (desk/main.leash)*

```leash
agent junior(shop: Text) { provider: local  model: hub::text::qwen_0_5b  system: "You write for {shop}." }
agent senior(shop: Text) { provider: local  model: hub::text::qwen3_4b   system: "You review for {shop}." }

main(shop: Text = "Atelier Nord") {
  agents: [junior(shop), senior(shop)]
  draft: Text = task write {
    goal: "A welcome note to a new customer"
    ensure draft.words <= 60
  }
  final: Text = task check {
    by:   senior
    goal: "Fix any mistake in this note and hand it back: {draft}"
    ensure final.words <= 60
  }
  return final
}
```

`agents: [junior(shop), senior(shop)]` gives each agent its inputs once.
`by: senior` then names the agent alone: it is the agent as the workflow
around bound it. A task may also give an agent its own values,
`by: senior("Sud")`, worked out where the task stands, so a task can pass its
agent what an earlier task found. Naming `agents:` twice, or one agent twice
in the list, is refused. `agent: x` is the same as `agents: [x]`.

### What the one before did: `work(task)`

`check` is given the draft, and nothing of how it came to be. For a note that is
enough. A desk that takes over a customer wants to know what the last one
looked up, or it looks it up again. `work(look)` is what the agent of the task `look`
did:

*Listing 5-28: refunds sees what billing found (desk/main.leash)*

```leash
agent billing { provider: local  model: hub::text::qwen3_4b }
agent refunds { provider: local  model: hub::text::qwen3_4b }

api books {
  url: "https://books.example.com"
  tool find_invoice(customer: Text) -> Text  get "/invoices/{customer}"  "The last invoices of a customer."
}

main(customer: Text = "ana", asks: Text = "I was billed twice.") -> Text {
  agents: [billing, refunds]
  task look -> found: Text {
    goal:  "Say in a sentence what went wrong for {customer}: {asks}"
    tools: [find_invoice]
    ensure found.words <= 40
  }
  task settle -> reply: Text {
    by:   refunds
    goal: "Billing says: {found}\n\nWhat billing did:\n{work(look).log}\n\nWrite to {customer}."
    ensure reply.contains("Ana")
    ensure reply.words <= 60
  }
  return reply
}

test "refunds sees what billing found" {
  run main()
  tool find_invoice returns "INV-7 40.00, INV-8 40.00"
  task look calls find_invoice(customer: "ana") returns "INV-7 was sent twice."
  task settle returns "Dear Ana, the second invoice is cancelled."
  expect told settle "answered INV-7 40.00, INV-8 40.00"
  expect done
}
```

```text
ok    refunds sees what billing found  (19 events)
1 test(s), 0 failed
```

Its fields, for the steps after the task:

- **`log`** is all of it as a text, for the next agent to read: what the first one said, each
  call it made and what was answered (`called books.find_invoice with
  {"customer":"ana"}: answered INV-7 40.00, INV-8 40.00`).
- **`calls`** is the same calls as a list, for the program: each with its `tool`, `input`,
  `answer` and `ok`. The tool goes by its whole name, `books.find_invoice` for one of the set `books`, and `workflow.banner` for a workflow used as one. `work(look).calls.len > 0` asks whether it looked at all.
  A long answer ends in `…`: `log` has the first 4,000 characters of it, `calls` the first
  20,000. What must be whole, the program reads itself (`call`), or the agent hands in.
- **`so_far`** is the answer, or as much of it as was written when [the task was
  stopped](ch11-05-side-by-side.md#what-the-one-that-was-stopped-had-written).
- **`failed`** is why it gave nothing, where the task may be gone on without (`on fail { skip }`),
  and `none` when it gave its result. **`attempts`** is how often it was tried,
  and **`turns`** how many times its model answered, over all of them.
- **`by`** is the agent that did it, for a later task that should go to [the same
  one](ch12-05-who.md#the-one-who-did-the-first-part-worktaskby).

What an agent did is as untrusted as what it read. If `find_invoice` answers words somebody
outside wrote (`untrusted`), a call that acts cannot be given `work(look).log`, as it could
not be given the answer itself ([Text from outside](ch08-03-data.md)).

### What was said before: `history`

A chat is a task for each thing the person says. What was said until then goes in
`history:`, and the model is sent it as a conversation: a message of the person, the answer
it gave, and so on, then the task.

*Listing 5-29: a chat that a second agent takes over (desk/main.leash)*

```leash
use roles { owner }
agent front   { provider: local  model: hub::text::qwen3_4b  system: "You are the front desk." }
agent refunds { provider: local  model: hub::text::qwen3_4b  system: "You settle refunds." }

type Turn { user: Text, assistant: Text }

main(text: Text, turns: List<Turn> = [], desk: Agent = front) -> Text {
  agent: desk
  on fail { retry 1  notify owner "A customer waits for an answer"  abort }
  task reply -> answer: Text {
    history: turns.take_last(20)
    goal:    "{text}"
    ensure answer.words <= 80
  }
  return answer
}

test "the second desk reads what the first one said" {
  run main(
    text: "Then I want my money back.",
    turns: [Turn { user: "My vase came broken.", assistant: "I am sorry. We can send another." }],
    desk: refunds
  )
  task reply returns "You will have it within five days."
  expect told reply "My vase came broken."
  expect told reply "We can send another."
  expect !told reply "front desk"
}
```

The list is oldest first. Its records say what was said and what was answered (`user`,
`assistant`), or who says it and what (`role`, one of `"user"` and `"assistant"`, and
`text`); they may have other fields. The turns of a [session](ch12-01-memory.md) are such a
list, so `history: chat` is all a conversation kept by the engine needs.

Models take the two sides in turns. Two records in a row of the same side (a person who wrote twice before
the answer came) are sent as one message, the second text under the first.

A record may hold what its agent called as well, in a field `calls`. Made of
`work(look).calls`, a `List<TaskCall>`, it is sent as the calls they were, each with its
answer: the desk that takes over reads what the first one looked up, and does not ask
again. In a list with `role` and `text`, it stands in the records of the assistant:

```leash,fragment
type Side = "user" | "assistant"
type Said { role: Side, text: Text, calls: List<TaskCall> }

let so_far = turns + [Said { role: "assistant", text: answer, calls: work(reply).calls }]
```

Say in the goal only what is new. What stands in `history` is sent once, and on a Claude
model the next turn reads it back at a fraction of its price.

## `escalate to`: handing a failed task up

A small model is cheap and fast and sometimes not good enough. The usual
shape is to let it try, and to hand the task to a larger model only when it
runs out of attempts. `escalate to` is that hand-over, written as one action
of an `on fail`:

```leash,fragment
on fail { [retry <N>]  escalate to <agent>[(<values>)]  ...  notify <role> "..."  abort }
```

*Listing 5-30: a small model, and a big one behind it (desk/main.leash)*

```leash
use roles { owner }

agent small {
  provider: local
  model:    hub::text::qwen_0_5b
  on fail { retry 1  escalate to big  notify owner "Neither model could sum it up"  abort }
}

agent big { provider: local  model: hub::text::qwen3_4b }

main(text: Text = "Leash runs agents inside a fixed plan and holds every result to checks.") {
  agent: small
  summary: Text = task sum {
    goal: "One sentence of at most twelve words that sums up: {text}"
    ensure summary.words <= 12   else "at most twelve words"
    ensure summary.words >= 4    else "a sentence, not a word"
  }
  return summary
}
```

Read the `on fail` of `small` from left to right: one more attempt
(`retry 1`); then the task goes to `big`; if `big` fails too, the owner is
told and the run stops. The `on fail` is on the agent, so it holds for every
task `small` does, in any workflow.

Here is a run of this program with both agents switched to `provider: http`
and a small script that plays the models: `small` hands in eighteen words,
then one; `big` hands in a sentence.

```text
#1    1             main             run.started         main by owner  plan bc4bcf7ef1df…
#2    1             main             workflow.started    
#3    1.1           sum              task.started        attempt 1  agent small
#4    1.1           sum              turn.asked          turn 0 of small
#5    1.1           sum              agent.turn          turn 0 -> submit
#6    1.1           sum              ensure.failed       summary.words <= 12
#7    1.1           sum              ensure.passed       summary.words >= 4
#8    1.1           sum              task.attempt_failed output: ensure failed: summary.words <= 12 (summary.words is 18): at most twelve words
#9    1.1           sum              task.started        attempt 2  agent small
#10   1.1           sum              turn.asked          turn 0 of small
#11   1.1           sum              agent.turn          turn 0 -> submit
#12   1.1           sum              ensure.passed       summary.words <= 12
#13   1.1           sum              ensure.failed       summary.words >= 4
#14   1.1           sum              task.attempt_failed output: ensure failed: summary.words >= 4 (summary.words is 1): a sentence, not a word
#15   1.1           sum              task.started        attempt 3  agent big
#16   1.1           sum              turn.asked          turn 0 of big
#17   1.1           sum              agent.turn          turn 0 -> submit
#18   1.1           sum              ensure.passed       summary.words <= 12
#19   1.1           sum              ensure.passed       summary.words >= 4
#20   1.1           sum              task.done           by big  Leash runs agents in a fixed plan, checked.
#21   1             main             workflow.done       
#22   1             main             run.done            Leash runs agents in a fixed plan, checked.
-- done
"Leash runs agents in a fixed plan, checked."
```

Attempt 3 is `big`'s, and `task.done` says `by big`. The larger model was
told what had been refused so far, as every new attempt is; how that works is
in [`ensure`: what done means](ch06-02-ensure.md).

### Whose `on fail` plays

A task can find an `on fail` in three places, and plays the first of: its
own, its agent's, the workflows' around it from the nearest out. When a task
climbs to another agent, the question is asked again for that agent:

- If the new agent has an `on fail` of its own, and the task wrote none
  itself, that policy plays from there: its `retry` says how many attempts
  the task has with it, its `escalate to` where it goes next, its `notify`
  who hears.
- If the new agent says nothing, the task goes on under the policy that
  brought it there. In Listing 5-30, `big` has no `on fail`, so the rest of
  `small`'s plays: `big` gets as many attempts as `small` had, then the owner
  is told.

Several `escalate to` may be written, each the next one up. A person's no to
a tool call, or a shut gate, ends the task without climbing: a bigger model
would not change that answer. Agents that hand a task round in a ring are
refused:

*Listing 5-31: two agents that escalate to each other*

```leash,fails
use roles { owner }

agent small { provider: local  model: hub::text::qwen_0_5b
  on fail { retry 1  escalate to big  notify owner "No summary"  abort } }
agent big   { provider: local  model: hub::text::qwen3_4b
  on fail { retry 1  escalate to small  notify owner "No summary"  abort } }

main(name: Text = "Ana") {
  agent: small
  return task "A welcome note for {name}"
}
```

```text
main.leash:4:3: agent `small` escalates in a ring (small -> big -> small): the task would never reach a person
main.leash:6:3: agent `big` escalates in a ring (big -> small -> big): the task would never reach a person
```

`escalate to senior(shop, "high")` gives the agent its inputs there, read from
where the `on fail` is written: an agent's inputs in an agent's `on fail`, the
workflow's names in a workflow's. `on fail` itself, with `retry`, `notify`,
`ask` and the kinds of failure, is the subject of
[Failures](ch10-00-failures.md).

## An agent is a value

`Agent` is a type. A workflow can take an agent as an input, a list can hold
agents, a record can have one for a field, and a task or a person can choose
one. That is how a workflow works with an agent its caller chooses.

*Listing 5-32: a review by whichever agent is handed in (desk/main.leash)*

```leash
use roles { owner }

agent junior { provider: local  model: hub::text::qwen_0_5b }
agent senior { provider: local  model: hub::text::qwen3_4b }

workflow review(text: Text, checker: Agent) -> Text {
  agent: checker
  on fail { retry 1  notify owner "No verdict on a note"  abort }
  verdict: Text = task check {
    goal: "Is this note clear? Answer in one sentence: {text}"
    ensure verdict.words >= 3   else "a sentence, not a word"
    ensure verdict.words <= 30  else "one sentence"
  }
  return "{checker}: {verdict}"
}

main(note: Text = "Welcome aboard.", who: Agent = junior) {
  let panel = [junior, senior]
  verdicts = for reader in panel {
    run review(note, reader) -> v
    yield v
  }
  run review(text: note, checker: who) -> chosen
  say "chosen reader is the senior: {who == senior}"
  return "{verdicts.join("\n")}\n{chosen}"
}

test "each reader reviews, and the one chosen again" {
  run main(who: senior)
  task check returns "The note is clear and kind."
  expect done
  expect result.contains("senior: The note is clear")
  expect result.contains("junior: The note is clear")
}
```

- `checker: Agent` is an input of type `Agent`. Inside `review`, `agent:
  checker` names it alone: where an agent works (`agent:`, `agents:`, `by:`,
  `escalate to`), a value that holds one is named by its name or its path
  (`desk.worker`, `panel.first`).
- `[junior, senior]` is a `List<Agent>`, and the loop runs `review` once with
  each.
- `"{checker}"` reads as the agent's name.
- `who == senior` compares agents: two are equal when they are the same
  agent given the same inputs.
- `who: Agent = junior` has a default. From the command line, an agent is
  given by name: `leash run desk who=senior`. One that takes inputs is given
  as JSON, `who={"agent": "senior", "given": {"shop": "Sud"}}`, and checked
  against the agent before the run begins.

```bash
leash test desk
```

```text
ok    each reader reviews, and the one chosen again  (30 events)
1 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/review[]/check
      `verdict` would pass as an answer beside the point (I'm sorry, I can't help with that.)
  main/review/check
      `verdict` would pass as an answer beside the point (I'm sorry, I can't help with that.)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

The test passes. The lines after it are `leash test` saying what the checks
of `check` would let through; closing that gap is the subject of
[Judges](ch06-03-judges.md).

### The compiler follows agent values

An agent handed around as a value still has to answer for failures.
`review` above has its own `on fail`. Take it out, and `review`'s task rests
on the `on fail` of whatever agent it is given; the compiler then follows the
value back through the whole program, to every agent it may be, and checks
each:

*Listing 5-33: a review that rests on its checker's on fail*

```leash,fails
use roles { owner }

agent junior { provider: local  model: hub::text::qwen_0_5b }
agent senior { provider: local  model: hub::text::qwen3_4b
  on fail { retry 1  notify owner "No verdict"  abort } }

workflow review(text: Text, checker: Agent) -> Text {
  agent: checker
  verdict: Text = task check {
    goal: "Is this note clear? Answer in one sentence: {text}"
    ensure verdict.words >= 3
  }
  return verdict
}

main(note: Text = "Welcome aboard.") {
  run review(note, senior) -> first
  run review(note, junior) -> second
  return "{first}\n{second}"
}
```

```text
main.leash:18:7: task `check` of `review` rests on the `on fail` of its agent (`checker`): neither it nor a workflow around it has one. That agent may be `junior`, named here, which has no `on fail`: give `junior` one, or the task, or `review`
```

The value is followed wherever a value goes: a `let`, a list, a record field,
a loop variable, what a workflow returns, what a test or a schedule gives.
An agent a task or a person chooses may be any agent of the program, so a
task that rests on it asks every agent for an `on fail`. The same following
holds a value's agents to `tools: none`, to `quarantined`, and to each
agent's `policy for`.

## Summary

An agent is a model behind one of five providers, declared entirely in the
file: its model, its settings, the name of its key, its price, its rules, and
what happens when its work fails. It does the work inside a task and nothing
else. Agents that differ in a setting are written `from` one another; a
workflow names several with `agents:` and gives a task to one with `by:`; a
task a small model cannot do climbs to a larger one with `escalate to`; and
an agent is a value that workflows take, lists hold and the compiler follows.
The [next chapter](ch06-00-tasks.md) turns to the task itself: what an agent
is asked, and how `ensure` decides that its work is done.
