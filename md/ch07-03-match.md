# `match` and patterns

A choice or an enum says what a value *can* be. `match` is how a program
does something different for each case. It compares a value against a list
of **patterns**, one per **arm**, and plays the first arm whose pattern
takes the value. It is Rust's `match`, with the same promise: the compiler
refuses a `match` that leaves a case out, so adding a shape to an enum shows
you every place that must now handle it.

`match` comes in two kinds, like `if`. As a **value**, each arm gives a
value, and the `match` is that value. As a **step**, each arm holds steps
of the workflow (a `task`, an `ask`), and is a branch of the plan. This
section starts with values and ends with the desk's decision played as a
step.

## A `match` that gives a value

The desk answers a bug within eight hours, a billing question within four
and any other question within a day. Listing 7-22 says so with a `match`:

*Listing 7-22: a `match` on a choice type (main.leash)*

```leash
type Kind = "billing" | "bug" | "question"

fn hours(kind: Kind, urgent: Bool) -> Int {
  let usual = match kind {
    "billing" => 4
    "bug" => 8
    "question" => 24
  }
  if urgent { usual / 2 } else { usual }
}

main {
  say "{hours("bug", false)} {hours("bug", true)} {hours("question", false)}"
}
```

```text
8 4 24
```

The form:

```leash,fragment
match <value> {
  <pattern> => <value>
  <pattern> if <condition> => <value>
  ...
}
```

- `match` is followed by the value to look at, here `kind`.
- Each arm is a pattern, `=>`, and the value the arm gives. Arms are
  written one a line. On one line, separate them with commas:
  `match kind { "bug" => 8, _ => 24 }`.
- Arms are tried from the top. The first whose pattern takes the value is
  played, and the others are not.
- Every arm gives a value of the same type. A `match` whose arms give an
  `Int` and a `Text` is refused: `the arms of the match give an Int and a
  Text: a value has one type`.

The pattern `"billing"` is a **literal**: it takes the value `"billing"` and
nothing else. Literals are texts, whole numbers (negative too), `true`,
`false` and `none`.

## Every value has an arm

The compiler knows the three words of a `Kind`. Forget one, and the `match`
is refused, with the word it lacks:

*Listing 7-23: a `match` that leaves a word out*

```leash,fails
type Kind = "billing" | "bug" | "question"

main(kind: Kind = "bug") {
  let hours = match kind {
    "billing" => 4
    "bug" => 8
  }
  say "{hours}"
}
```

```text
main.leash:4:15: this `match` on a Kind leaves out "question": give each an arm, or end with `_ => ...` for the rest
       4 |   let hours = match kind {
         |               ^^^^^
1 error(s): nothing was run
```

The compiler knows the end of every finite type: the words of a choice, the
shapes of an enum, the two values of a `Bool`, and that a `T?` may be
`none`. It also knows that some types have no end. An `Int` or a free `Text`
can be anything, so a `match` on one must end with an arm that takes the
rest.

## `_`, names, `|` and guards

Listing 7-24 sorts the size of the queue, and uses the other patterns:

*Listing 7-24: `|`, a name with a guard, and `_` (main.leash)*

```leash
fn size(waiting: Int) -> Text {
  match waiting {
    0 => "empty"
    1 | 2 | 3 => "a few"
    n if n < 20 => "{n} waiting"
    _ => "too many"
  }
}

main {
  say "{size(0)}, {size(2)}, {size(12)}, {size(40)}"
}
```

```text
empty, a few, 12 waiting, too many
```

- **`a | b`** takes what either side takes. `1 | 2 | 3` is one arm for
  three numbers.
- **A name** (`n`) takes any value and gives it that name inside the arm.
- **`if <condition>`** after a pattern is a **guard**: the arm is played only
  when the pattern takes the value *and* the condition holds. Otherwise the
  next arm is tried. The condition may read the names the pattern gave.
- **`_`** takes any value and names nothing. As the last arm, it is "every
  other value".

An arm with a guard never counts as covering anything, since its condition
may be false. Without the last arm, this `match` is refused:

*Listing 7-25: a guard does not cover the rest*

```leash,fails
fn size(waiting: Int) -> Text {
  match waiting {
    0 => "empty"
    n if n < 20 => "a few"
  }
}

main { say "{size(3)}" }
```

```text
main.leash:2:3: this `match` on an Int leaves out every other Int: give each an arm, or end with `_ => ...` for the rest
       2 |   match waiting {
         |   ^^^^^
1 error(s): nothing was run
```

The message points at the line of the `match`.

## Taking an enum apart

A pattern for an enum is a shape's name with a pattern for each of its
parts. This is the only way to read the parts of a shape
([Choices and `enum`](ch07-02-enums.md) showed that `v.amount` is refused).
Listing 7-26 writes one line for the record of each verdict:

*Listing 7-26: patterns of an enum (main.leash)*

```leash
enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
}

fn line(v: Verdict) -> Text {
  match v {
    Answer(reply) => "answered in {reply.words} words"
    Refund(amount, order: none) => "refund of {amount} EUR"
    Refund(amount, order) => "refund of {amount} EUR on order {order}"
    Escalate(to: team) => "sent to {team}"
  }
}

main {
  say line(Answer("We open at nine."))
  say line(Refund(20))
  say line(Refund(20, "A-17"))
  say line(Escalate("engineering", "crash on start"))
}
```

```text
answered in 4 words
refund of 20 EUR
refund of 20 EUR on order A-17
sent to engineering
```

- `Answer(reply)` takes an `Answer` and names its one part `reply`. The
  parts are given in the order the shape declares them, and each is a
  pattern again: a name, `_`, a literal, another shape.
- `Refund(amount, order: none)` gives the part `order` by name, and its
  pattern is the literal `none`: this arm takes a refund with no order.
- `Refund(amount, order)` takes every other refund. The arm above took the
  refunds whose `order` is `none` (and any `amount`), so inside this one
  `order` is a plain `Text`, as it would be inside `if order != none`. An
  arm with an `if` above it would not tell the compiler as much: its
  condition may be false.
- `Escalate(to: team)` names only the part it reads, and calls it `team`.
  The parts not named (`why`) are left alone.

The compiler holds the arms of an enum to its shapes as it holds a choice to
its words. A shape left out is named:

*Listing 7-27: a `match` that leaves a shape out*

```leash,fails
enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
}

fn line(v: Verdict) -> Text {
  match v {
    Answer(reply) => "answered in {reply.words} words"
    Refund(amount, _) => "refund of {amount} EUR"
  }
}

main { say "{line(Answer("hi"))}" }
```

```text
main.leash:8:3: this `match` on a Verdict leaves out `Escalate`: give each an arm, or end with `_ => ...` for the rest
       8 |   match v {
         |   ^^^^^
1 error(s): nothing was run
```

And an arm that can never be played is refused as well, since it is almost
always a mistake in the order of the arms. Here the general `Refund` arm
comes before the one for a refund with no order:

*Listing 7-28: an arm that no value reaches*

```leash,fails
enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
}

fn line(v: Verdict) -> Text {
  match v {
    Answer(_) => "answered"
    Refund(amount, _) => "refund"
    Refund(amount, order: none) => "refund, no order"
    Escalate(to, _) => "sent to {to}"
  }
}

main { say "{line(Answer("hi"))}" }
```

```text
main.leash:11:5: this arm is never reached: what it takes is taken by an arm above it
      11 |     Refund(amount, order: none) => "refund, no order"
         |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

The fix is to put the narrower arm first, as Listing 7-26 does.

A `|` between two shapes is allowed when both sides give the same names,
since the arm reads them whichever side took the value: `Answer(_) |
Escalate(_, _) => "no money"` is fine, and `Answer(r) | Refund(amount, _)`
is refused.

## Optional values and tuples

A `match` takes an optional value apart with `none` and a name for the rest.
Inside the second arm the name has the plain type:

```leash,fragment
fn shown(note: Text?) -> Text = match note { none => "-", s => s.upper }
```

A tuple is matched part by part, and the compiler works out what a set of
arms leaves out, even across parts:

*Listing 7-29: a `match` on a tuple that leaves a case out*

```leash,fails
fn pair(a: Bool, b: Bool) -> Text {
  match (a, b) {
    (true, _) => "first"
    (false, true) => "second"
  }
}

main { say "{pair(true, false)}" }
```

```text
main.leash:2:3: this `match` on a (Bool, Bool) leaves out `(false, false)`: give each an arm, or end with `_ => ...` for the rest
       2 |   match (a, b) {
         |   ^^^^^
1 error(s): nothing was run
```

The same goes for shapes inside shapes: of a tree whose nodes hold trees,
the compiler names the combination left out.

## A `match` as a step

The desk's real decision is not a line of text: a large refund needs the
owner's yes before it is sent, and an escalation should be said to whoever
follows the run. Those are steps of the workflow, and a `match` whose arms
hold steps is a step itself. Listing 7-30 is the desk of
[Choices and `enum`](ch07-02-enums.md), now acting on its verdict:

*Listing 7-30: the desk acts on each verdict (main.leash)*

```leash
use roles { owner, support }

agent desk { provider: local  model: hub::text::qwen_0_5b }

type Kind = "billing" | "bug" | "question"

enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
}

type Sorted { kind: Kind, verdict: Verdict }

main(message: Text) -> Text {
  agent: desk
  access { run: [owner, support]  decide: [owner] }

  sorted: Sorted = task sort {
    goal: "Sort this message to the support desk and decide what to do with it:\n{message}"
    ensure sorted.verdict.is != "Answer" || sorted.kind == "question"   else "only a question is answered"
  }

  outcome = match sorted.verdict {
    Answer(reply) => {
      yield "replied: {reply}"
    }
    Refund(amount, _) if amount > 50 => {
      ask owner -> go: Approval { label: "Grant this refund?"  show: amount }
      yield "refund of {amount} EUR granted"
    }
    Refund(amount, _) => {
      yield "refund of {amount} EUR sent"
    }
    Escalate(to, why) => {
      say "For {to}: {why}"
      yield "handed to {to}"
    }
  }
  return "{sorted.kind}: {outcome}"
}

test "a small refund goes out by itself" {
  run main(message: "Charged twice for order A-17.") as support
  task sort returns { kind: "billing", verdict: Refund(20, order: "A-17") }
  expect done
  expect result == "billing: refund of 20 EUR sent"
}

test "a large refund waits for the owner" {
  run main(message: "Charged twice for the whole year.") as support
  task sort returns { kind: "billing", verdict: Refund(400) }
  answer go with approve
  expect done
  expect result == "billing: refund of 400 EUR granted"
  expect event branch.taken
}

test "the owner says no" {
  run main(message: "Charged twice for the whole year.") as support
  task sort returns { kind: "billing", verdict: Refund(400) }
  answer go with reject
  expect failed
}
```

The form of a `match` step:

```leash,fragment
<name> = match <value> {
  <pattern> => { <steps>  yield <value> }
  ...
}
```

- Each arm's body is a block of steps between braces. What a step makes
  (`go`, here) stays inside its arm.
- `yield` hands a value out of the arm. Every arm yields a value of one type,
  and `outcome =` names it for the steps that follow. A `match` step that
  hands nothing out is written without `<name> =` and without `yield`.
- The last arm has no guard: as a step, it takes whatever the others left.

Every arm is part of the plan before the run begins. `leash plan` shows it:

```bash
leash plan .
```

```text
plan 7f84d4143ad7
1               main                       workflow  
1.1               sort                     task      tools=[] ensure x1
1                 if sorted.verdict is Answer(reply)   
1                 else                       
1                   if sorted.verdict is Refund(amount, _) if amount > 50   
1.2                   go                   ask       owner decides
1                   else                     
1                     if sorted.verdict is Refund(amount, _)   
1                     else                   
1.3                     say                say
```

A `match` step is played as a chain of `if`s, one per arm, each reading the
pattern: `1.2 go` is the `ask` of the second arm, `1.3 say` the `say` of the
last. Arms with no step of their own (`yield` alone) have no line.

Which arm a run took is decided by the value and written to the journal as
`branch.taken`. The tests play three runs: a small refund goes out by
itself, a large one waits for the owner's `approve`, and the owner's
`reject` fails the run.

```bash
leash test .
```

```text
ok    a small refund goes out by itself  (11 events)
ok    a large refund waits for the owner  (13 events)
ok    the owner says no  (13 events)
3 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/sort
      nothing computed reads what `sorted.verdict.order` says: an answer beside the point passes there, and so do a thousand words
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

As a step, a guard on the last arm is refused, with the reason:

*Listing 7-31: a guard on the last arm of a `match` step*

```leash,fails
use roles { owner }
agent desk { provider: local  model: hub::text::qwen_0_5b }
type Kind = "billing" | "bug" | "question"

main(kind: Kind = "bug") {
  agent: desk
  outcome = match kind {
    "billing" => { yield "billing" }
    k if k == "bug" => { yield "bug" }
    _ if true => { yield "other" }
  }
  return outcome
}
```

```text
main.leash:10:7: the last arm of a `match` has no `if`: it takes what the others left
      10 |     _ if true => { yield "other" }
         |       ^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The `ask` in the second arm, and the people who answer it, are the subject
of [People and approvals](ch09-00-people.md). `if` works the same two ways:
`if ... { 4 } else { 8 }` is a value, and an `if` whose branches hold steps
is a branch of the plan ([Control flow](ch03-05-control-flow.md)).

The table of every pattern is in the Reference under
[Patterns](appendix-01-reference.md#patterns), and the rules of the step
under [match](appendix-01-reference.md#match).

The next section, [Generics, traits and methods](ch07-04-traits.md), gives
types behaviour of their own.
