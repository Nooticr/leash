# What outlives a run

A run is a closed thing. It begins with its inputs, plays its plan, writes its
journal and ends. That is what makes it checkable: everything it did is on
record, and played again it does the same. But an assistant that starts from
nothing at every ticket is a poor assistant. It asks a returning customer
which language they speak, forgets what was said two messages ago in the
same conversation, cannot quote the shop's refund policy, and loses track of
the store it promised to repair tomorrow.

The application's own data (its customers, orders and settings) stays in the
application's database, and a program reads it through tools ([Tools](ch08-00-tools.md)).
What this chapter covers is different: what a *program* keeps for itself from
one run to the next. Leash has a construct for each kind, and each follows the
same three rules. What is kept is **typed**, so a later run cannot read
something it does not expect. Every read and write is **on the journal**,
with a version, so a run played again reads what it read the first time, not
what is there today. And **two runs at once cannot overwrite each other**
without one of them hearing of it.

The constructs, by what they hold:

| Construct | Holds | Belongs to |
|---|---|---|
| `memory` | one record per subject: a customer, an order | the program, read and written by tasks |
| `session` | the last turns of one conversation | the program, read and written by tasks |
| `knowledge` | text the program answers from: policies, a handbook | the program's files, or a tool |
| `notes` | what a workflow knows of its own past runs | one workflow |
| `queue` | work not yet done, carried to a later run | the program |
| `reuse:` | a task's result, for a run that would ask the same again | the task |
| `lock` | what one run does at a time, and who does it now | the program |

This chapter has four sections:

- [Memory and sessions](ch12-01-memory.md): what a support desk remembers of
  each customer and each conversation, read before the model is asked and
  written only after every check has passed; and how a customer is
  forgotten on request.
- [Knowledge](ch12-02-knowledge.md): passages of the program's own files,
  found by BM25 before the model is asked, pinned by `knowledge.lock`, and
  cited by id so that a check can hold the answer to what it was given.
- [Notes and carried work](ch12-03-notes.md): what a workflow notes for its
  next run, and a durable queue of work that a later run picks up.
- [Locks and unique ids](ch12-04-locks.md): how runs played at once keep from
  doing the same thing together, and how each names what it makes.

The first two sections follow
[`examples/memory`](https://github.com/nooticr/leash/tree/main/examples/memory/),
a support desk that uses all three of memory, session and knowledge in one
task.
