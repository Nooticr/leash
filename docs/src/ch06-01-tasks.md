# Tasks

A **task** is the step that asks an agent for a piece of work: a goal in
words, a result of a declared type, and the conditions that result must meet.
It is the only step in which a model writes anything, and it is a step like
the others: it has an address in the plan, a line on the journal for each
attempt, and an end the audit looks for. This section builds a small customer
desk for a pottery shop: one task sorts each message, another writes the
reply.

## The shortest task

*Listing 6-1: two tasks written as calls (desk/main.leash)*

```leash
agent desk { provider: local  model: hub::text::qwen_1_5b }

type Kind = "refund" | "delivery" | "other"

main(message: Text = "My teapot arrived cracked. Can I have my money back?") {
  let kind: Kind = task "Is this message about a refund, a delivery, or something else? {message}"
  let reply = task "A short, kind reply to this {kind} message: {message}"
  say "sorted as {kind}"
  return reply
}

test "a refund request gets a reply" {
  run main()
  task kind returns "refund"
  task reply returns "We are sorry the teapot arrived cracked. We will refund you today."
  expect done
  expect result.contains("refund")
}
```

`task "<goal>"` asks the workflow's agent (here the only one) for the goal,
with the values it names written in: `{message}` becomes the customer's text.
The result is bound by the `let`, and the task is named after it: `kind` and
`reply`. Its type is what the `let` says, `Kind`, or `Text` when it says
nothing.

`Kind` is a **choice type**: one of three words and nothing else. The model is
shown the three as the only shape it may hand in, and an answer that is none
of them is refused as of the wrong type. That alone is a check, and often the
best one: a model asked to choose among three words cannot ramble. Choice
types are the subject of [Choices and `enum`](ch07-02-enums.md).

The `test` plays the workflow with no model: `task kind returns "refund"` is
what the agent would hand in. Run it:

```bash
leash test desk
```

```text
ok    a refund request gets a reply  (15 events)
1 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/reply
      nothing computed reads what `reply` says: an answer beside the point passes there, and so do a thousand words
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

The test passed, and `leash test` then said something uncomfortable: `reply`
is held to nothing. A short task is held to its type and to having something
in it, and the engine refuses a result that only says the task back, but
"I'm sorry, I can't help with that." would be taken, and so would a thousand
words. A real run says the same at its end, for each text no check read. The
short form is for starting; what makes a result trustworthy is written in
braces.

## A task written out

*Listing 6-2: the same desk, with its tasks written out (desk/main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_1_5b }

type Kind = "refund" | "delivery" | "other"

main(message: Text = "My teapot arrived cracked. Can I have my money back?") {
  on fail { retry 2  notify owner "A customer message was not answered"  abort }

  task sort -> kind: Kind {
    goal:      "Is this message about a refund, a delivery, or something else? {message}"
    unchecked: ok
  }

  reply: Text = task answer {
    goal: "A short, kind reply to this {kind} message: {message}"
    ensure reply.words >= 8             else "two sentences, not a word"
    ensure reply.words <= 60            else "at most sixty words"
    ensure reply.lower != message.lower else "a reply, not the message said back"
  }

  say "sorted as {kind}"
  return reply
}

test "a refund request gets a reply" {
  run main()
  task sort returns "refund"
  task answer returns "We are sorry the teapot arrived cracked. We will refund you today."
  expect done
  expect result.contains("refund")
}
```

```bash
leash test desk
```

```text
ok    a refund request gets a reply  (16 events)
1 test(s), 0 failed
```

No more warning. The two forms of a task written out are the same task:

```leash,fragment
task <name> -> <result>: <type> {
  goal: "<what to do, with {values}>"
  [<setting>: <value>]
  ensure <condition> [else "<plain words>"]
  ...
  [on fail { ... }]
}

<result>: <type> = task <name> { ... }
```

- `<name>` names the task: in the plan, on the journal, in a test
  (`task answer returns ...`), in `leash explain`.
- `<result>: <type>` names the result and says its type. The result is bound
  to `<result>` for the steps after the task, and the `ensure` lines read it by
  that name.
- `goal:` is what the agent is asked, in words. `{name}` writes a value in.
  The goal may also be a value, `goal: brief(ticket)`. The engine adds what
  the agent can read, the checks and how to hand in; `prompt:` in its place
  [sends your words alone](#sent-as-it-is-written-prompt).
- `ensure` lines say when the result is ready. Each is a condition the engine
  checks, in order; `else` says it in plain words, for the model and for the
  person who reads why a run failed. They are the subject of the
  [next section](ch06-02-ensure.md).
- `on fail` may be written on the task itself, and then comes before its
  agent's and its workflow's.

The short form is a task written out with its name taken from the result:
`let reply = task "..."` is `reply: Text = task reply { goal: "..." }`, and
`return task "..."` is a task named `answer` (then `answer_2`) of the
workflow's result type. A short task may still take braces after its goal,
for settings and checks:

```leash,fragment
let reply = task "A short reply to: {message}" {
  ensure reply.words <= 60   else "at most sixty words"
}
```

### A task must say what done means

A task written out with no `ensure` is refused, because nothing would say what
"ready" means:

*Listing 6-3: a task with no ensure*

```leash,fails
agent desk { provider: local  model: hub::text::qwen_1_5b }

main(name: Text = "Ana") {
  note: Text = task thanks {
    goal: "One friendly sentence thanking {name} for an order"
  }
  return note
}
```

```text
main.leash:4:21: task `thanks` has no `ensure`: nothing says what "ready" means
```

The one exception is `sort` in Listing 6-2. Its result is a choice and holds
no text for a check to read, so `unchecked: ok` may stand in for an `ensure`:
the task says, in the file, that its result is free. A check that has the
model agree with what the program already knows only costs attempts. Where
the program knows better, it says so in a step after the task. `unchecked:
ok` is accepted only for results made of choices: `Bool`, a choice type, or a
record or list of those. On a `Text` it is refused with the same message as
Listing 6-3.

## Typed results

A task's result may be any type of the program: a number, a list, a record.
The model is shown the shape and must hand in that shape; the compiler checks
every use of it.

*Listing 6-4: a field the result does not have*

```leash,fails
agent desk { provider: local  model: hub::text::qwen_1_5b }

type Order { id: Text, cents: Int }

main(mail: Text = "Order A-17, 36 euros") {
  order: Order = task read {
    goal: "Read the order number and amount in cents from: {mail}"
    ensure order.total > 0
  }
  return order.id
}
```

```text
main.leash:8:18: Order has no field `total` (it has: id, cents)
```

And a word that is none of a choice type's words is refused where it is
written, before anything runs:

*Listing 6-5: a misspelt choice*

```leash,fails
agent desk { provider: local  model: hub::text::qwen_1_5b }

type Kind = "refund" | "delivery" | "other"

main(m: Text = "Refund please") {
  kind: Kind = task sort { goal: "Is this a refund, a delivery, or other? {m}"  unchecked: ok }
  return if kind == "refnud" { "r" } else { "q" }
}
```

```text
main.leash:7:13: "refnud" is not a Kind: it is one of "refund", "delivery", "other"
```

## Task settings

Besides its goal and its checks, a task takes settings that say who does it,
what it may read and touch, and what the engine does to its result. Here
are most of them, in a desk that totals an order, writes a line, and saves
it as a note in a CRM:

*Listing 6-6: task settings (desk/main.leash)*

```leash
use roles { owner }
use tools { calc }

agent desk  { provider: local  model: hub::text::qwen_1_5b }
agent clerk { provider: local  model: hub::text::qwen_0_5b }

type Order { quantity: Int, unit_cents: Int }

api crm {
  url: "https://crm.example/api"
  tool add_note(id: Int, body: Text) -> Text once post "/contacts/{id}/notes" "Add a note to a contact."
}

main(order: Order = Order { quantity: 3, unit_cents: 1800 }, customer: Int = 7) {
  agents: [desk, clerk]
  access { decide: [owner] }
  on fail { retry 2  notify owner "The order of customer {customer} was not handled"  abort }

  task compute -> total: Int {
    label:  "Work out the total"
    by:     clerk
    goal:   "The total in cents: {order.quantity} times {order.unit_cents}"
    tools:  [calc]
    answer: [calc]
    ensure total == order.quantity * order.unit_cents
  }

  task line -> thanks: Text {
    system:  "Be brief."
    goal:    "A thank-you line for an order of {order.quantity} mugs"
    tools:   []
    fix:     thanks.trim
    fix:     thanks.first_words(12)
    example: "Thank you for choosing our mugs"
    ensure thanks.words >= 4   else "a line, not a word"
  }

  task save -> receipt: Text {
    goal:     "Save this line as a note on contact {customer} with add_note: {thanks}"
    tools:    [add_note]
    requires: [add_note]
    reads:    [total]
    autonomy: ask
    empty:    ok
    ensure receipt.len <= 200
  }

  return "{total} {thanks} {receipt}"
}
```

`use tools { calc }` brings in the engine's calculator, and `api crm` declares
a tool that is a plain HTTP request; tools are the subject of
[Tools](ch08-00-tools.md). The settings, in the order they appear:

| Setting | What it does |
|---|---|
| `label: "..."` | The name shown to people. Fixed text. |
| `by: <agent>` | The agent that does this task, instead of the workflow's first. `by: clerk("Sud")` gives it inputs. |
| `tools: [a, b]` | The tools the agent is offered for this task, and no others; `[]` for none. `calc`, the engine's calculator, is offered beside them, named or not, except to a small model on this machine, a `remote` agent, and an agent whose policy denies `leash.calc`. `refund(customer: order.customer)` gives an input itself, and [the agent does not see it](ch08-01-declaring.md#what-the-program-gives-itself-refundcustomer-ordercustomer). |
| `answer: [calc]` | Tools whose answer may be the result: when `calc` answers a value that would pass the type and every `ensure`, it is handed in, as if the agent had. A small model that works a sum out and then loses its place is done all the same. The task's checks must then all be computed. |
| `system: "..."` | Added to the system prompt, after the agent's and the workflows'. |
| `fix: <expression>` | Applied by the engine to the result before it is checked, in turn when there are several. A fix gives a value of the same type and calls no tool. It does what trimming, cutting and lowering can do; it does not make a wrong answer right. |
| `example: <value>` | One result of the right form, shown as a form and not as the answer. Small models follow one example better than a paragraph; give one that could not be the answer. |
| `requires: [t]` | Tools the agent must have called, and been answered by, before it may hand in. The agent is not offered the hand-in until then. |
| `reads: [x]` | More values for the agent to read. By default it reads only what its goal, its system text and its checks name. A value is read whole: a goal that says `{client.city}` sends all of `client`. To send the city alone, name it first: `let city = client.city`, then `{city}`; `expect !told task "..."` in a test holds what must not leave to it. |
| `autonomy: ask` | A person is asked before this task runs; see [Autonomy rules](ch09-03-autonomy.md). |
| `empty: ok` | An empty text is a result. Otherwise a text with nothing in it is refused, or is `none` where the result is a `Text?`. |

A few more settings connect a task to what outlives a run, and have their
own sections: `knows:` (passages of a [knowledge](ch12-02-knowledge.md)
source), `remembers:` (what the task proposes to write to a
[memory](ch12-01-memory.md)), and `learns:` (what was refused before, from a
[lessons](ch06-04-learning.md) store). Two more are below: `unchecked: ok`
and `explore` with `pick`. A goal may also place the list of its checks where
it wants them, with `{checks}`. The full table is
[Task settings](appendix-01-reference.md#task-settings) in the reference.

The compiler holds the settings to each other: a `requires` tool must be in
`tools`, an `example` must be of the task's type, a `fix` must give the same
type (a record's fix rebuilds the record: `fix: Answer { ...answer, reply:
answer.reply.trim }`), and an `answer` task may not use `check` or `judge`.

## What must hold before it: `require`

An `ensure` is what the result must meet. `require` is what must hold before the task begins, looked at with no model:

*Listing 6-6a: three tasks that do not begin at any price (main.leash)*

```leash
use roles { owner }

type Order { id: Text  lines: List<Text>  wish: Text? }

notes desk { free: Int = 0 }

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

workflow pack(order: Order) -> Text {
  agent: clerk
  task greet -> card: Text? {
    require order.wish.exists else skip
    goal: "Write a card that says: {order.wish}"
    ensure card.exists
  }
  task list -> packed: Text {
    require order.lines.len > 0 else "order {order.id} has nothing in it"
    require desk.free > 0       else wait timeout 3d
    goal: "Write the packing list of {order.lines.join(", ")}"
    ensure packed.words > 0
  }
  return "{card ?? "no card"} / {packed}"
}

test "no wish: no card, and no model is asked for one" {
  given desk.free = 1
  task list returns "1 mug"
  run pack(order: Order { id: "o1", lines: ["mug"] }) as owner
  expect result == "no card / 1 mug"
}

test "nothing to pack" {
  run pack(order: Order { id: "o1", lines: [] }) as owner
  expect failed "order o1 has nothing in it"
}

test "it waits for a desk" {
  run pack(order: Order { id: "o1", lines: ["mug"] }) as owner
  expect waiting
}
```

What follows `else` says what becomes of the task when it does not hold:

| | |
|---|---|
| `else "why"` | the task fails, in these words. No attempt is made and no `on fail` retries it: nothing would be different |
| `else skip` | it is left out, and its result is `none`: the type is a `Text?` |
| `else wait timeout 3d` | the run waits until it holds, as with [`wait until`](ch11-02-waiting.md#waiting-until-something-holds-wait-until), and fails after three days |

They are looked at in the order written. What one has settled the rest of the task knows: after `require order.wish.exists`, the goal may say
`{order.wish}` where a text is wanted. It holds for this task alone, not for the steps after it.

A `require` always says which of the three. `requires: [tool]`, with an `s`, is another thing: a tool to be called on the way.

## Sent as it is written: `prompt:`

A `goal` is worked into a message: the engine adds what the task can read,
the list of its checks, a calculator, and a tool to hand the result in with.
That wording was measured, and it is what most tasks want. When you already
have the exact words, brought from another program or tuned by hand, write
`prompt:` in place of `goal:`.

```leash
use roles { app }

agent writer { provider: anthropic  model: "claude-haiku-5-5" }

main(topic: Text) -> Text {
  agent: writer
  task joke -> said: Text {
    prompt: "Write one short joke about {topic}."
    ensure said.words <= 40 else "at most forty words"
  }
  return said
}

test "it is sent these words" {
  run main(topic: "crabs") as app
  task joke returns "Why did the crab blush? The sea weed."
  expect told joke "Write one short joke about crabs."
  expect !told joke "forty words"
}
```

The model is sent that sentence, and nothing else. **For a `Text` or a `Text?`,
what it answers in words is the result**, with no tool to call. With `tools:`
it works until a turn that calls none, and that turn's words are the result.
Each tool goes by the name you gave it, a [workflow of
yours](ch04-03-calling.md) too.
For any other type it hands the result in, as it does for a `goal`.

The checks hold the answer all the same. The model does not know them before
its first answer unless you say so: write `{checks}` where the list should
stand (and `{rounds}`, in a `repeat`, for what the earlier rounds gave). An
answer that is refused is tried again, and that time it is told why.

What the task itself names still goes beside your words: `system:`, `tools:`,
`reads:`, `knows:`, `learns:`, an `example:`. A value your words only mention is
not sent a second time.

## `explore` and `pick`: several candidates, one kept

Some work has no single right answer, and the first try of a model is rarely
its best. `explore: N` has the task written N times side by side, each
candidate told it is one of several and to take its own approach; then one
more turn sees all the candidates and hands in the number of the one to keep,
by the criterion `pick:` gives.

*Listing 6-7: three openers, one kept (desk/main.leash)*

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana", item: Text = "a teapot") {
  task opener -> line: Text {
    goal:    "The first line of a thank-you note to {name}, who bought {item}"
    explore: 3
    pick:    "the warmest line that names what was bought"
    ensure line.contains(name)   else "the line names the customer"
    ensure line.words >= 4       else "a line, not a name"
    ensure line.words <= 15      else "at most fifteen words"
  }
  say "{line_candidates.len} candidates"
  return line
}

test "three openers, one kept" {
  run main()
  task opener when line_number == 1 returns "Thank you so much, Ana!"
  task opener when line_number == 2 returns "Ana, your teapot is on its way, and we are so glad."
  task opener returns "Dear Ana, thank you for choosing our teapot."
  task opener_pick returns 3
  expect done
  expect result.contains("teapot")
}
```

Nothing new holds this up: it is a loop over the task, a task that picks, and
the result bound to the task's name. The plan shows it:

```text
plan e22b87681f0f
1               main                       workflow  
1.1[i]            opener                   task      tools=[] ensure x3
1.2               opener_pick              task      tools=[] ensure x1
1                 if true                    
1                 else                       
1.3               say                      say       
```

So every candidate is held to the task's own `ensure`s, with attempts of its own (a candidate that keeps failing fails the task, unless
[fewer are enough](#when-not-every-candidate-passes)), and the candidates are
also a list, `line_candidates`. Each candidate is told its number,
`line_number`, which is also how the test above answers each one differently.
`explore` takes 2 to 8, needs `pick`, and cannot go with `requires` (each
candidate would call the tool). It costs N tasks and one more turn. When the
candidates should be picked by another, larger model, use `best of` instead;
see [Best of N, lessons and learning](ch06-04-learning.md).

### When not every candidate passes

One good line out of three is all that is needed, so why fail for the two others? `explore: 3 at least 1` says how many have to pass.

*Listing 6-7b: one good opener is enough (desk/main.leash)*

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana", item: Text = "a teapot") -> Text {
  on fail { notify owner "The note was not written" abort }
  task opener -> line: Text? {
    goal:    "The first line of a thank-you note to {name}, who bought {item}"
    explore: 3 at least 1
    pick:    "the warmest line that names what was bought"
    ensure line == none || line.contains(name) && line.words >= 4
    on fail { retry 1  notify owner "No opener: {failure_reason}"  skip }
  }
  return line ?? "Dear {name}, thank you."
}

test "two are good, and one of them is picked" {
  run main() as owner
  task opener when line_number == 1 returns "Thanks."
  task opener when line_number == 2 returns "Ana, your teapot is on its way."
  task opener returns "Dear Ana, enjoy your new teapot."
  task opener_pick returns 2
  expect result == "Dear Ana, enjoy your new teapot."
  expect !notified owner
}

test "one is good: there is nothing to pick" {
  run main() as owner
  task opener when line_number == 2 returns "Ana, your teapot is on its way."
  task opener returns "Thanks."
  expect result == "Ana, your teapot is on its way."
}

test "none is good" {
  run main() as owner
  task opener returns "Thanks."
  expect result == "Dear Ana, thank you."
  expect notified owner "none of the 3 candidates passed"
}
```

```text
ok    two are good, and one of them is picked  (33 events)
ok    one is good: there is nothing to pick  (36 events)
ok    none is good  (46 events)
3 test(s), 0 failed
```

Each candidate has the retries of the task's `on fail`. One that still does not pass is one candidate less, and nobody hears of it; the pick is among those that
passed. If too few do, the task has failed: the owner is told once, with what each was refused for, and here the run goes on without the line (`skip`, which is
why the type is `Text?`). `line_candidates` holds those that passed, and `line_dropped` the number and the reason of each that did not, as two parts: `line_dropped.map(d => "{d.0}: {d.1}")`. The pick has to succeed whatever `at least` says: if its agent cannot be reached, the task has failed.

Every task in this section ended with a few `ensure` lines. The
[next section](ch06-02-ensure.md) is about what those lines can say, and what
happens when one does not hold.
