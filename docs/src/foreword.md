# Foreword

A language model can now write a good letter, sort a pile of messages, read
an invoice and fill in a form. What it cannot do on its own is be trusted
with a process: a list of steps that must all happen, in order, with the
right person asked at the right moment, and a record afterwards that shows
it all happened.

The usual way to get there is to write the process into a prompt. "First
read the message. Then decide whether it is a refund. If it is, ask the
owner. Never promise money." The model reads the list, and then it holds
the list. It skips a step when it is in a hurry, stops early when it thinks
it has done enough, and says "done" when it is not. A longer prompt does
not change that, because the model is still the one deciding what comes
next and whether the work is finished.

Leash starts from the other end. The process is a program. The compiler
reads it and turns it into a plan in which every step has an address, and
the engine walks that plan one step at a time. When a step is work for a
model, the model does that work and nothing else: it cannot choose the next
step, drop one, or declare itself finished. A step is finished when the
checks written beside it pass, and the engine, not the model, runs those
checks. When the work needs a person, the program asks one by name and
waits, for days if it must, without holding anything in memory. Every event
of the run goes into a journal, and that journal can be read back against
the plan later to prove that every step was played.

None of this makes the model cleverer. A model that cannot meet a check
still fails. What changes is that the failure is loud: the program says who
is told, the run stops with a reason, and nobody mistakes it for success.

The language itself is small on purpose. It has values, types, functions,
branches and loops, as any language does, and you will recognise most of
them if you have written Rust, TypeScript or Python. On top of those it has
a handful of words for the things a process of this kind needs: `agent`,
`task`, `ensure`, `ask`, `on fail`, `test`. This book explains each of them:
what it is for first, then how it works in detail, with programs you can
run.

You do not need a model, a key or a network connection to follow most of
the book. The compiler, the tests and the journal all work without one, and
every output printed in these pages comes from a real run of the program
beside it.

Welcome to Leash.
