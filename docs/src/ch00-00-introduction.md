# Introduction

Welcome to *The Leash Programming Language*, the book that teaches Leash
from the first program to a program deployed on several machines.

Leash is a programming language for **agent workflows**: work in which
language models do the writing, reading and sorting, but a program decides
the order of the steps, checks every result, asks people when a person must
decide, and proves afterwards what happened. This introduction says what
that means in practice, who the book is for, how it is organised, and how to
read the program listings in it.

## What Leash is for

Picture a support desk. Messages come in. Each one must be sorted: is it a
question or a request for a refund? Questions get a short answer, written by
a model. Refunds cost money, so the owner of the shop says yes or no before
anything is promised. If the model keeps writing answers that are too long,
somebody must hear about it, rather than the message being dropped. And a
month later, when a customer says "you promised me a refund", you want to
open a file and see who approved it and when.

There are four jobs in that description, and Leash gives each one to the
part of the system that can be trusted with it:

- **The model does the work inside a step.** It writes the answer, or says
  whether a message is a refund. In Leash that is a `task`, done by an
  `agent`.
- **The program decides the order.** The steps are written in a file, and
  the compiler turns the file into a fixed *plan* before anything runs. The
  engine walks that plan from top to bottom. The model never chooses what
  comes next, and it cannot skip a step.
- **The program checks the result.** Beside each task you write `ensure`
  lines that say what "done" means: at most sixty words, names the
  customer, is one of these two words. The engine checks them. A result
  that fails a check is refused, the model is told why, and it tries again.
- **People decide what people must decide.** An `ask` puts a question to a
  person of a named role and waits for the answer, for minutes or for days.
  When a task fails for good, an `on fail` block says who is told.

And one more job runs under all four: **the engine keeps a journal**. Every
event of a run (a step started, a check passed, a question answered) is
written to an append-only file, each line chained to the one before it.
`leash audit` reads a journal against the plan and says whether every step
was played and whether any line was edited afterwards.

Here is the support desk, whole. You do not need to understand it yet;
[Chapter 2](ch02-00-support-desk.md) builds it one line at a time.

*Listing 0-1: a support desk that sorts a message, answers questions, and
asks the owner before a refund (main.leash)*

```leash
agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

use roles { owner }

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk
  on fail {
    retry 2
    notify owner "A message could not be answered"
    abort
  }

  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }

  reply = if kind == "refund" {
    ask owner -> ok: Approval {
      label: "Refund this customer?"
      show:  message
    }
    yield "Your refund is on its way."
  } else {
    let answer = task "A short, friendly answer to: {message}" {
      ensure answer.words >= 5    else "a sentence, not a word"
      ensure answer.words <= 60   else "at most sixty words"
    }
    yield answer
  }

  return reply
}
```

Read it from the top and you have read the run: an agent, the people who
exist, a type with two words in it, then the workflow, step by step. The
order of the text is the order of the run.

### What Leash is not for

Leash is not a library for calling a model from your application, and it is
not a framework in which a model plans its own steps and calls tools until
it decides it is finished. If you want the model to hold the plan, Leash
will feel strict, because the whole point of the language is that the model
does not hold it.

Leash is also not a general-purpose language for writing services. Its
values and functions are deliberately small: enough to compute a price, sort
a list or shape a text, never enough to need a debugger. Heavy computing
belongs in a tool, which a Leash program calls ([Chapter 8](ch08-00-tools.md)).

## Who this book is for

This book is for programmers. It assumes you have written programs in some
language, that you know what a variable, a function and a loop are, and that
you can use a terminal. It does not assume you know Rust, though Leash
borrows much of its syntax from Rust and readers who know Rust will feel at
home: `let`, `fn`, `match`, `enum`, `impl`, `trait`, `Option`-like `T?`.

It does not assume you have built anything with language models. Where the
book needs an idea from that world (a *provider*, a *system prompt*, a *tool
call*) it says what the idea is the first time it uses it.

It is also for people who will *read* Leash programs more than write them:
the owner who approves the refunds, the auditor who reads a journal. Leash
is written to be read top to bottom by someone who did not write it, and the
early chapters are enough to read most programs.

## How this book is organised

The book is in four parts, and it is meant to be read in order the first
time. Each chapter opens by saying what its subject is *for*, then builds
one example step by step, and ends with a summary.

**Getting started.** [Chapter 1](ch01-00-getting-started.md) installs
Leash, writes a program that asks no model ("Hello, world!") and one that
asks a model to write a note ("Hello, agent!"). [Chapter 2](ch02-00-support-desk.md)
is a tutorial: it builds the support desk of Listing 0-1 from nothing,
touching most of the language once, with a link to the chapter that explains
each part fully. If you learn best by doing, read Chapter 2 first; if you
prefer every detail before you start, skip to Chapter 3 and come back.

**The language.** [Chapter 3](ch03-00-common-concepts.md) covers what Leash
shares with every programming language: values, types, functions, comments,
branches and loops. Chapters 4 to 13 cover what is particular to Leash, one
idea each: [workflows](ch04-00-workflows.md) and their plans,
[agents and models](ch05-00-agents.md), [tasks and `ensure`](ch06-00-tasks.md),
[custom types](ch07-00-custom-types.md), [tools](ch08-00-tools.md),
[people and approvals](ch09-00-people.md), [failures](ch10-00-failures.md),
[teams, signals and waiting](ch11-00-teams.md),
[what outlives a run](ch12-00-outlive.md) (with the
[locks](ch12-04-locks.md) that keep many runs from meeting), and
[modules and workspaces](ch13-00-modules.md).

**Shipping.** [Chapter 14](ch14-00-testing.md) is about tests, which play a
whole run with scripted answers and no model, and evals, which measure real
models. [Chapter 15](ch15-00-running.md) is about runs, journals, the HTTP
server and versions; [Chapter 16](ch16-00-deploying.md) about containers,
several machines and models on your own hardware.

**Library and appendices.** The [standard library](std/index.md) has a page
for each built-in type, with every method. The appendices hold the
[reference](appendix-01-reference.md) (every construct, with a checked
example), the [keywords](appendix-02-keywords.md), the
[operators](appendix-03-operators.md), the
[command line](appendix-04-cli.md), [what the engine guarantees](appendix-05-guarantees.md),
and [what it does not do yet](appendix-06-status.md). The book explains; the
appendices list. When you want every method of `Text`, go to the library;
when you want to know why `Text` has the methods it has, stay in the book.

## How to read the listings

Most code in this book is a **whole program**: a file you can save as
`main.leash` in a directory of its own and give to `leash check`, `leash
test` or `leash run`. Each one has a number and a name in an italic line
above it, such as *Listing 0-1* above, and the file name in brackets.

Every listing is checked against the compiler each time the book is built,
so a listing that the text says compiles does compile, and a listing that
the text says is refused is refused, with the message printed below it. In
the Markdown source of the book these are told apart by the fence of the
code block, and you will see the same three kinds in the text:

| In the source | What it is | What the text does with it |
|---|---|---|
| ` ```leash ` | a whole program that compiles | you can copy it and run it |
| ` ```leash,fails ` | a whole program the compiler refuses, on purpose | the block after it holds the refusal, exactly as `leash check` prints it |
| ` ```leash,fragment ` | a part of a program, or the general *form* of a construct | shown for its shape; it is not a program on its own |

A refused program is always introduced as one ("the compiler refuses
this"), and is followed by the message, so that you learn what the message
looks like before you meet it in your own work. For example, a task must say
what "done" means, and this one does not:

*Listing 0-2: a task with nothing that says when it is done (main.leash)*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  task draft -> note: Text {
    goal: "A welcome note for {name}"
  }
  return note
}
```

```text
main.leash:5:8: task `draft` has no `ensure`: nothing says what "ready" means
       5 |   task draft -> note: Text {
         |        ^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A **form** is a fragment that shows the shape of a construct, with the parts
you fill in written between angle brackets. A part in square brackets may be
left out, and `...` means "more of the same":

```leash,fragment
let <name> [: <type>] = <value>
```

Commands you type are in blocks marked as shell commands, and their output
is in plain text blocks. Every output in this book was copied from a real
run of the program beside it, with no model unless the text says otherwise:
when a run needs a model's answers, the book uses a `test`, which scripts
those answers, and shows what `leash test` printed.

## Conventions and versions

This book describes the Leash it is published with: `leash --version` says which you have,
and the [changelog](https://github.com/nooticr/leash/blob/main/CHANGELOG.md) what each version added. The command is `leash`, the source files end
in `.leash`, and a program is a directory with a `main.leash` in it. Where
the text says "the compiler", it means `leash check` and the checks every
other command makes before it runs anything; where it says "the engine", it
means what plays a run.

The language has a full specification, [SPEC.md](https://github.com/nooticr/leash/blob/main/SPEC.md),
in the repository. The book is shorter and explains more; the specification
is complete and states every rule. When the two seem to disagree, the
compiler is right, and an issue on the repository is welcome.

## Source code

The book, the compiler and every example program are in the same
repository, [github.com/nooticr/leash](https://github.com/nooticr/leash).
The book's source is in `docs/src/`; the examples it refers to are in
`examples/`.

Let's start by [getting Leash installed](ch01-00-getting-started.md).
