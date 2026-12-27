# Hello, world!

The first program asks no model. It takes a name, makes a greeting, says it,
and hands it back. That is enough to see the shape every Leash program has,
and to try, on something small, the commands you will use on every program:
check it, look at its plan, run it, test it, and audit the record the run
left behind.

## Creating a program

A Leash program is a **directory** with a file named `main.leash` in it.
`leash new` writes one to start from. Go to the folder where you keep your
projects and run:

```bash
leash new hello
```

```text
created hello/main.leash
  leash test hello                plays its test: no model, no key, no network
  leash run hello                 runs it
  leash run hello name=Ana        with an input
  leash new <dir> --agent anthropic|local   a program that asks a model
```

`leash new` made the directory `hello` and wrote one file in it. The lines
after the first are commands to try next; we will run each of them in this
section. The last one is for the [next section](ch01-03-hello-agent.md).

The examples of this book are inside `leash` too, so a binary installed alone
can start from any of them. `leash new --list` names each with a line on what
it shows, and `--from` writes one to a new (or empty) folder and says what to
run next:

```bash
leash new --list
leash new tour --from welcome
```

Open `hello/main.leash`:

*Listing 1-1: the program `leash new` writes (hello/main.leash)*

```leash
// A Leash program. `leash run` plays the workflow named `main`.
//
// This one asks no agent: it computes and says. To hand work to a model,
// declare an `agent`, give the workflow tasks, and say what "done" means
// with `ensure` (see SPEC.md).

workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}

test "it greets whoever it is given" {
  run main(name: "Ana")
  expect done
  expect result == "Hello, Ana!"
}
```

## Anatomy of a Leash program

Let's read Listing 1-1 from the top.

```leash,fragment
// A Leash program. `leash run` plays the workflow named `main`.
```

Two slashes start a **comment**, which runs to the end of the line. A
comment is for people. The compiler ignores it, and no model is ever shown
it. [Comments](ch03-04-comments.md) has the details.

```leash,fragment
workflow main(name: Text = "world") -> Text {
```

This line declares a **workflow**, the unit of work in Leash: a list of
steps, played in the order they are written, that ends with a result. Its
parts:

- `workflow` is the keyword that declares one.
- `main` is its name. `leash run` plays the workflow named `main` when you
  do not name another, as a Rust or C program starts at its `main`
  function.
- `(name: Text = "world")` is its list of **inputs**. This one has a single
  input, called `name`, of type `Text`. The `= "world"` part is a default:
  when nobody gives a `name`, it is `"world"`. An input with no default must
  be given.
- `-> Text` is the type of the result the workflow hands back.
- The braces hold the workflow's **steps**.

`main` is used so often that it has a short form: `main(name: Text =
"world") { ... }` is the same workflow with the word `workflow` left out,
and when the arrow is left out too, `main` hands back a `Text`. You will see
both forms in this book. Every other workflow must say its result type.
[Chapter 4](ch04-00-workflows.md) is all about workflows.

```leash,fragment
  let greeting = "Hello, {name}!"
```

The first step. `let` gives a value a name, here `greeting`, for the steps
that come after it. The value is a text, written between double quotes; the
braces inside it, `{name}`, write the value of `name` into the text. With
the default input, `greeting` is `"Hello, world!"`. Names, values and texts
are the subject of [Values and `let`](ch03-01-values.md).

```leash,fragment
  say greeting
```

`say` writes a line for whoever follows the run, and keeps it on record. It
is how a program tells the person watching what it is doing.

```leash,fragment
  return greeting
}
```

`return` ends the workflow and hands back its result, which must be of the
type the first line declared, `Text`. The compiler refuses a step written
after a `return`, since it could never be played.

The last block is a **test**:

```leash,fragment
test "it greets whoever it is given" {
  run main(name: "Ana")
  expect done
  expect result == "Hello, Ana!"
}
```

A test plays a whole run of the program, on the real engine, and checks
how it ended. `run main(name: "Ana")` says which workflow to play and with
what inputs; `expect done` says the run must finish successfully; `expect
result == "Hello, Ana!"` says what it must hand back. A test lives in the
same file as the program it tests. For a program that asks a model, the test
also says what the model answers, which is how a test plays a program with
no model at all; you will see that in the [next section](ch01-03-hello-agent.md).

## Checking a program

Before running anything, ask the compiler what it makes of the program.
`leash check` takes the program's directory (`.` is the directory you are
in):

```bash
cd hello
leash check .
```

```text
ok: 1 workflow(s), 0 agent(s), 1 test(s) in 1 file(s)
```

`leash check` reads every `.leash` file of the program, checks the names and
the types, and builds the plan, but plays nothing. Every other command makes
the same checks first, so a program the compiler refuses is never run.

Let's see a refusal. Misspell the name in the `say` line, as `say greting`,
and check again:

```text
./main.leash:9:7: `greting` is read before anything produces it (did you mean `greeting`?)
       9 |   say greting
         |       ^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The compiler names the file, the line and the column, shows the line with
the mistake marked, and says what is wrong in plain words, with the closest
name it knows. It says every error it finds, in every file, not only the first;
the line before the count names the checks that wait for these to be fixed. A
line that cannot be read at all, a `;` or a bracket left open, holds up every
other check, so those are said first and by themselves. Every
refusal in Leash has that shape. Put the name back before going on.

## Looking at the plan

The compiler turns the program into a **plan**: every step the run may play,
each with an address. `leash plan` prints it:

```bash
leash plan .
```

```text
plan 9ec1a8d2c617
1               main                       workflow  
1.1               say                      say       
```

The first line is the plan's **fingerprint**, a hash of the plan. Then one
line a step: the workflow `main` is at address `1`, and the `say` inside it
is `1.1`, the first step of workflow 1. The `let` is not on the plan: working
out a value is not a step anyone needs to see, though it is checked as
carefully as the rest.

The plan is fixed before anything runs, and the fingerprint is written at
the head of every run. A run that stops halfway and is resumed later refuses
to go on if the program's plan has changed in between. This plan is short;
the plan of a program with tasks, branches and questions to people is how
you see, before spending anything, exactly what the run will do.

## Running a program

Now run it. `leash run` with no program runs the one in the current
directory, and plays `main`:

```bash
leash run
```

In a terminal, `leash run` draws the plan as a tree and ticks each step off
as it is played. When its output goes to a file or a pipe, as here, it
prints one line an event instead, which is easier to show in a book:

```text
#1    1             main             run.started         main  plan 9ec1a8d2c617…
#2    1             main             workflow.started    
#3    1.1           say              said                Hello, world!
#4    1             main             workflow.done       
#5    1             main             run.done            Hello, world!
-- done
"Hello, world!"
```

(`--view lines` asks for this form in a terminal too.) Each line is one
**event** of the run. Reading across: the event's number, the address of the
step it belongs to, the step's name, the kind of event, and what it holds.
The run started (and wrote the plan's fingerprint), the workflow started,
the `say` said its line, the workflow finished, and the run finished with
its result. `-- done` is how the run ended, and the last line is the result,
written as JSON.

A run ends in one of a few states, and `leash run` exits with a status
that says which, so a script can tell them apart: `0` done, `1` failed (or
refused), `2` waiting for a person, `3` cancelled.

### Giving inputs

Inputs are given on the command line as `name=value`, after the program:

```bash
leash run . name=Ana
```

```text
#1    1             main             run.started         main  plan 9ec1a8d2c617…
#2    1             main             workflow.started    
#3    1.1           say              said                Hello, Ana!
#4    1             main             workflow.done       
#5    1             main             run.done            Hello, Ana!
-- done
"Hello, Ana!"
```

The value is read as the type the input declares: `count=3` is a number for
an `Int` input, and a list is written as JSON (`names='["Ana", "Louis"]'`).
A value of the wrong type stops the run before it begins, with the input's
name. A value with spaces needs the shell's quotes: `'name=Ana Lopez'`.
`name=@file.txt` gives the text of a file.

To see only what the program says, and its result, add `--quiet yes`:

```bash
leash run . name=Ana --quiet yes
```

```text
Hello, Ana!
Hello, Ana!
```

The first line is the `say`; the second is the result.

## Testing a program

The program came with a test. `leash test` plays every test of a program:

```bash
leash test .
```

```text
ok    it greets whoever it is given  (5 events)
1 test(s), 0 failed
```

The test played the run with `name: "Ana"`, five events, and every `expect`
held. A test runs on the real engine, so the run it plays is the run
`leash run` would play, event for event.

A test that fails says which `expect` did not hold, and where. Change the
last line of the test to expect `"Hello, Ana."`, with a full stop in place of
the exclamation mark, and run the tests again:

```text
FAIL  it greets whoever it is given
        ./main.leash:16: expected result == "Hello, Ana.": result is "Hello, Ana!"
1 test(s), 1 failed
```

`leash test` then exits with status 1, which is what makes a test useful in
continuous integration: a change that breaks the program fails the build.
Put the `!` back. [Chapter 14](ch14-01-tests.md) covers tests in full.

## The journal

Every run writes its events to a **journal**: a file with one line of JSON
an event, to which lines are only ever added. In a terminal, `leash run`
keeps the journal under `.leash/runs/` in the program's directory and says
where. You can also name the file yourself with `--journal`:

```bash
leash run . name=Ana --journal runs/first.jsonl
```

The run prints the same five events as before, and `runs/first.jsonl` now
holds them. Here is its third line, the `say`, as it is in the file:

```text
{"ts":1797277099418,"plan":"9ec1a8d2c6176393f7e219688901eba651c91b0a54418ba74c6b5b08836e52d5","addr":"1.1","path":"main/say","kind":"said","k":"1.1|said|0|0","data":{"text":"Hello, Ana!","def":3590344173},"prev":"182fe25e2a62f827397e498797ec2a92aafb45b12ec8e6cb371dc38e17ccac7d","h":"43e2bcb11d1611bd530e6a85ddc1bc42b100288fab6a9563ea4f772fb5dd8636"}
```

You will rarely read a journal by hand, but its fields are worth knowing
once. `ts` is the time, in milliseconds. `plan` is the full fingerprint of
the plan the run was played on. `addr` and `path` say which step the event
belongs to, and `kind` what happened. `data` is what the event holds: here,
the text that was said. And `prev` and `h` make the journal a **chain**:
`h` is a hash of this line, and `prev` is the `h` of the line before it.

The journal is what makes a run survive a crash. A run that stops (the
machine restarts, the run waits three days for a person) is picked up by
running the same command with the same `--journal`: the engine walks the
plan again and skips every step the journal already holds.

### Reading a journal back

`leash status` says where a run stands:

```bash
leash status runs/first.jsonl
```

```text
plan 9ec1a8d2c617   run: done   5 event(s)
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ✓ main  done
```

The run is done, it cost nothing (no model was asked), and its one workflow
is done.

### Auditing a run

`leash audit` reads a journal against the program's plan and answers two
questions: was every step of the plan played, and is the journal still as
the run wrote it?

```bash
leash audit . runs/first.jsonl
```

```text
2 of 2 planned step(s) played
no call to a tool that acts
chain: intact, 5 line(s) chained; head c3f53cb249904134cb907e4d65100a716a2f9dacb80c2babe354f9badc8c0ead
head: the head the engine kept beside it (c3f53cb24990) is its last line
```

Both steps of the plan were played. No tool that changes the world (sends a
mail, moves money) was called. And the chain of hashes holds from the first
line to the last, whose hash is the *head*. The engine keeps the head beside
the journal, so a journal cut short later is told; write it down somewhere
else too, and `--head` proves it even if both files were cut.

To see the chain at work, copy the journal, change the result in the last
line of the copy from `Hello, Ana!` to `Hello, Bob!`, and audit the copy
with `--verify`:

```bash
leash audit . runs/edited.jsonl --verify
```

```text
2 of 2 planned step(s) played
no call to a tool that acts
chain: BROKEN at line 5 (event 5, run.done 1): its hash does not match what it says: the line was edited
  the 4 event(s) before it hold; nothing from it on can be trusted
```

The edit is found, and its line named, and `leash audit` exits with status
1, so a script can refuse a journal that was tampered with (`--verify` also
refuses a journal with no chain at all). For a program this small that is a curiosity;
for a program in which a person approved a refund, it is the proof of who
approved it. [Runs and journals](ch15-01-runs.md) covers journals in full.

## Trying a line: `leash repl`

To try an expression before you write it into a program, `leash repl`
works Leash out a line at a time, as `python` or `ghci` do. In the folder of
the program, its declarations are at hand; type a line, and see its value
and its type:

```bash
leash repl
```

```text
leash> let names = ["Ana", "Bob"]
leash> names.map(n => "Hello, {n}!")
["Hello, Ana!", "Hello, Bob!"]  : List<Text>
leash> fn greet(name: Text) -> Text = "Hello, {name}!"
leash> greet("Ana").upper
"HELLO, ANA!"  : Text
leash> greet(3)
error: `name`, given to `greet`, is an Int, where a Text is expected
  | greet(3)
  | ^^^^^
leash> main(name: "Ana")
error: `main` is a workflow, which needs `leash run`: the REPL calls no model, no tool and no person, and works out only what the engine computes itself
```

A `let` names a value for the lines after it; an `fn`, a `type` or an
`enum` is kept, and replaced when you declare it again. Each line goes
through the same compiler as the program, so a mistake is refused with the
same words `leash check` would use, and the session goes on. A workflow
or a task is played by `leash run`: the REPL reaches no model and no tool.
`:type`, `:list`, `:load file.leash`, `:reset` and `:help` are its
commands; `:quit` or Ctrl-D leaves. At a terminal the line can be edited
(arrows, Home/End, Ctrl-A, Ctrl-E, Ctrl-W, Ctrl-U, Ctrl-R to search the
history), Tab completes commands, names of the session and of the program,
and the methods after a `.`, Ctrl-C clears the line without leaving, and
the history is kept in `$LEASH_HOME/repl_history` (`~/.leash/repl_history`).
Piped, it reads its standard input
with no prompt: `printf '1 + 2\n' | leash repl` prints `3  : Int`.

## Summary

A Leash program is a directory with a `main.leash`. Its workflows are steps
played in the order of the text, with typed inputs and a typed result, and
its tests play whole runs. `leash check` says what the compiler refuses,
`leash plan` shows the fixed plan, `leash run` plays it, `leash test` plays
the tests, and every run leaves a chained journal that `leash status` and
`leash audit` read back. Next, hand some work to a model in
[Hello, agent!](ch01-03-hello-agent.md).
