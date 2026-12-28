# Declaring a workflow

A workflow names a piece of work, says what it takes and what it hands back,
and lists its steps in the order they run. This section builds one, an order
desk that totals a customer's order, and adds to it one construct at a time.
No listing here asks a model, so you can run each of them as it is.

## The smallest workflow

Make a folder `desk` and put this in `desk/main.leash`:

*Listing 4-1: a workflow with one input (desk/main.leash)*

```leash
workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}
```

Read it from the top:

- `workflow main` declares a workflow named `main`. `leash run` plays the
  workflow named `main` when you name no other. A program with one workflow of another name plays that one; with
  several and no `main`, it asks which.
- `(name: Text = "world")` is the list of its **inputs**. Each has a name and
  a type, and may have a default after `=`. An input with no default must be
  given by whoever starts the workflow.
- `-> Text` is the type of its **result**. Every workflow says what it hands
  back, so that whoever calls it, a person or another workflow, knows what
  they will get.
- The braces hold the **steps**. `let` names a value. `say` writes a line for
  whoever watches the run. `return` ends the workflow with its result, which
  must be of the type after `->`.

Run it:

```bash
leash run desk --view lines name=Ana
```

```text
#1    1             main             run.started         main  plan c308b7fffe15…
#2    1             main             workflow.started    
#3    1.1           say              said                Hello, Ana!
#4    1             main             workflow.done       
#5    1             main             run.done            Hello, Ana!
-- done
"Hello, Ana!"
```

Each line is one **event** of the run, in the order the engine wrote it. The
second column is the **address** of the step it is about: `1` is the workflow,
`1.1` its first step that does something. The [next section](ch04-02-the-plan.md)
explains where those addresses come from. In a terminal, `leash run` draws the
run as a tree instead; `--view lines` asks for one line an event, which is
what a log or a pipe gets anyway.

Inputs come from the command line as `name=value`. The value is read as the
type the input declares, so `discount=500` is an `Int` and `name=Ana` a `Text`. A
value that is not of the type stops the run before any step is played.

## The form

*Listing 4-2: the form of a workflow*

```leash,fragment
workflow <name>(<input>: <type> [untrusted] [= <default>], ...) -> <type> {
  <settings and hooks>
  <steps>
  return <value>
}
```

- `<name>` is lowercase, with `_` between words: `order_total`, not
  `OrderTotal`.
- Each `<input>` is a name and a type. `untrusted` marks an input that
  someone outside the program wrote, such as a customer's email; the compiler
  then follows that text and keeps it away from tools that act. See
  [Untrusted text and acting tools](ch08-02-untrusted.md).
- `-> <type>` is the result. It may be any type: `Text`, `Int`, `Bool`, a
  list, a record or choice type of the program.
- **Settings** (`agent:`, `on fail`, `budget` and the like, below) may stand
  anywhere among the steps. By custom they come first.
- **Steps** run in the order written. A step after `return` could never run,
  and the compiler refuses it.

## Totalling an order

Now make the desk do some work. An order is a list of lines, each with an item
and a price in cents. The desk deals in one currency, so its amounts are whole
numbers of the smallest unit, and nothing is ever a cent short.

*Listing 4-3: an order total, with a discount (desk/main.leash)*

```leash
type Line { item: Text, cents: Int }

workflow main(lines: List<Line>, discount: Int = 0) -> Int {
  let sum = lines.map(l => l.cents).sum
  say "{lines.len} line(s), {sum} cents"
  ensure sum >= discount   else "the discount is larger than the order"
  return sum - discount
}
```

What changed:

- `type Line { ... }` declares a record with two fields. Records are the
  subject of [Records](ch07-01-records.md); here you only need to know that
  `l.cents` reads a field.
- The workflow now takes a `List<Line>` with no default, and returns an `Int`.
- `lines.map(l => l.cents).sum` adds the prices. `.sum` of an empty list is
  `0`.
- `ensure` is a condition the workflow must meet. Written among a workflow's
  steps, it is checked where it stands; if it does not hold, the workflow
  fails with the words after `else`. Inside a task, the same keyword holds a
  model's result to a condition, and is the subject of
  [`ensure`: what done means](ch06-02-ensure.md).

A list of records is given on the command line as JSON:

```bash
leash run desk --view lines 'lines=[{"item": "mug", "cents": 1800}, {"item": "teapot", "cents": 4200}]' discount=500
```

```text
#1    1             main             run.started         main  plan 16ca578d3c81…
#2    1             main             workflow.started    
#3    1.1           say              said                2 line(s), 6000 cents
#4    1             main             ensure.passed       sum >= discount
#5    1             main             workflow.done       
#6    1             main             run.done            5500
-- done
5500
```

`name=@file` reads the value from a file, which is easier for anything long.
With `order.json` holding one line of 1800 cents, a discount larger than the
order fails the `ensure`:

```bash
leash run desk --view lines lines=@order.json discount=5000
```

```text
#1    1             main             run.started         main  plan 16ca578d3c81…
#2    1             main             workflow.started    
#3    1.1           say              said                1 line(s), 1800 cents
#4    1             main             ensure.failed       sum >= discount
#5    1             main             workflow.failed     ensure failed: sum >= discount: the discount is larger than the order
#6    1             main             run.failed          ensure failed: sum >= discount: the discount is larger than the order
-- failed: ensure failed: sum >= discount: the discount is larger than the order
   at main.leash:6, in main/ensure
```

The exit code says how a run ended: `0` done, `1` failed, `2` waiting for a
person, `3` cancelled. `--quiet yes` prints only what the program says and
its result, which is what a script usually wants:

```bash
leash run desk --quiet yes lines=@order.json
```

```text
1 line(s), 1800 cents
1800
```

## What the compiler refuses

A workflow is checked before it runs. Four mistakes are worth meeting now,
because the messages tell you what to write instead.

A workflow that does not say what it returns:

*Listing 4-4: no result type*

```leash,fails
workflow greet(name: Text) {
  return "Hello, {name}!"
}

main {
  run greet("Ana") -> g
  return g
}
```

```text
main.leash:1:10: workflow `greet` says what it returns, between its inputs and its `{`: `workflow greet(...) -> Text { ... }` (a `Text`, an `Int`, a type of the program). `main { ... }` needs no type: it returns what it returns
```

A result of the wrong type:

*Listing 4-5: a Text where an Int is promised*

```leash,fails
workflow count(name: Text) -> Int {
  return "Hello, {name}!"
}

main {
  run count("Ana") -> n
  return "{n}"
}
```

```text
main.leash:2:3: what `count` returns is a Text, where an Int is expected
```

A step that can never run:

*Listing 4-6: a step after return*

```leash,fails
main(name: Text = "Ana") {
  return "Hello, {name}!"
  say "done"
}
```

```text
main.leash:2:3: `return` ends the workflow: the steps after it would never be played
```

A name read before any step gives it a value:

*Listing 4-7: a name read too early*

```leash,fails
main(name: Text = "Ana") {
  say greeting
  let greeting = "Hello, {name}!"
  return greeting
}
```

```text
main.leash:2:7: `greeting` is read before anything produces it
```

A name is also given once per workflow: a second `let greeting` is refused
with ``main.leash:3:7: `greeting` is already defined in this workflow``. Inside
a loop, each item gives its names again; that is not a second definition.

## `main`

Listings 4-4 to 4-7 used a shorter form. `main` is `workflow main`, the
workflow `leash run` plays by default, and it may leave things out:

*Listing 4-8: the forms of main*

```leash,fragment
main { <steps> }
main(<input>: <type> [= <default>], ...) { <steps> }
main(<input>: <type>, ...) -> <type> { <steps> }
```

Without `->`, `main` returns a `Text`: what its `return` gives, or an empty
text when it has none. Only `main` may leave out its result type. Every other
workflow is called by something that needs to know the type, and Listing 4-4
showed the refusal.

## `say`, `return` and `yield`

Three steps hand values out, each to a different reader.

**`say`** is for whoever follows the run. It takes a text with `{values}` in
it, or any value. A `say` is on the journal like every step, and is said once:
a run resumed after a crash does not say it twice. With `--quiet yes` these
lines are all `leash run` prints besides the result, and a workflow served
over HTTP gives them to its caller as `said`.

When the reader is a program, give the value a name: `say progress: { at: 2, of: 5 }`. A page that
follows the run is sent an event named `progress` with that value, and has no text to take apart.

**`return`** ends the workflow and hands its result to whoever started it.
Its value must have the workflow's type. It may also end a branch, when there is nothing
left to do:

*Listing 4-9: a workflow that may end sooner (main.leash)*

```leash
use roles { owner }

type Line { item: Text, cents: Int }

workflow total(lines: List<Line>, voucher: Text = "") -> Int {
  if lines.is_empty { return 0 }

  let sum = lines.sum_by(l => l.cents)
  if voucher == "" { return sum }

  say "Voucher {voucher}: ten per cent off"
  return sum - sum / 10
}

test "nothing ordered, nothing to pay" {
  run total(lines: []) as owner
  expect result == 0
}

test "a voucher takes a tenth off" {
  run total(lines: [Line { item: "lamp", cents: 4500 }], voucher: "MAY") as owner
  expect said "Voucher MAY"
  expect result == 4050
}
```

With no lines the first `return` ends the workflow, and nothing below it is played. A `return` in a
loop ends the workflow too, at the item it stands at.

**`yield`** is what a block hands out. A `for` loop is a value: the list of
what each item yields. An `if` or a `match` that holds steps is a value too:
what its branch yields. Loops and branches are covered in
[Control flow](ch03-05-control-flow.md); here is how `yield` serves a
workflow:

*Listing 4-10: yield in a loop and in a branch (desk/main.leash)*

```leash
type Line { item: Text, cents: Int }

workflow main(lines: List<Line>, discount: Int = 0) -> Text {
  let sum = lines.map(l => l.cents).sum
  ensure sum >= discount   else "the discount is larger than the order"

  rows = for l in lines {
    let flag = if l.cents >= 4000 {
      yield " (large)"
    } else {
      yield ""
    }
    yield "{l.item}: {l.cents}{flag}"
  }

  say "{lines.len} line(s), {sum} cents"
  return "{rows.join("\n")}\ntotal: {sum - discount}"
}
```

`rows = for l in lines { ... }` names the list the loop makes: one text per
line of the order. Inside, the `if` yields one of two texts, and the loop's
body yields the row. `return` then joins the rows.

```bash
leash run desk --view lines lines='[{"item": "mug", "cents": 1800}, {"item": "teapot", "cents": 4200}]' discount=500
```

```text
#1    1             main             run.started         main  plan 73732a99ac4c…
#2    1             main             workflow.started    
#3    1             main             ensure.passed       sum >= discount
#4    1             main             loop.expanded       2 x l
#5    1[0]          main             branch.taken        l.cents >= 4000  (else branch)
#6    1[1]          main             branch.taken        l.cents >= 4000  (then branch)
#7    1.1           say              said                2 line(s), 6000 cents
#8    1             main             workflow.done       
#9    1             main             run.done            mug: 1800
teapot: 4200 (large)
total: 5500
-- done
"mug: 1800\nteapot: 4200 (large)\ntotal: 5500"
```

The journal records which branch each item took (`branch.taken`), under the
address of the item: `1[0]` is the first, `1[1]` the second. A run played
again reads those decisions back rather than deciding again.

## Workflow settings

A workflow that asks a model carries a few settings: who does its tasks, what
happens when one fails, how much it may spend. Here is the desk with every
common setting, and one task that asks a model for a sentence:

*Listing 4-11: a workflow with its settings (desk/main.leash)*

```leash
use roles { owner, clerk }

agent writer { provider: local  model: hub::text::qwen_0_5b }

type Line { item: Text, cents: Int }

workflow main(lines: List<Line>, discount: Int = 0) -> Text {
  label:    "Order desk"
  agent:    writer
  system:   "You write for the customers of a small pottery shop."
  autonomy: notify
  budget { credits: 10  time: 5m }
  access { run: [owner, clerk]  watch: [owner, clerk]  decide: [owner] }
  on fail { retry 1  notify owner "No note for an order"  abort }

  let sum = lines.map(l => l.cents).sum
  ensure sum >= discount   else "the discount is larger than the order"
  let note = task "One friendly sentence thanking the customer for an order of {lines.len} item(s)"
  say "{lines.len} line(s), {sum} cents"
  return "{note}\ntotal: {sum - discount}"
}
```

`use roles { owner, clerk }` declares the kinds of people the program knows;
[Roles and `ask`](ch09-01-ask.md) covers them. The `agent` block declares a
model on this machine; [Declaring an agent](ch05-01-declaring.md) covers it.
The settings, one by one:

| Setting | What it does |
|---|---|
| `label: "..."` | The name shown to people in the run's view and on the server. Fixed text: no `{values}`. |
| `agent: <agent>` | The agent that does every task inside this workflow, and inside the workflows it contains, unless a task names another with `by:`. |
| `agents: [a, b]` | Several agents: the first does every task that names none, the others are reached by `by:` or `escalate to`. See [Variants, fallbacks and agent values](ch05-03-variants.md). |
| `system: "..."` | Added to the system prompt of every task inside. A task's prompt is its agent's `system`, then each workflow's around it, outermost first, then its own. |
| `autonomy: auto \| notify \| ask` | Whether a person is told, or asked, before each task runs. See [Autonomy rules](ch09-03-autonomy.md). |
| `budget { credits: N  time: D  cost: 0.50 USD }` | A ceiling for this workflow: `credits` counts model turns, `time` the time spent in turns and tool calls, `cost` [what the models cost](ch09-02-approvals.md#a-workflows-own-limit-in-money). It is work that is counted, and not waiting: for a time by the clock, see [`try within`](ch10-01-on-fail.md#so-long-and-no-longer-try-within). |
| `access { run: ...  watch: ...  decide: ... }` | Which roles may start the workflow, follow it, and answer its questions; and, where it differs, who may stop it or pass its work on. See [Roles and `ask`](ch09-01-ask.md) and [Who sees it](ch11-08-people.md#who-sees-it-and-who-may-meddle). |
| `person: clerk(handler)` | Every question to a clerk is for this person, unless it names somebody. So are those of the workflows it plays. See [Work given to people](ch11-08-people.md#who-the-people-are). |
| `on fail { ... }` | What happens when a task inside runs out of attempts: here, one more try, then the owner is told and the run stops. See [`on fail`](ch10-01-on-fail.md). |

A few more settings make a workflow start on its own or keep things between
runs: `schedule`, `expose`, `notes`, `on signal`, `on ready`, `one per` and `shows`. They
belong to later chapters ([Signals](ch11-01-signals.md), [One run for
each](ch11-07-one-for-each.md), [Serving](ch15-02-serving.md), [Notes and carried
work](ch12-03-notes.md)).

### What the inputs must meet: `require`

A type says what an input is. What more it must be is said with `require`, and
in which words whoever gave another is told:

```leash
use roles { owner }

workflow order(priority: Int, day: Text = "2099-01-01") -> Int {
  require priority >= 1 && priority <= 5 else "a priority is from 1 (first) to 5 (last), not {priority}"
  require !day.is_before(today)          else "{day} is past"
  return priority
}

test "there is no ninth" { run order(priority: 9) as owner  expect refused "not 9" }
```

It is looked at before there is a run: a caller over HTTP is answered 400 with
these words, `leash run` prints them, and nothing is written. An `ensure`, among
the steps, is for what the run has worked out since.

### What can be left out

Two of these settings can also be left out. A program with exactly one agent
that takes no inputs need not name it: every task is that agent's. And a
workflow with no `on fail`, whose tasks and agents have none either, still has
one: each task is tried three times, then the run fails and whoever started
it is told. `leash explain --unsaid yes` prints what the engine fills in for
a program, which is the quickest way to see these defaults:

```bash
leash explain desk --unsaid yes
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
    note
        no `ensure` written: any text is accepted, provided something is handed in
        a run says at its end that no check read it (`unchecked: ok` to mean it)
        when it fails, its workflow's `on fail`: 2 attempts in all, then `owner` is told, then the run fails
```

The last line reads the workflow's `on fail` back to you: `retry 1` means two
attempts in all.

For the exhaustive list of settings and the exact rules of each, see
[Workflow settings](appendix-01-reference.md#workflow-settings) and
[workflow](appendix-01-reference.md#workflow) in the reference.

## What you have so far

A workflow is `workflow name(inputs) -> Type { steps }`: typed inputs, a typed
result, and steps run in the order written. `main` is the one `leash run`
plays, and may leave out its type. `say` speaks to whoever watches, `return`
ends the workflow with its result, at its end or from a branch, and `yield` is what a loop or a branch
hands out. Settings name the workflow's agent, its failure policy, its budget
and who may do what. The [next section](ch04-02-the-plan.md) shows what the
compiler makes of all this before the first step runs.
