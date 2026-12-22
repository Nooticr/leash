# Common concepts

This chapter covers the part of Leash that every programming language has:
values and names, types, functions, comments, branches and loops. If you
know another language, most of it will look familiar, and much of the
syntax comes from Rust. What is worth reading closely is where Leash is
*different*, and why.

The differences all come from one fact. In Leash, the code you write around
the models is not where the interesting work happens: the models write, read
and sort, and the program decides the order, checks the results, and keeps a
record. So the computing part of the language is there to do small, exact
things well: write a goal with a value in it, count the words of an answer,
work out a price in cents, pick a branch by a word the model chose, loop over
a list of messages. It is deliberately small, and it is strict:

- **A name is given once.** There is no assignment and no `mut`. A value
  never changes after it is named, so a run played again from its journal
  computes the same values in the same order.
- **Numbers are exact.** There are no floating-point numbers. A number that
  is not whole is worked out in decimal, and an amount of money carries its
  currency.
- **Types are checked before anything runs.** A misspelt field, a number
  compared with a text, a value that may be missing read as if it were there:
  each is refused by the compiler, not discovered halfway through a run that
  has already paid for three model calls.
- **Functions are pure.** An `fn` reads only its inputs and calls no model,
  no tool and no person, so it can be called anywhere, including inside the
  checks of a task.
- **Branches and loops give values.** An `if`, a `match` and a `for` are
  expressions, as in Rust, and a loop's value is the list of what each round
  handed out.
- **Every loop ends.** There is no `while`. A loop runs over a list, or
  until a condition holds with a limit on the number of rounds.

The sections of this chapter:

- [Values and `let`](ch03-01-values.md): naming values, literals, texts with
  values in them, and the operators.
- [Types](ch03-02-types.md): `Text`, `Int`, `Bool`, lists, optional values,
  tuples, records and choice types.
- [Functions](ch03-03-functions.md): `fn`, its inputs and its result, and
  recursion.
- [Comments](ch03-04-comments.md): `//` for people and `///` for the model
  that fills in a type.
- [Control flow](ch03-05-control-flow.md): `if`, `match`, `for`, `repeat`,
  and the limits that keep a loop from running forever.

None of the programs in this chapter asks a model. Every one of them can be
run with `leash run` as it is, on any machine, and most of the outputs shown
are from `leash run --quiet yes`, which prints only what the program says
and then its result.
