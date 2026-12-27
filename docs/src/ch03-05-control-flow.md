# Control flow

A workflow is played from top to bottom, but most real work needs to choose
(a refund goes one way, a question another) and to repeat (every line of an
order, every message of an inbox, again until a draft is short enough).
Leash has four constructs for that: `if` and `match` choose, `for` goes over
a list, and `repeat` goes round until a condition holds.

Two things set them apart from their cousins in other languages. First,
they are **values**: an `if` gives one of two values, a `match` one of
several, a `for` the list of what each item handed out, a `repeat` what its
last round handed out. Second, when they hold steps (a task, a question to a
person), they are **part of the plan**: every branch is on it before the run
begins, and the branch a run takes is written to the journal. And there is
one construct they leave out on purpose: `while`.

## `if`

The simplest use of `if` chooses which steps to play:

*Listing 3-37: an `if` that chooses what to say (shipping/main.leash)*

```leash
main(total_cents: Int = 3750) {
  if total_cents >= 5000 {
    say "shipping is free"
  } else if total_cents >= 2000 {
    say "shipping is 5.00"
  } else {
    say "shipping is 8.00"
  }
  return "ok"
}
```

```bash
leash run shipping --view lines
```

```text
#1    1             main             run.started         main  plan 27bb8e2c3657…
#2    1             main             workflow.started    
#3    1             main             branch.taken        total_cents >= 5000  (else branch)
#4    1             main             branch.taken        total_cents >= 2000  (then branch)
#5    1.2           say              said                shipping is 5.00
#6    1             main             workflow.done       
#7    1             main             run.done            ok
-- done
"ok"
```

The form:

```leash,fragment
if <condition> { <steps> }
if <condition> { <steps> } else { <steps> }
if <condition> { <steps> } else if <condition> { <steps> } else { <steps> }
```

- The **condition** is any expression that gives a `Bool`. It needs no
  brackets around it, and the braces around each branch are required. A
  number or a text is never taken as true or false: `if total_cents` is
  refused with "`if total_cents` is an Int: it must be true or false".
- `else` is optional when the `if` only plays steps.
- `else if` chains another choice, made only when every one before it said
  no. The run above shows it: the first condition is false, so the `else`
  is taken, and inside it the second condition is true.

Each choice is an event of the journal, `branch.taken`, with the condition
as written and the branch played. When you read a run later, you can see not
only what it did but why it went that way.

### `if` as a value

Wherever a value goes, an `if` can give one:

*Listing 3-38: `if` giving a value (shipping/main.leash)*

```leash
main(total_cents: Int = 3750) {
  let shipping = if total_cents >= 5000 { 0 } else { 500 }
  let tone = if total_cents >= 10000 { "formal" } else if total_cents >= 2000 { "warm" } else { "brief" }
  say "shipping {shipping}, tone {tone}"
  return "ok"
}
```

```text
shipping 500, tone warm
ok
```

Each branch holds a value, and the `if` gives the value of the branch that
is taken. This replaces the `cond ? a : b` of other languages. Two rules
follow from it being a value. It must have an `else`, since there must be a
value either way:

*Listing 3-39: an `if` that gives a value, with no `else` (shipping/main.leash)*

```leash,fails
main(total_cents: Int = 3750) {
  let shipping = if total_cents < 5000 { 500 }
  return "{shipping}"
}
```

```text
main.leash:2:18: an `if` that gives a value has an `else`: there is a value either way
       2 |   let shipping = if total_cents < 5000 { 500 }
         |                  ^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

And both branches give the same type, since `shipping` has one type:

*Listing 3-40: branches that give two types (shipping/main.leash)*

```leash,fails
main(total_cents: Int = 3750) {
  let shipping = if total_cents >= 5000 { "free" } else { 500 }
  return "{shipping}"
}
```

```text
main.leash:2:18: the two branches of the `if` give a Text and an Int: a value has one type
       2 |   let shipping = if total_cents >= 5000 { "free" } else { 500 }
         |                  ^^
1 error(s): nothing was run
```

A branch may start with `let`s of its own before its value:
`if big { let base = 500  base * 2 } else { 0 }`.

### A branch that holds steps, and `yield`

A branch often does work before it has a value: it asks a person, or runs a
task. Then the branch holds steps, and hands its value out with **`yield`**:

*Listing 3-41: a branch with a question in it, giving a value (orders/main.leash)*

```leash
use roles { owner }

main(total_cents: Int = 3750) {
  note = if total_cents > 20000 {
    ask owner -> ok: Approval { label: "Accept this large order?"  show: total_cents }
    yield "accepted by the owner"
  } else {
    say "a small order: accepted"
    yield "accepted"
  }
  return note
}
```

```bash
leash run orders total_cents=25000 --view lines
```

```text
#1    1             main             run.started         main by owner  plan 7e192f4c0729…
#2    1             main             workflow.started    
#3    1             main             branch.taken        total_cents > 20000  (then branch)
#4    1.1           ok               ask.waiting         owner: Accept this large order?  [approve | reject]
-- waiting for a human
   1.1  owner: Accept this large order?  [approve | reject]
```

The form is `<name> = if <condition> { <steps> yield <value> } else { <steps>
yield <value> }`. The `if` is now a step of the plan, and `note` is what the
branch played yields. (`let note = if ...` means the same.) You used this in
the [support desk](ch02-00-support-desk.md#answering-questions).

What a branch makes stays inside it. A name given in a branch is gone after
the closing brace, since the other branch may not have made it:

*Listing 3-42: a name made inside a branch, read outside it (orders/main.leash)*

```leash,fails
main(total_cents: Int = 3750) {
  if total_cents > 20000 {
    let shipping = 0
  }
  return "{shipping}"
}
```

```text
main.leash:5:12: `shipping` is read before anything produces it
       5 |   return "{shipping}"
         |            ^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

`yield` is the way out: name the `if`, and have each branch yield the value.
Inside a loop, an `if` with no name hands what it yields to the loop, so
`for m in messages { if m.urgent { yield m } }` gives the urgent ones.

## `match`

`if` chooses by a condition. `match` chooses by a value, among as many
arms as you need, and the compiler makes sure every possible value has an
arm:

*Listing 3-43: `match` on a choice, on a number, and on an optional value (triage/main.leash)*

```leash
type Kind = "refund" | "question" | "complaint"

main(kind: Kind = "question", waiting_days: Int = 3, order: Text? = none) {
  let hours = match kind {
    "refund" => 4
    "question" | "complaint" => 24
  }
  let age = match waiting_days {
    0 => "today"
    1 => "yesterday"
    n if n < 7 => "{n} days ago"
    _ => "over a week ago"
  }
  let about = match order {
    none => "no order"
    code => "order {code}"
  }
  say "answer within {hours}h; asked {age}; {about}"
  return "ok"
}
```

```bash
leash run triage --quiet yes
leash run triage kind=refund waiting_days=12 order=A-17 --quiet yes
```

```text
answer within 24h; asked 3 days ago; no order
ok
answer within 4h; asked over a week ago; order A-17
ok
```

The form:

```leash,fragment
match <value> {
  <pattern> => <value>
  <pattern> if <condition> => <value>
  ...
}
```

Each line is an **arm**: a pattern, `=>`, and the value the `match` gives
when the pattern takes the value. The arms are tried from the top, and the
first that takes the value is the one played. Arms go one to a line; on a
single line, separate them with commas. The patterns used above:

| Pattern | Takes |
|---|---|
| `"refund"`, `0`, `true`, `none` | exactly that value |
| `"question" \| "complaint"` | either one |
| `n` (any name) | anything, and calls it `n` in the arm |
| `_` | anything, and names nothing |
| `n if n < 7` | the pattern, when the condition after `if` also holds |

The last arm of `match order` shows what a name does with an optional value:
`none` takes the missing case, and `code` takes the rest, as a plain `Text`.
Patterns can also take tuples and the shapes of an `enum` apart; that is the
subject of [`match` and patterns](ch07-03-match.md).

### Every value has an arm

A `match` must cover every value it can be given. On a choice type, that
means every word:

*Listing 3-44: a `match` that leaves out a choice (triage/main.leash)*

```leash,fails
type Kind = "refund" | "question" | "complaint"

main(kind: Kind = "question") {
  let hours = match kind {
    "refund" => 4
    "question" => 24
  }
  return "{hours}"
}
```

```text
main.leash:4:15: this `match` on a Kind leaves out "complaint": give each an arm, or end with `_ => ...` for the rest
       4 |   let hours = match kind {
         |               ^^^^^
1 error(s): nothing was run
```

This is what makes choice types safe to grow. Add `"praise"` to `Kind`, and
the compiler lists every `match` that must now say what to do with it. For
numbers and free texts, which have too many values to list, the last arm is
`_` or a name. An arm with an `if` covers nothing for this count, since its
condition may be false. And an arm that no value can reach is refused too,
as a sign of a mistake:

*Listing 3-45: an arm below one that takes everything (triage/main.leash)*

```leash,fails
type Kind = "refund" | "question" | "complaint"

main(kind: Kind = "question") {
  let hours = match kind {
    "refund" => 4
    _ => 24
    "complaint" => 1
  }
  return "{hours}"
}
```

```text
main.leash:7:5: this arm is never reached: an arm above it takes everything
       7 |     "complaint" => 1
         |     ^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

### A `match` that holds steps

As with `if`, an arm may hold steps between braces, and hand its value out
with `yield`. Every arm is then a branch of the plan:

*Listing 3-46: a `match` whose arms hold steps (desk/main.leash)*

```leash
use roles { owner }

type Kind = "refund" | "question" | "complaint"

main(kind: Kind = "question", message: Text = "My mug arrived broken.") {
  reply = match kind {
    "refund" => {
      ask owner -> ok: Approval { label: "Refund this customer?"  show: message }
      yield "refund approved"
    }
    "complaint" => {
      say "a complaint: {message}"
      yield "passed to the owner"
    }
    "question" => { yield "answered" }
  }
  return reply
}
```

```bash
leash run desk kind=complaint --view lines
```

```text
#1    1             main             run.started         main by owner  plan 45fd2a3db33d…
#2    1             main             workflow.started    
#3    1             main             branch.taken        kind is "refund"  (else branch)
#4    1             main             branch.taken        kind is "complaint"  (then branch)
#5    1.2           say              said                a complaint: My mug arrived broken.
#6    1             main             workflow.done       
#7    1             main             run.done            passed to the owner
-- done
"passed to the owner"
```

The journal records the arms tried and the one taken.

## `for`

`for` plays its body once for each item of a list. Like `if`, it can be a
plain step, or give a value:

*Listing 3-47: a `for` as a step, and a `for` that gives a list (lines/main.leash)*

```leash
type Line { item: Text, quantity: Int, unit_cents: Int }

main(lines: List<Line> = [Line { item: "blue mug", quantity: 3, unit_cents: 1250 }, Line { item: "teapot", quantity: 1, unit_cents: 2400 }]) {
  for line in lines {
    say "{line.quantity} x {line.item}"
  }
  let totals = for line in lines {
    let cents = line.quantity * line.unit_cents
    yield cents
  }
  say "line totals: {totals}, in all {totals.sum.to_money}"
  return "ok"
}
```

```bash
leash run lines --view lines
```

```text
#1    1             main             run.started         main  plan 029eafd9f368…
#2    1             main             workflow.started    
#3    1             main             loop.expanded       2 x line
#4    1.1[0]        say[0]           said                3 x blue mug
#5    1.1[1]        say[1]           said                1 x teapot
#6    1             main             loop.expanded       2 x line
#7    1.2           say              said                line totals: [3750,2400], in all 61.50
#8    1             main             workflow.done       
#9    1             main             run.done            ok
-- done
"ok"
```

The form:

```leash,fragment
for <item> in <list> { <steps> }
<name> = for <item> in <list> { <steps>  yield <value> }
```

- `<item>` names each item in turn, inside the body.
- `<list>` is any expression that gives a list.
- With a name in front, the `for` gives a **list**: one value for each item,
  what that item's body yielded, in the order of the list. Here `totals` is
  `[3750, 2400]`.

When a `for` runs, the engine first expands it into one step for each item
(`loop.expanded`, `2 x line`), and each item's steps get an address with the
item's position in brackets: `1.1[0]` is the `say` of the first item. So
each item of a loop is recorded, and a run that stops in the middle of a
list of a hundred messages goes on at the message where it stopped.

Each item makes its own names: `cents` above is made afresh for each line.
This is the one place a name is given more than once, and it is safe for
the same reason: each item is its own piece of the run.

### Taking items apart, counting, and carrying a value

*Listing 3-48: `enumerate`, `range`, and `previous` (count/main.leash)*

```leash
main(names: List<Text> = ["ana", "louis", "mia"]) {
  for (i, name) in names.enumerate {
    say "{i}. {name.upper}"
  }
  let squares = for n in range(1, 4) { yield n * n }
  let running = for n in range(1, 4) {
    let sum = (previous(sum) ?? 0) + n
    yield sum
  }
  say "{squares} {running}"
  return "ok"
}
```

```text
1. ANA
2. LOUIS
3. MIA
[1,4,9,16] [1,3,6,10]
ok
```

- `.enumerate` turns a list into a list of `(position, item)` tuples,
  counted from 1, which `for (i, name) in ...` takes apart.
- `range(a, b)` is the list of whole numbers from `a` to `b`, both
  included.
- `previous(sum)` is what `sum` was at the end of the item before. The first
  time there is no item before, so it is none, and `?? 0` says what to start
  from. This is how a value is carried from one item to the next without
  assignment: `running` is a running total. `previous` is only allowed
  inside a loop.

### What a `for` gives

A `for` that is given a name gives the list of what its items yield. An item
that yields nothing is not in it, so an `if` with no `else` keeps some:

*Listing 3-49: a `for` that yields for some of its items (names/main.leash)*

```leash
main(names: List<Text> = ["ana", "louis", "mia"]) {
  let long = for name in names {
    if name.len > 3 { yield name }
  }
  return long.join(", ")
}
```

```bash
leash run names --quiet yes
```

```text
louis
```

An `if`, a `match` or a `race` that has no name hands what it yields to the
loop around it. One that has a name keeps it: `let kept = if … { yield name }
else { yield "" }` yields to `kept`, and the loop gets nothing from it. A
named `for` in which nothing yields at all is refused, since its list would
always be empty.

When there is no step to play, filter the list instead, with a lambda:
`let long = names.filter(n => n.len > 3)`. List methods like `filter`,
`map`, `sum_by` and `group_by` do in one expression what a loop of plain
computation would, and are listed in [List](std/list.md). A `for` is for
the loops that hold steps: a task for each message, a question for each
refund.

### Several items at once

Two words after the list change how a `for` plays its items. `parallel N`
plays up to N items at the same time, which matters when each item waits on
a model or a person; N is a number, or a value of the run (`parallel at_once`). `isolated as lost` lets an item fail alone: the loop
gives what the other items yielded, and `lost` lists the positions and
reasons of those that failed. `trip 5` after it takes five failures in a
row for the loop's, not each item's (a service that is down fails them
all): the loop begins no more items and the run fails.

| Written | The loop stops when |
|---|---|
| `trip 5` | five items in a row failed |
| `trip 5 in all` | five failed, wherever they stand |
| `trip 40%` | that share of the items that ended failed, looked at once five have ended |
| `trip 10% of all` | that share of the whole list failed |
| `trip over 10% of all` | more than that share failed: two of twenty may, and the third stops it |
| `trip 5 or 10% of all` | one of the two came |

The number may be a value of the run, `trip most in all`. The failure has the code `tripped`, so that what
stands around the loop [can tell it from another](ch10-02-kinds.md#the-engines-own-codes).

```leash,fragment
notes = for name in names parallel 4 isolated as lost {
  ...
}
```

`previous` has no meaning in a `parallel` loop, whose items come in no
order, and is refused there. Both are covered with failures in
[Kinds of failure](ch10-02-kinds.md), and in the
[Reference](appendix-01-reference.md#for).

A loop that needs only some of its items stops early with `first`: `for
source in sources parallel 5 first 2` gives the first two that yield, and
stops the rest. [Side by side, and whichever comes
first](ch11-05-side-by-side.md) covers it with `parallel { … }`, for
different steps at once, and `race`, which goes on with the first to end.

### An answer as it is written

An agent takes a few seconds to write an answer, and somebody who listens to it
waits for the last word before hearing the first. `as it comes` begins the
loop while the model is still writing:

*Listing 3-50: each sentence is spoken while the next is written (voice/main.leash)*

```leash
agent helper { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }

api speaker {
  url: "https://speaker.example.com"
  tool speak(text: Text) -> Text  post "/speak"  "Says a text aloud."
}

main(question: Text) -> Int {
  agent: helper
  task answer -> reply: Text {
    goal: "Answer in three short sentences: {question}"
    ensure reply.sentences.len == 3
  }
  spoken = for s in reply.sentences as it comes {
    call speak(text: s) -> said: Text
    yield s
  }
  return spoken.len
}

test "each sentence is spoken" {
  run main(question: "Why is the sky blue?")
  task answer returns "Air scatters light. Blue light is scattered most. So we see blue."
  tool speak returns "ok"
  expect called speak 3 times
  expect result == 3
}
```

The loop stands right after the task. It goes through `.sentences`, `.lines` or
`.paragraphs` of a text, or through a list that is the answer or a field of it:
with `for step in plan.steps as it comes`, work on the first step begins while
the agent is still writing the third.

> **What comes has not been checked.** The `ensure`s read the answer once it is
> whole. If they refuse it, the sentences already spoken stay spoken: those the
> next answer begins with are not said again, and the loop goes on from the first
> one that differs. So the compiler refuses a tool that acts `once` in such a loop,
> and a question to a person. A payment waits for the whole answer.

Everything else is as in any loop, and a test plays the task and then the
loop. A run that dies in the middle and is taken up again says no sentence
twice, if the model writes the same one again.

## `repeat`

`for` goes over a list that is known when the loop starts. Sometimes the
number of rounds is not known: shorten a draft until it is under a hundred
words, pay a balance until nothing is left. That is `repeat`:

*Listing 3-51: a loop that ends when a condition holds (balance/main.leash)*

```leash
main(balance_cents: Int = 10000, monthly_cents: Int = 3000) {
  months = repeat until left <= 0 {
    let left = (previous(left) ?? balance_cents) - monthly_cents
    say "month {round}: {left.max(0).to_money} left"
    yield round
  }
  return "paid off in {months} months"
}
```

```text
month 1: 70.00 left
month 2: 40.00 left
month 3: 10.00 left
month 4: 0.00 left
paid off in 4 months
```

The forms:

```leash,fragment
<name> = repeat up to <N> until <condition> { <steps>  yield <value> }
<name> = repeat until <condition> { <steps>  yield <value> }
```

- The body is played once per **round**. Inside it, `round` is the number
  of the current round, from 1.
- The **condition** after `until` is read at the *end* of each round, so
  the body always plays at least once, and the condition can read the names
  the round made (`left`). The loop ends the first time it holds.
- `previous(left)` carries a value from one round to the next, as it does
  between the items of a `for`.
- The `repeat` gives what its **last** round yielded. Here that is the
  number of the last round.

### `up to N`: a loop with a ceiling

`repeat up to N until` plays at most N rounds. N is a number, or a value of the run: `repeat up to rounds until`,
where `rounds` may be an input. If the condition still does
not hold after the Nth, the workflow fails, and says so:

*Listing 3-52: a loop with at most five rounds (double/main.leash)*

```leash
main(start_cents: Int = 1000) {
  doubled = repeat up to 5 until cents >= 10000 {
    let cents = (previous(cents) ?? start_cents) * 2
    yield cents
  }
  return doubled.to_money
}
```

```bash
leash run double --quiet yes
leash run double start_cents=100 --view lines
```

```text
160.00
#1    1             main             run.started         main  plan 4955190c9f1a…
#2    1             main             workflow.started    
#3    1             main             repeat.round        round 1 of 5: not yet
#4    1             main             repeat.round        round 2 of 5: not yet
#5    1             main             repeat.round        round 3 of 5: not yet
#6    1             main             repeat.round        round 4 of 5: not yet
#7    1             main             repeat.round        round 5 of 5: not yet
#8    1             main             workflow.failed     after 5 round(s), still not: cents >= 10000
#9    1             main             run.failed          after 5 round(s), still not: cents >= 10000
-- failed: after 5 round(s), still not: cents >= 10000
   at main.leash:2, in main/doubled
```

From 10.00, four doublings reach 160.00. From 1.00, five doublings reach
only 32.00, the ceiling is reached, and the run fails with the condition
that did not hold. Each round is an event of the journal.

This is the loop to use around work done by a model: "shorten this draft,
up to three times, until it is under a hundred words". When the body holds a
task, the engine tells the model the condition, the round it is in, and what
the earlier rounds handed in, so each attempt can do better than the last. Where the
condition is no business of the model, an hour, a count, an empty queue, whose turn it is, write `untold`
before the brace: `repeat until left == 0 untold { … }`, and its tasks are told nothing of
the loop. A workflow that the body runs (`run turn(line) -> answer`) is told what a task in its place
would be. Those loops are shown with tasks in
[Best of N, lessons and learning](ch06-04-learning.md) and in the
[Reference](appendix-01-reference.md#repeat).

### `repeat until`: no ceiling of its own, and the limits

A `repeat until` with no `up to` goes on as long as the data says. It is
still not unbounded: the program's **policy** holds it. A loop that only
computes may take up to 1 000 000 rounds; one whose body calls a model, a
tool or a person, up to 1 000. Past that, the run fails, and says which
limit it reached. A program sets its own limit in a `policy` block:

*Listing 3-53: a loop that never ends, held by the policy (forever/main.leash)*

```leash
policy {
  limit rounds 100
}

main(balance_cents: Int = 10000, monthly_cents: Int = 0) {
  months = repeat until left <= 0 {
    let left = (previous(left) ?? balance_cents) - monthly_cents
    yield round
  }
  return "paid off in {months} months"
}
```

```bash
leash run forever --quiet yes
```

```text
-- failed: `repeat until left <= 0` went 100 rounds and still did not hold: that is the policy's `limit rounds` (the default is 1000000; `limit rounds N` in the policy raises it, `limit rounds unlimited` lifts it)
   at main.leash:6, in main/months
```

With nothing paid each month, the balance never reaches zero. Without the
`policy` block the run would fail the same way after a million rounds. The
policy has more limits of this kind (on model turns, on money, on the depth
of recursion you met in [Functions](ch03-03-functions.md#recursion)); the
[Reference](appendix-01-reference.md#policy) lists them.

A `repeat` plays the same steps each time. Where a run goes between steps that differ, and may come back to one of
them from several places (an order that is checked, waits to be paid, is checked again), they stand under names in
[`stages`](ch11-02-waiting.md#going-from-one-state-to-another-stages), and `go to` says which comes next.

## Why there is no `while`

Leash has no `while` loop, and the compiler answers one with the two loops
there are:

*Listing 3-54: a `while` loop (balance/main.leash)*

```leash,fails
main(balance_cents: Int = 10000, monthly_cents: Int = 3000) {
  let left = balance_cents
  while left > 0 {
    say "paying"
  }
  return "ok"
}
```

```text
main.leash:3:3: there is no `while`: `repeat until <condition> { ... }` goes round until it holds, `for x in xs { ... }` goes over a list
       3 |   while left > 0 {
         |   ^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The reason follows from [Values and `let`](ch03-01-values.md#a-name-is-given-once):
a name is given once, so nothing a `while` could test would ever change, and
`while left > 0` would either never run or never stop. The loop that can end
is the one this section showed: `repeat until`, with the changing value
carried by `previous`, and a limit that the policy holds. In pure code, a
function that calls itself does the same ([Recursion](ch03-03-functions.md#recursion)).
Together, `repeat until` and recursion let Leash compute anything that
needs an unknown number of steps, while every run still ends with a reason.

## Summary

This chapter covered the part of Leash that is common to programming
languages, with the choices that make it fit for workflows. A `let` names a
value once, and there is no assignment. Types are checked before the run,
numbers are worked out in decimal, values that may be missing are marked `?`, and choice
types hold a text to a few words. A function is pure and typed at both
ends. Comments are for people, and `///` descriptions for models. `if` and
`match` give values and, when they hold steps, are branches of the plan
recorded in the journal; `match` must cover every value. `for` gives the
list of what its items yield, and `repeat` goes round until a condition
holds, within a ceiling or the policy's limits. There is no `while`.

With these, you can read the computing part of any Leash program. The next
chapter turns to what is particular to Leash, starting with the container
of all the steps you have written so far:
[workflows](ch04-00-workflows.md).
