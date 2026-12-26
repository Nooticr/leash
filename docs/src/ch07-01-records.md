# Records

A record groups values that belong together under one name, each part with
a name and a type of its own. It is Leash's `struct`. You reach for one
whenever several values travel together: the parts of a support ticket, the
fields of an invoice a model reads, the answer of a tool. Giving them one
type means a function can take a ticket rather than five loose texts, and a
model can be asked for a ticket and held to it.

## Declaring and building a record

The support desk of this chapter starts with a ticket: an id, a subject,
and whether it is urgent.

*Listing 7-1: a record, built and read (main.leash)*

```leash
type Ticket { id: Text, subject: Text, urgent: Bool }

main {
  let t = Ticket { id: "T-1", subject: "Charged twice", urgent: true }
  say "{t.id}: {t.subject} ({t.urgent})"
}
```

```bash
leash run . --quiet yes
```

```text
T-1: Charged twice (true)
```

The first line declares the type. Its form:

```leash,fragment
type <Name> { <field>: <type>, <field>: <type>, ... }
```

- `type` starts the declaration, at the top level of a file, outside any
  workflow.
- `<Name>` is the type's name. It begins with a capital letter, as every
  type does (`Text`, `Int`, `Ticket`); functions and fields begin with a
  small one.
- Between the braces, each field is a name, a colon and a type. Fields are
  separated by commas, or by line breaks when the record is written one
  field a line. A field's type can be any type: `Text`, `Int`, `Bool`, a
  `List<...>`, another record, a [choice or an enum](ch07-02-enums.md).

The `let` in `main` builds a value of the type. A value is written as the
type's name followed by each field and its value, in any order. A field is
read with a dot: `t.subject`. The text `"{t.id}: ..."` writes the values in
with braces, as any text does ([Values and `let`](ch03-01-values.md)).

The order of fields in the value does not matter, but every field must be
there. Leave one out and the compiler says which:

*Listing 7-2: a record built with a field missing*

```leash,fails
type Ticket { id: Text, subject: Text, urgent: Bool }

main {
  let t = Ticket { id: "T-1", subject: "Charged twice" }
  say "{t.id}"
}
```

```text
main.leash:4:11: this Ticket is missing: urgent
       4 |   let t = Ticket { id: "T-1", subject: "Charged twice" }
         |           ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

Where the type is known, its name may be left out: a workflow `answer(t: Ticket)`
is begun with `run answer({ id: "T-1", subject: "Charged twice", urgent: true })`.
What stands between the braces is held to the type all the same.

Reading a field the type does not have is refused too, and the compiler
lists the fields the type does have, which catches a misspelling before the
program runs:

*Listing 7-3: reading a field that does not exist*

```leash,fails
type Ticket { id: Text, subject: Text, urgent: Bool }

main {
  let t = Ticket { id: "T-1", subject: "Charged twice", urgent: true }
  say "{t.id}: {t.subject} {t.urgnt}"
}
```

```text
main.leash:5:31: Ticket has no field `urgnt` (it has: id, subject, urgent)
       5 |   say "{t.id}: {t.subject} {t.urgnt}"
         |                               ^^^^^
1 error(s): nothing was run
```

## Values that change: a new record

A value in Leash does not change once it is made, and a name is given once
in a workflow. To have a ticket that is urgent where another was not, you
make a new record from the old one. Two short forms help:

*Listing 7-4: field shorthand, a record made from another, and equality*

```leash
type Ticket { id: Text, subject: Text, urgent: Bool }

fn opened(id: Text, subject: Text) -> Ticket = Ticket { id, subject, urgent: false }

main {
  let first = opened("T-1", "Charged twice")
  let raised = Ticket { ...first, urgent: true }
  say "{first.urgent} {raised.urgent} {raised.subject} {first == raised}"
  say "{raised}"
}
```

```text
false true Charged twice false
{"id":"T-1","subject":"Charged twice","urgent":true}
```

- In `Ticket { id, subject, urgent: false }`, a field written alone takes
  the value of the name it is spelt as: `id` is `id: id`. It reads well in
  an `fn` whose inputs are named like the fields.
- `...first` copies every field of `first`, and the fields written after it
  replace those copied. `raised` is a second ticket; `first` is as it was.
- `==` compares two records field by field. Two values of different types
  are never compared: the compiler refuses it.
- A record written into a text shows as JSON. `.to_json` gives the same,
  laid out on several lines.

The function `opened` is an `fn`, a pure function ([Functions](ch03-03-functions.md)).
A record is how an `fn` hands back several named values at once.

## Fields that may be missing

Not every ticket says who wrote it. A field whose type ends in `?` may be
missing. Its value is then `none`:

```leash,fragment
type Ticket { id: Text, subject: Text, customer: Text? }
```

A field of type `Text?` may be left out when a record is built, and the
record is still whole. What the compiler then refuses is to read the field
as if it were there:

*Listing 7-5: an optional field read as if it were there*

```leash,fails
type Ticket { id: Text, subject: Text, customer: Text? }

main {
  let t = Ticket { id: "T-1", subject: "Charged twice" }
  say "{t.customer.len}"
}
```

```text
main.leash:5:19: `.len` is read of a Text?, which may be none: read it with `?.len`, say what stands for none with `??`, or `match` it and name what is there (`none => ..., it => it.len`)
       5 |   say "{t.customer.len}"
         |                   ^^^^
1 error(s): nothing was run
```

The message names the three ways through. Listing 7-6 uses each of them;
it takes the ticket as an input, so you can give it with or without a
customer from the command line.

*Listing 7-6: `??`, `?.` and `!= none` (main.leash)*

```leash
type Ticket { id: Text, subject: Text, customer: Text? }

main(ticket: Ticket) {
  let who = ticket.customer ?? "a customer"
  let size = ticket.customer?.len ?? 0
  if ticket.customer != none {
    say "{ticket.customer.upper} wrote {ticket.id}"
  }
  say "{ticket.subject}, from {who} ({size} letters)"
}
```

```bash
leash run . --quiet yes ticket='{"id": "T-1", "subject": "Charged twice", "customer": "Ana"}'
leash run . --quiet yes ticket='{"id": "T-2", "subject": "Crash on start"}'
```

```text
ANA wrote T-1
Charged twice, from Ana (3 letters)

Crash on start, from a customer (0 letters)
```

- **`a ?? b`** is `a` when it is there, and `b` when it is none. `b` has
  the plain type, so the result has it too: `who` is a `Text`.
- **`a?.len`** reads `.len` when `a` is there and gives `none` when it is
  not. The result may be none, so it is an `Int?`, and here `?? 0` turns it
  into an `Int`. `?.` works for a field (`ticket?.customer`) and for a
  method (`customer?.upper`).
- **`!= none`** asks. Inside `if ticket.customer != none { ... }` the
  compiler knows the field is there, and reads it as a plain `Text`, so
  `.upper` is allowed. The same holds after `ensure x != none`, after
  `if x == none { fail "..." }`, and to the right of `x != none &&`.

The compiler also refuses the opposite mistake, asking `??` of a value that
is never none, since it is a sign that you misread a type:

*Listing 7-7: `??` on what is never none*

```leash,fails
type Ticket { id: Text, subject: Text, customer: Text? }

main {
  let t = Ticket { id: "T-1", subject: "Charged twice" }
  say "{t.subject ?? "none"}"
}
```

```text
main.leash:5:9: the left of `t.subject ??` is a Text, which is never none: `??` has nothing to stand in for
       5 |   say "{t.subject ?? "none"}"
         |         ^^^^^^^^^^^^
1 error(s): nothing was run
```

An input given as JSON is held to its type at the door. A ticket with no
`subject` is refused before the workflow begins:

```bash
leash run . --quiet yes ticket='{"id": "T-2"}'
```

```text
-- failed: input `ticket`: Ticket has no `subject`
```

The same holds for a record read from a text inside the program:
`Ticket.from_json(text)` gives a `Ticket` or fails the run there (`List<Ticket>.from_json(text)`, a
list of them), and
`Ticket.from_csv(text)` gives a `List<Ticket>`, one per row, matched to the
fields by the column names. Both are in the [Standard library](std/functions.md).

### A field with a default

Most tickets are not urgent, and most callers do not say so. Written
`urgent: Bool?`, the field has three answers, and every line that reads it
has to say what `none` means. A **default** says it once, in the type:

*Listing 7-7b: a ticket whose caller says what is unusual (main.leash)*

```leash
use roles { owner }

type Ticket {
  id: Text
  urgent: Bool = false
  labels: List<Text> = ["new"]
  customer: Text?
}

workflow main(ticket: Ticket) -> Text {
  let ours = Ticket { id: "T-9", urgent: true }
  let all = [ticket, ours].filter(t => t.urgent)
  return "{ticket.id} {ticket.labels.join(",")}, urgent: {all.len}"
}

test "what is not said has its default" {
  run main(ticket: { id: "T-1" }) as owner
  expect result == "T-1 new, urgent: 1"
}
```

```bash
leash run . --as owner --quiet yes --input '{"ticket": {"id": "T-1"}}'
```

```text
T-1 new, urgent: 1
```

`urgent` is a `Bool`, not a `Bool?`: it is always there. The caller left it
out, and so did line 11 with `labels`. The same holds wherever a ticket comes
from: a model's answer, a tool's, a signal, a row of a CSV. A model is told
that it may leave the field out, and what it is then.

It also lets a type grow. Tickets that a [memory](ch12-01-memory.md) or a
[queue](ch12-03-notes.md) kept before the field was there have the default
when they are read.

The default is one value, written in the type. What differs from one ticket
to the next is worked out where the ticket is made:

*Listing 7-7c: a default that is worked out*

```leash,fails
type Ticket { id: Text, opened: Text = now() }

main {
  say Ticket { id: "T-1" }.opened
}
```

```text
main.leash:1:40: the default of `Ticket.opened`: `now(...)` is worked out where a record is made. A default is the same for every record, and written out: `false`, `0`, `"new"`, `[]`
       1 | type Ticket { id: Text, opened: Text = now() }
         |                                        ^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

## What a field is for: `///`

The reason records matter most in Leash is that a model can be asked for
one. A task whose result is a `Ticket` is shown the ticket's shape and is not
done until its answer has that shape. Its model reads a field's name and
type; it does better when it also knows what the field is *for*. A `///`
comment says so:

*Listing 7-8: a model reads a message into a ticket (main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_0_5b }

type Ticket {
  subject: Text,      /// a few words, as a person would title it
  urgent: Bool,       /// true when the customer cannot work until it is fixed
  customer: Text?     /// the customer's name, when the message gives one
}

main(message: Text) -> Text {
  agent: desk
  ticket: Ticket = task read {
    goal: "Read this message to the support desk:\n{message}"
    ensure ticket.subject.words <= 8   else "a subject of at most eight words"
  }
  let who = ticket.customer ?? "a customer"
  return "{ticket.subject}, from {who}"
}

test "a message is read into a ticket" {
  run main(message: "Hello, I am Ana. I was charged twice for May.") as owner
  task read returns { subject: "Charged twice for May", urgent: false, customer: "Ana" }
  expect done
  expect result == "Charged twice for May, from Ana"
}

test "a subject that is too long is handed back" {
  run main(message: "It crashes.") as owner
  task read returns { subject: "The application crashes every single time I open it", urgent: true }
    then returns { subject: "Crash on start", urgent: true }
  expect done
  expect result == "Crash on start, from a customer"
  expect event ensure.failed in read
}
```

A `///` comment stands after its field on the same line, or on the line
above it. It is told to the model, beside the field, in every task that
hands in that type, so the task's goal need not describe the fields again.
A `//` comment is for people and is told to no one.

The tests play the program with no model: `task read returns { ... }` is
what the agent hands in, written as JSON. The second test hands in a subject
of nine words first; the `ensure` refuses it, the task tries again, and the
second answer passes.

```bash
leash test .
```

```text
ok    a message is read into a ticket  (8 events)
ok    a subject that is too long is handed back  (12 events)
2 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/read
      nothing computed reads what `ticket.customer` says: an answer beside the point passes there, and so do a thousand words
      `ticket.subject` would pass as an answer beside the point (I'm sorry, I can't help with that.); its first word alone (Charged); its input `message` given back (It crashes.)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

The second part of the output is `leash test` looking for holes in the
checks; [Tests](ch14-01-tests.md) explains it. What matters here is what
the model is sent. `leash explain` prints it, word for word, as the test
plays it:

```bash
leash explain . --test "a message is read into a ticket"
```

```text
test "a message is read into a ticket"

main/read  (agent desk, attempt 1)
  sent
    | What you can read:
    | {
    |   "message": "Hello, I am Ana. I was charged twice for May."
    | }
    | 
    | `ticket` is accepted only if every one of these holds:
    | - a subject of at most eight words
    | 
    | Your task: Read this message to the support desk:
    | Hello, I am Ana. I was charged twice for May.
  to hand in (the shape the model is held to)
    | {"ticket":{"type":"object","properties":{"subject":{"type":"string","description":"a few words, as a person would title it"},"urgent":{"type":"boolean","description":"true when the customer cannot work until it is fixed"},"customer":{"anyOf":[{"type":"string"},{"type":"null"}],"description":"the customer's name, when the message gives one"}},"required":["subject","urgent"]}}
  the test has the agent answer
    | submit({"ticket":{"subject":"Charged twice for May","urgent":false,"customer":"Ana"}})
```

The record became a JSON Schema. Each `///` is a field's `description`.
`customer`, of type `Text?`, is a string or `null` and is left out of
`required`. An answer that is not of this shape (a field missing, a number
where a `Bool` goes) is refused like an answer that fails an `ensure`, and
the model is told why.

## Tuples: values side by side, with no names

Sometimes a function gives two values and naming a record for them would be
ceremony. A **tuple** is two values or more, each of its own type, in an
order: `(Int, Int)` is two numbers.

*Listing 7-9: a tuple from an `fn`, taken apart (main.leash)*

```leash
type Ticket { id: Text, subject: Text, urgent: Bool }

fn counted(tickets: List<Ticket>) -> (Int, Int) {
  let urgent = tickets.count(t => t.urgent)
  (urgent, tickets.len - urgent)
}

main {
  let tickets = [
    Ticket { id: "T-1", subject: "Charged twice", urgent: false },
    Ticket { id: "T-2", subject: "Crash on start", urgent: true },
    Ticket { id: "T-3", subject: "Opening hours", urgent: false }
  ]
  let (urgent, calm) = counted(tickets)
  let both = counted(tickets)
  say "{urgent} urgent, {calm} calm; again: {both.0} and {both.1}"
  for (i, t) in tickets.enumerate {
    say "{i}. {t.id}"
  }
}
```

```text
1 urgent, 2 calm; again: 1 and 2
1. T-1
2. T-2
3. T-3
```

- `(Int, Int)` is the type; `(urgent, tickets.len - urgent)` is a value of it.
- `let (urgent, calm) = ...` takes the tuple apart into two names. `_` in
  place of a name skips that part.
- `both.0` and `both.1` read a part by its place, counted from 0.
- `for (i, t) in tickets.enumerate` takes each item apart. `.enumerate`
  gives a `List<(Int, Ticket)>`, counted from 1, as lists are.
- A lambda takes a tuple apart the same way: `pairs.map((name, size) => ...)`,
  and so does a `match` arm ([`match` and patterns](ch07-03-match.md)).

Taking a tuple apart into the wrong number of names is refused:

*Listing 7-10: three names for two parts*

```leash,fails
main {
  let (a, b, c) = ("Nord", 40)
  say "{a}"
}
```

```text
main.leash:2:3: `let (a, b, c)` takes 3 parts, and a (Text, Int) has 2
       2 |   let (a, b, c) = ("Nord", 40)
         |   ^^^^^^^^^^^^^
1 error(s): nothing was run
```

A tuple suits what an `fn` gives back and is read at once. What is kept and
passed around is better as a record, whose parts have names. An agent cannot
be kept in a tuple: put it in a record field, where the compiler can follow
it.

## A type that holds itself

A message on the desk may have replies, and each reply is a message. A
record may hold its own type, as long as a value of it can end somewhere:

*Listing 7-11: a thread of messages (main.leash)*

```leash
type Message { from: Text, body: Text, replies: List<Message> }

fn count(m: Message) -> Int = 1 + m.replies.map(r => count(r)).sum

main {
  let thread = Message {
    from: "Ana", body: "Charged twice for May.",
    replies: [
      Message { from: "desk", body: "Which order?", replies: [
        Message { from: "Ana", body: "A-17.", replies: [] }
      ] }
    ]
  }
  say "{count(thread)} messages in the thread"
}
```

```text
3 messages in the thread
```

The thread ends where a list of replies is empty. `count` walks it by
calling itself. A type with no way to end is refused, and the compiler says
how to give it one:

*Listing 7-12: a type that holds itself with no end*

```leash,fails
type Node { name: Text, next: Node }

main { say "x" }
```

```text
main.leash:1:6: type `Node` contains itself with no way to end: every value of it would hold another. To hold itself, let `next` be none (`?`) or a list
       1 | type Node { name: Text, next: Node }
         |      ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A model asked for a type that holds itself is shown its shape two levels
down, and told that the same form goes on; its answer is checked whole,
however deep it goes. [Generics, traits and methods](ch07-04-traits.md)
has an outline of a report built this way.

A record can also take a type as a parameter, as `Page<T>` takes the type of
its items; that too is in [Generics, traits and methods](ch07-04-traits.md).
The exhaustive rules for `type` are in the
[Reference](appendix-01-reference.md#type), and those for optional values
under [Optional values](appendix-01-reference.md#optional-values).

The next section, [Choices and `enum`](ch07-02-enums.md), gives the ticket
a kind: a text that can only be one of a few words.
