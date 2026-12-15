# Custom types

A model answers in words. A program needs more than words: it needs to know
that a support message is a *bug*, that the customer is *Ana*, that the
refund is *20 euros on order A-17*, and that each of those parts is really
there and of the right kind before it acts on any of them. A custom type is
how a program says what shape a value has. Once it is said, the compiler
holds every line of the program to it, and the engine holds every model to
it: a task whose result is a `Ticket` is not done until its model hands in
something that *is* a `Ticket`.

This chapter is about writing those shapes. It follows the order of the
Rust book's chapters on structs and enums, and borrows most of what it
shows from Rust, adapted to a language whose values are often written by a
model:

- a **record** (`type Ticket { ... }`) groups named fields, each with its
  type. Some fields may be missing (`Text?`), and each can carry a
  description the model reads;
- a **choice type** (`type Kind = "billing" | "bug" | "question"`) is a text
  that can only be one of a few words, and an **enum** is a value that can
  be one of a few *shapes*, each carrying its own parts;
- **`match`** takes such a value apart, one arm per case, and the compiler
  refuses a `match` that forgets a case;
- **methods, traits and generics** give types behaviour of their own and let
  one function serve several types; a **`rule`** gives a condition a name.

The running example is a support desk that sorts the messages it receives.
It starts as a record with three fields and ends as the desk in
[`examples/triage`](https://github.com/nooticr/leash/blob/main/examples/triage/main.leash),
whose agent hands in a verdict the program then acts on. The last section
uses [`examples/outline`](https://github.com/nooticr/leash/blob/main/examples/outline/main.leash),
the outline of a report, which holds itself to any depth.

Every type in this chapter is checked before anything runs. There is no
value at run time whose type the compiler did not know, except what comes
from outside (an input, a model's answer, a tool's answer), and that is held
to its type at the moment it comes in.

The sections:

- [Records](ch07-01-records.md): `type`, fields, optional fields, field
  descriptions, tuples, types that hold themselves.
- [Choices and `enum`](ch07-02-enums.md): one of a few words, one of a few
  shapes, and what a model is shown of each.
- [`match` and patterns](ch07-03-match.md): taking a value apart, guards,
  `_`, and what the compiler says when a case is left out.
- [Generics, traits and methods](ch07-04-traits.md): `impl`, `trait`, types
  that take types, and `rule`.
- Summary, at the end of the last section.
