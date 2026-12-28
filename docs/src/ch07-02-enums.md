# Choices and `enum`

A record says that a value has *all* of its fields. Many values in a
workflow are the other way round: they are *one of* a few things. A message
is a billing question, a bug or a question. The desk's decision is to
answer, to refund an amount, or to hand the message to another team with a
reason. Leash has two types for this. A **choice type** is a text that can
only be one of a few words. An **enum** is a value that can only be one of a
few *shapes*, and each shape carries the parts it needs. Both matter more in
Leash than in most languages, because they are how a model's free answer
becomes something a program can act on safely.

## One of a few words

*Listing 7-13: a choice type in a record (main.leash)*

```leash
type Kind = "billing" | "bug" | "question"
type Ticket { id: Text, subject: Text, kind: Kind }

fn hours(kind: Kind) -> Int = if kind == "bug" { 8 } else if kind == "billing" { 4 } else { 24 }

main {
  let t = Ticket { id: "T-2", subject: "Crash on start", kind: "bug" }
  say "{t.id} is a {t.kind.upper}, answered within {hours(t.kind)}h"
}
```

```text
T-2 is a BUG, answered within 8h
```

The form:

```leash,fragment
type <Name> = "<word>" | "<word>" | ...
```

- `type <Name> =`, with an equals sign where a record has a brace, declares
  a choice type.
- The words are texts, written in quotes, separated by `|`. Each word is
  said once.

A `Kind` reads as a text everywhere: `t.kind.upper` is `"BUG"`, and a `Kind`
can be written into a text or compared with one. What it adds is that the
compiler knows the words. A word that is not one of them is refused where
it is written:

*Listing 7-14: a word that is not one of the choices*

```leash,fails
type Kind = "billing" | "bug" | "question"

main(kind: Kind = "bug") {
  if kind == "bugg" { say "x" }
}
```

```text
main.leash:4:6: "bugg" is not a Kind: it is one of "billing", "bug", "question"
       4 |   if kind == "bugg" { say "x" }
         |      ^^^^^^^^^^^^^^
1 error(s): nothing was run
```

Two choice types are two types, even where they share a word: comparing a
`Kind` with another choice type is refused.

### From a text to a choice

A plain `Text` could be anything, so it is not a `Kind`, and the compiler
refuses one where a `Kind` is expected:

*Listing 7-15: a text given where a choice is expected*

```leash,fails
type Kind = "billing" | "bug" | "question"

fn hours(kind: Kind) -> Int = if kind == "bug" { 8 } else { 24 }

main(category: Text = "bug") {
  say "{hours(category)}"
}
```

```text
main.leash:6:9: `kind`, given to `hours`, is a text, where a Kind is expected: a Kind is one of "billing", "bug", "question", and a text could be anything. `let x: Kind = …` holds it to them when the run gets there
       6 |   say "{hours(category)}"
         |         ^^^^^
1 error(s): nothing was run
```

A text becomes a `Kind` at a few doors, each of which checks it: a `let`
that says the type, an input, the answer of a task, an `ask`, or a tool's
answer. At each, a text that is none of the words fails the run there.

*Listing 7-16: a `let` that says the type (main.leash)*

```leash
type Kind = "billing" | "bug" | "question"

fn hours(kind: Kind) -> Int = if kind == "bug" { 8 } else { 24 }

main(category: Text = "bug") {
  let kind: Kind = category
  say "{kind.upper}: {hours(kind)}h"
}
```

```bash
leash run . --quiet yes category=bug
leash run . --quiet yes category=refund
```

```text
BUG: 8h

-- failed: `kind` is not Kind: expected a Kind, one of "billing", "bug", "question", got refund
   at main.leash:6, in main/kind
```

### A model hands in a choice

The most common door is a task. A model asked for a `Kind` is shown the
three words and is held to them:

*Listing 7-17: a task whose result is a choice (main.leash)*

```leash
agent desk { provider: local  model: hub::text::qwen_0_5b }

type Kind = "billing" | "bug" | "question"

main(message: Text) -> Kind {
  agent: desk
  kind: Kind = task sort {
    goal: "Is this message about billing, a bug, or a question? {message}"
    unchecked: ok
  }
  return kind
}

test "a bug is a bug" {
  run main(message: "It crashes on start")
  task sort returns "crash"
    then returns "bug"
  expect done
  expect result == "bug"
  expect event output.rejected in sort
}
```

A task written out needs at least one `ensure`, which says when its result
is ready ([`ensure`](ch06-02-ensure.md)). A result that is a choice
alone has nothing more to check: the type is the check. `unchecked: ok` says
so. Without it the compiler refuses the task, and its message says why
`unchecked: ok` fits here:

```text
main.leash:7:21: task `sort` has no `ensure`: nothing says what "ready" means (its result is choices alone: `unchecked: ok` takes it as it comes)
       7 |   kind: Kind = task sort {
         |                     ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

In the test, the model first answers `"crash"`, which is not a `Kind`. `leash
explain` shows what the model was sent, and what it was told after:

```bash
leash explain . --test "a bug is a bug"
```

```text
test "a bug is a bug"

main/sort  (agent desk, attempt 1)
  sent
    | What you can read:
    | {
    |   "message": "It crashes on start"
    | }
    | 
    | Your task: Is this message about billing, a bug, or a question? It crashes on start
  to hand in (the shape the model is held to)
    | {"kind":{"type":"string","enum":["billing","bug","question"]}}
  the test has the agent answer
    | submit({"kind":"crash"})

main/sort  (agent desk, attempt 1, turn 2)
  then, of what it handed in
    | Not taken yet, for its form alone: `kind` is not a Kind: expected a Kind, one of "billing", "bug", "question", got crash.
    | You handed in (as JSON): "crash"
    | Keep what you have and put this right alone: hand `kind` in again, whole, with `submit`.
  the test has the agent answer
    | submit({"kind":"bug"})
```

The choice type became a JSON Schema `enum`. The wrong word was refused and
said back to the model in the same conversation, and the second word passed.
A wrong form is put right this way once in each attempt; the next one fails
the attempt.

A choice matters for safety too. A model that reads a customer's mail can be
told by the mail what to write. When what it hands in can only be one of the
program's own words, the mail cannot put anything else into the program
through it. [Untrusted text and acting tools](ch08-02-untrusted.md) builds
on this.

## One of a few shapes: `enum`

A `Kind` is a word and nothing more. The desk's *decision* needs more: to
answer, it needs the reply; to refund, an amount and perhaps an order; to
escalate, a team and a reason. A record with every one of those fields, most
of them optional, would let a value say "refund" with no amount, or carry a
reply and an amount at once. An **enum** says exactly which parts go with
which case:

*Listing 7-18: an enum, its values and their shapes (main.leash)*

```leash
enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
  Ignore
}

main(v: Verdict) {
  let a = Refund(20, "A-17")
  let b = Verdict::Refund(amount: 20, order: "A-17")
  say "{v.is}; {a.is}; {a == b}"
  say "{a}"
}
```

The form:

```leash,fragment
enum <Name> {
  <Shape>(<part>: <type>, ...)
  <Shape>
}
```

- `enum <Name>` declares the type. Its shapes follow between braces, one a
  line (or several on a line, separated by spaces).
- A shape's name begins with a capital letter and is unique in the whole
  program, so a shape alone says which enum it belongs to.
- A shape may carry parts, between parentheses, each a name and a type, as
  the fields of a record. A part of type `T?` may be left out. A shape may
  carry nothing (`Ignore`).

A value is the shape's name with its parts, given in order (`Refund(20,
"A-17")`) or by name (`Refund(amount: 20, order: "A-17")`). Writing the
enum's name first, `Verdict::Refund(...)`, is the same value; use it where
it reads better. A shape with no parts is its name alone: `Ignore`.

`.is` gives the name of a value's shape, as a text. Everything else a shape
carries is read through a [`match`](ch07-03-match.md), never with a dot:
nothing says that a `Verdict` has an `amount`, since only a `Refund` does.

*Listing 7-19: a part read with a dot*

```leash,fails
enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
}

main {
  let v = Refund(amount: 20)
  say "{v.amount}"
}
```

```text
main.leash:9:11: a Verdict is one of several shapes (Answer, Refund, Escalate): `match` it to read `amount`
       9 |   say "{v.amount}"
         |           ^^^^^^
1 error(s): nothing was run
```

The compiler holds a shape to its parts as it holds a record to its fields.
A shape given a part of the wrong type is refused (`amount`, given to
`Refund`, is a Text, where an Int is expected), and so is an enum built like
a record:

*Listing 7-20: an enum built like a record*

```leash,fails
enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
}

main {
  let v = Verdict { amount: 3 }
  say "x"
}
```

```text
main.leash:7:11: `Verdict` is an enum: a value of it is one of its shapes (Answer, Refund), written `Answer(...)`
       7 |   let v = Verdict { amount: 3 }
         |           ^^^^^^^
1 error(s): nothing was run
```

## The JSON shape of an enum

Outside the program, a value of an enum is a JSON object whose `is` names its
shape, with the shape's parts beside it:

```text
{"is": "Refund", "amount": 20, "order": "A-17"}
```

That is how an input is given, how a model hands one in, how a test writes
one, and how the journal records it. On the command line, a shape that
carries nothing may be given by its name. Listing 7-18, run four times:

```bash
leash run . --quiet yes v=Ignore
leash run . --quiet yes v='{"is": "Refund", "amount": 20}'
leash run . --quiet yes v='{"is": "Answer"}'
leash run . --quiet yes v='{"is": "Refnud", "amount": 20}'
```

```text
Ignore; Refund; true
{"is":"Refund","amount":20,"order":"A-17"}

Refund; Refund; true
{"is":"Refund","amount":20,"order":"A-17"}

-- failed: input `v`: this Answer has no `reply`
-- failed: input `v`: expected a Verdict: an object whose `is` is one of "Answer", "Refund", "Escalate", "Ignore", got {"is":"Refnud","amount":20}
```

`a == b` is `true`: the two ways of writing a `Refund` make one value. An
`Answer` with no `reply`, and a shape the enum does not have, are refused
before the workflow begins.

### A model hands in an enum

Now the desk can ask its model for a decision with the right parts for each
case. The result of the task is a record holding a `Kind` and a `Verdict`:

*Listing 7-21: the desk's agent hands in a verdict (main.leash)*

```leash
use roles { owner }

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
  sorted: Sorted = task sort {
    goal: "Sort this message to the support desk and decide what to do with it:\n{message}"
    ensure sorted.verdict.is != "Answer" || sorted.kind == "question"   else "only a question is answered"
  }
  return "{sorted.kind}: {sorted.verdict.is}"
}

test "a double charge is a refund" {
  run main(message: "I was charged twice for order A-17.") as owner
  task sort returns { kind: "billing", verdict: Refund(20, order: "A-17") }
  expect done
  expect result == "billing: Refund"
}

test "a shape the desk does not have is refused" {
  run main(message: "It crashes on start.") as owner
  task sort returns { kind: "bug", verdict: { is: "Ignore" } }
    then returns { kind: "bug", verdict: { is: "Escalate", to: "engineering", why: "crash on start" } }
  expect done
  expect result == "bug: Escalate"
  expect event output.rejected in sort
}
```

The `ensure` reads `.is` to say that only a question is answered by the desk
itself. A test may write what the agent hands in either way: as Leash
(`Refund(20, order: "A-17")`) or as JSON (`{ is: "Escalate", ... }`).

As with a record's fields ([What a field is for](ch07-01-records.md)), a
`///` before a shape or after it on its line says what the shape means, and
one beside a value a shape carries says what that value holds. The model is
told each, as the `description` of its part of the shape:

```leash,fragment
enum Verdict {
  Answer(reply: Text)          /// the desk answers the question itself
  Refund(
    amount: Int,               /// in euros, as the customer paid
    order: Text?
  )
  Escalate(to: Text, why: Text)
}
```

```bash
leash explain . --test "a shape the desk does not have is refused"
```

```text
test "a shape the desk does not have is refused"

main/sort  (agent desk, attempt 1)
  sent
    | What you can read:
    | {
    |   "message": "It crashes on start."
    | }
    | 
    | `sorted` is accepted only if every one of these holds:
    | - only a question is answered
    | - `sorted.kind` is one of these, written exactly: billing, bug, question
    | 
    | Your task: Sort this message to the support desk and decide what to do with it:
    | It crashes on start.
  to hand in (the shape the model is held to)
    | {"sorted":{"type":"object","properties":{"kind":{"type":"string","enum":["billing","bug","question"]},"verdict":{"anyOf":[{"type":"object","properties":{"is":{"type":"string","enum":["Answer"]},"reply":{"type":"string"}},"required":["is","reply"]},{"type":"object","properties":{"is":{"type":"string","enum":["Refund"]},"amount":{"type":"integer"},"order":{"anyOf":[{"type":"string"},{"type":"null"}]}},"required":["is","amount"]},{"type":"object","properties":{"is":{"type":"string","enum":["Escalate"]},"to":{"type":"string"},"why":{"type":"string"}},"required":["is","to","why"]}]}},"required":["kind","verdict"]}}
  the test has the agent answer
    | submit({"sorted":{"kind":"bug","verdict":{"is":"Ignore"}}})

main/sort  (agent desk, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: `sorted` is not a Sorted: Sorted.verdict: expected a Verdict: an object whose `is` is one of "Answer", "Refund", "Escalate", got {"is":"Ignore"}
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"sorted":{"kind":"bug","verdict":{"is":"Escalate","to":"engineering","why":"crash on start"}}})
```

The verdict is shown to the model as `anyOf` three objects, each with its
`is` fixed to one shape's name and its own parts `required`. An answer with
a shape the enum does not have is refused and said back, as a wrong word of
a choice is. The engine checks the whole value; the model never gets a
verdict past the program that the program cannot read.

The program still has to *do* something different for each shape: reply,
refund or hand over. That is the work of `match`, in the next section,
[`match` and patterns](ch07-03-match.md).

An enum can also take types, as `enum Result<T, E> { Ok(value: T)  Err(error: E) }`
does, and can hold itself, as a tree does. Both are in
[Generics, traits and methods](ch07-04-traits.md). The full rules are in the
Reference under [Choice types](appendix-01-reference.md#choice-types) and
[enum](appendix-01-reference.md#enum).

### Leaving a shape out: `without`

An agent that chooses its next move does not have every move every time. On the last round
it may not search again; a desk does not hand a customer over to itself. `without` leaves
those out of what the agent may hand in:

*Listing 7-40: no third handover (main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen3_4b }

type Team = "front" | "refunds" | "repairs"
enum Move { Reply(text: Text)  Handoff(to: Team, why: Text) }

main(message: Text, hops: Int = 0) -> Text {
  agent: desk
  on fail { retry 1  notify owner "A customer waits"  abort }
  move: Move = task act {
    goal:    "Answer the customer, or hand them to the team that can:\n{message}"
    without: [Handoff when hops >= 2]
    ensure move.to_json.len <= 600 else "keep it short"
  }
  return match move { Reply(text) => text  Handoff(to, why) => "to {to}: {why}" }
}

test "after two handovers, somebody answers" {
  run main(message: "The glaze is chipped.", hops: 2) as owner
  task act returns Handoff(to: "repairs", why: "a chip")
    then returns Reply(text: "Send us a photo and we will mend it.")
  expect result == "Send us a photo and we will mend it."
  expect told act "`move` may not be `Handoff` here: it is `Reply`"
}
```

The model is given a shape with `Reply` alone and is not told of the other. That is cheaper
than an `ensure`, which would refuse a handover after it was written. A form with no `when` is
left out every time, and a choice is named in quotes: `without: ["front"]`.
