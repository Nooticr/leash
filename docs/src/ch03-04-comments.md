# Comments

A program is read by more people than the one who wrote it, and in Leash
also by models. Comments are notes in the source code, and Leash has two
kinds, one for each audience:

- `//` is a comment **for people**. The compiler ignores it, and no model
  ever sees it.
- `///` is a description **for the model**, written beside a field of a
  type. Every model asked to hand in a value of that type is told it.

This section shows both, and where each belongs.

## Comments for people: `//`

Two slashes start a comment, which runs to the end of the line. It can stand
on a line of its own, or after code on the same line:

*Listing 3-34: comments, and two slashes inside a text (hello/main.leash)*

```leash
main(name: Text = "Ana") {
  // A line for whoever runs it.
  say "Hello, {name} // this is part of the text"   // and this is a comment
  return "ok"   // the result
}
```

```bash
leash run hello --quiet yes
```

```text
Hello, Ana // this is part of the text
ok
```

Inside a text, two slashes are part of the text, as the output shows. That
matters in Leash more than elsewhere: a goal is a text, so `//` written in a
goal is sent to the model with the rest of it.

There is no block comment. Each line of a long comment starts with its own
`//`, and the compiler refuses the `/* ... */` of C and Rust:

*Listing 3-35: a block comment (hello/main.leash)*

```leash,fails
main {
  /* a note for people */
  return "ok"
}
```

```text
main.leash:2:3: there is no `/* ... */`: a comment begins with `//` and ends with its line
       2 |   /* a note for people */
         |   ^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

### What to write in them

The programs `leash new` writes open with a comment that says what the
program does and how to run it:

```leash,fragment
// A Leash program with one agent.
//
//   leash test .    plays the whole loop with scripted answers: no model, no key
//   leash run .     asks the real model
```

That is a good habit. Beyond it, Leash code says *what* it does more plainly
than most languages: the steps are in the order they run, a task's checks
say what "done" means, an `on fail` says who is told. So comments are best
spent on *why*: why the limit is sixty words, why refunds need the owner,
why this check is there and not another. The examples in the repository
(`examples/*/main.leash`) are commented this way, and are worth reading for
it.

## Comments are never sent to a model

It is worth being exact about what a model reads, since that is what decides
the quality of its work. A model doing a task is sent the task's `goal`, the
values the goal names, the agent's and the workflow's `system` text, each
`ensure` described by the words after its `else`, and the shape it must hand
in. It is never sent a `//` comment, wherever it stands, even inside the
task.

So when something must be said to the model, say it in one of those places,
not in a comment beside them:

- a fact about the work goes in the `goal`;
- a fact about a check goes after its `else`: `ensure reply.words <= 60
  else "at most sixty words"`;
- a fact about a *field* of the result goes in a `///` description, which is
  the subject of the rest of this section.

`leash explain` prints exactly what each model is sent, word for word, and
is the way to check ([Hello, agent!](ch01-03-hello-agent.md#what-the-model-is-told)).

## Descriptions for the model: `///`

When a task asks a model for a record, the model is shown the record's
fields and their types. A field's name and type do not always say enough:
is `quantity` a number or a word? Is a price in cents or in euros? Three
slashes before a field, or after it on its line, describe it:

*Listing 3-36: field descriptions, told to the model that fills in the type (order/main.leash)*

```leash
// Reads an order from the text of a customer's email.

agent reader { provider: local  model: hub::text::qwen_0_5b }

type Line {
  item: Text,         /// the product as the customer names it, like "blue mug"
  quantity: Int,      /// how many; 1 when the email does not say
  /// the price of one, in cents, as a whole number: 12.50 is 1250
  unit_cents: Int
}

main(email: Text = "Hello, I would like 3 blue mugs at 12.50 each.") {
  agent: reader
  line: Line = task read {
    goal: "Read the order in this email: {email}"
    ensure line.quantity >= 1                 else "at least one"
    ensure email.contains(line.item)          else "the item as the email writes it"
    ensure line.item.words <= 4               else "the name of the item, not a sentence"
  }
  return "{line.quantity} x {line.item}"
}

test "an order of three mugs" {
  run main()
  task read returns Line { item: "blue mug", quantity: 3, unit_cents: 1250 }
  expect done
  expect result == "3 x blue mug"
}
```

The first two descriptions stand after their field, on the same line; the
third stands on the line before its field. Either way, a `///` comment
belongs to one field. The `//` comment at the top of the file is for people.

Ask `leash explain` what the model reading this email is sent:

```bash
leash explain order
```

The part about the test:

```text
test "an order of three mugs"

main/read  (agent reader, attempt 1)
  sent
    | What you can read:
    | {
    |   "email": "Hello, I would like 3 blue mugs at 12.50 each."
    | }
    | 
    | `line` is accepted only if every one of these holds:
    | - at least one
    | - the item as the email writes it
    | - the name of the item, not a sentence
    | 
    | Your task: Read the order in this email: Hello, I would like 3 blue mugs at 12.50 each.
  to hand in (the shape the model is held to)
    | {"line":{"type":"object","properties":{"item":{"type":"string","description":"the product as the customer names it, like \"blue mug\""},"quantity":{"type":"integer","description":"how many; 1 when the email does not say","minimum":1},"unit_cents":{"type":"integer","description":"the price of one, in cents, as a whole number: 12.50 is 1250"}},"required":["item","quantity","unit_cents"]}}
  the test has the agent answer
    | submit({"line":{"item":"blue mug","quantity":3,"unit_cents":1250}})
```

Each description is in the shape the model is held to, as the
`description` of its field. The comment at the top of the file appears
nowhere. (Notice also that the check `line.quantity >= 1` became a
`"minimum":1` in the shape: where a check can be said in the shape itself,
the engine says it there too.)

A description is written once, on the type, and every task that asks for
that type uses it, so a goal need not explain the fields again. It is the
right place for units (cents, not euros), formats (a date as `YYYY-MM-DD`),
and what to do when the source says nothing (`1 when the email does not
say`). It is not a check: a description asks, and only an `ensure` or the
type itself refuses. Here `unit_cents: Int` refuses `"12.50"` and `12.5`,
and the description tells the model how to avoid the refusal.

`///` is for fields of a `type`, and for the shapes of an `enum` and what
each carries ([Enums](ch07-02-enums.md)). On an input of a workflow it says what is given
there: to an agent that has the workflow as a tool, and beside its box on [a page for
people](ch15-02-serving.md#a-page-for-people-page). Above a declaration it says what that is, on the pages that `leash doc` writes and, of a
workflow, to an agent that has it as a tool. Elsewhere, write `//`. Field descriptions
are covered again, with records, in [Records](ch07-01-records.md).

## On its way out: `Deprecated:`

You want to replace a workflow, and other files, or other people's, still use it. Say so above it, in a sentence that begins `Deprecated:`, with what to use in its place:

*Listing 3-60: a workflow that is to go (main.leash)*

```leash
use roles { member }

/// Books a table.
/// Deprecated: use `reserve`, which takes the hour.
workflow book(guests: Int) -> Text {
  access { run: [member] }
  return "a table for {guests}"
}

/// Reserves a table for an hour.
workflow reserve(guests: Int, hour: Int) -> Text {
  access { run: [member] }
  return "a table for {guests} at {hour}:00"
}

main(guests: Int) -> Text {
  access { run: [member] }
  run book(guests: guests) -> said
  return said
}

test "a table for four" {
  run main(guests: 4) as member
  expect result == "a table for 4"
}

test "a table at eight" {
  run reserve(guests: 2, hour: 20) as member
  expect result == "a table for 2 at 20:00"
}
```

The program works as it did. `leash analyze` names each place that still uses the old one:

```text
$ leash analyze main.leash
warning[deprecated]: workflow `book` is on its way out: use `reserve`, which takes the hour.
  --> main.leash:18:7
    18 |   run book(guests: guests) -> said
       |       ^^^^

0 error(s), 1 warning(s), 0 hint(s)
```

An editor strikes the name through. In a check of every change, `leash analyze --deny warnings` fails while one is left.

The same line works above a workflow, a type, an `fn`, a rule, an agent, a signal, and a set of tools. For one tool, begin its words with it: `"Deprecated: use search_orders"`. The [document of an
endpoint](ch15-02-serving.md) marks its operation `deprecated`, so whoever calls it from outside is told too. A test that plays the old one is left in peace.

## Summary

`//` starts a comment for people, to the end of the line; there is no block
comment, and two slashes inside a text are text. No comment is ever sent to
a model: what a model must know goes in the goal, after an `else`, or in a
`///` description of a field, which every model that fills in that type is
told. A `///` line that begins `Deprecated:` says that something is to go. Next, [Control flow](ch03-05-control-flow.md): branches and loops.
