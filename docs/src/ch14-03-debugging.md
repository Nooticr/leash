# Debugging

A test tells you *that* a run went wrong; a debugger shows you *where*. When
a test fails, or passes for a reason you do not trust, you want to stop the
run at a step, look at what it holds, and go on one step at a time. `leash
dap` does that. It is a step debugger that speaks the Debug Adapter
Protocol, the one VS Code and other editors speak to the debuggers of other
languages, so a Leash run is stepped through the way a Rust or a Python
program is.

What is debugged is a real run of the engine: the same plan, the same
`ensure` checks, the same journal. The engine tells the debugger of each step
before it plays it, and of each event as it writes it; the debugger holds the
run where you asked it to stop.

## A test, step by step

The welcome example drafts a note, checks it, and asks the owner before it
is sent. Its test hands in a first draft that is too long, then a good one.

*Listing 14-10: the program debugged in this section (welcome/main.leash)*

```leash
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

use roles { owner }

workflow welcome(name: Text, company: Text) -> Text {
  agent: writer
  on fail {
    retry 2
    ask owner "The note is not getting there" { retry | provide | abort }
  }

  note: Text = task draft {
    goal: "A two-sentence welcome note for {name}, who just joined {company}"
    ensure note.contains(name)   else "the note names the person"
    ensure note.words >= 8       else "two sentences, not a name"
    ensure note.words <= 40      else "at most forty words"
  }

  ask owner -> ok: Approval { label: "Send this note?" show: note }

  ensure note.exists
  return note
}

test "a note that is too long is refused, then accepted" {
  run welcome(name: "Ana", company: "Atelier Nord") as owner
  task draft
    returns "Welcome Ana, we are so very glad, and so on, and so on, for far more than forty words, because this first draft does not know when to stop and keeps going well past the point where anyone would still be reading it at all."
    then returns "Welcome, Ana. Atelier Nord is glad you are here."
  answer ok with approve
  expect done
  expect result.contains("Ana")
}
```

In VS Code, with the *Leashlang* extension ([Setting up an
editor](ch01-04-editors.md)), each `test "..." {` line has *Debug this
test* written above it. Put a breakpoint on the `ask` line (a click in the
margin), then click *Debug this test*. The test is played with its script,
as `leash test` plays it: no model is asked and no key is needed.

The run stops on the `ask`. The *Call Stack* shows where it is: the step
`ask owner -> ok`, inside `workflow welcome`, each at its line. *Variables*
shows what is in reach there: under *Locals*, the inputs `name` and
`company` and the `note` the task handed in; under *Run*, what the run reads
beside them (`today`, `started`, the notes and figures of the program). A
record or a list opens like a folder. The *Debug Console* prints the run's
events as they are written, the same lines `leash run` prints:

```text
#3    1.1           draft            task.started        attempt 1  agent writer
#4    1.1           draft            turn.asked          turn 0 of writer (claude-haiku-5-5)
#5    1.1           draft            agent.turn          turn 0 -> submit
#6    1.1           draft            ensure.passed       note.contains(name)
#7    1.1           draft            ensure.passed       note.words >= 8
#8    1.1           draft            ensure.failed       note.words <= 40
#9    1.1           draft            task.attempt_failed output: ensure failed: note.words <= 40 (note.words is 45): at most forty words
#10   1.1           draft            task.started        attempt 2  agent writer
```

Any expression of the language can be typed in the console, and is read
where the run stands, as [`leash repl`](appendix-04-cli.md) reads one:
`note.words` answers `9`. Nothing outside is reached: an expression that
would call a tool or a model is refused.

A breakpoint is put on a step. One on a line with no step of its own (a
blank line, the `on fail` of a workflow) stops at the next step after it,
and the margin shows where. One on a line no workflow holds (an `agent`, a
`test`) is not set, and says why. A breakpoint can have a condition, an
expression read where the step stands: `note.words > 30` stops only on a
note that long.

## Going on

From a stop, the debugger's buttons move the run:

- **Continue** runs to the next breakpoint, or to the end.
- **Step Over** stops at the next step at the same depth: over a `task`,
  over a whole `if` or `for`, over a workflow a `run` plays.
- **Step Into** stops at the next step, whatever its depth: inside the
  block of an `if`, a `match` arm, an item of a `for`, a round of a
  `repeat`, a branch of a `parallel`, or the first step of the workflow a
  `run` plays. The stack then has a level more: `for lead [2]` for the item,
  `workflow polish` for the workflow.
- **Step Out** stops at the next step above: after the block, or back in
  the workflow that ran this one.
- **Pause** stops at the next step.

Steps played side by side (`parallel`, `for ... parallel`) are shown as one
thread: a branch that reaches a stop while another is stopped waits its
turn.

The *Breakpoints* view has two more boxes. With *ensure failed* ticked, the
run stops where an `ensure` does not hold, as other debuggers stop on an
exception, and says which check and why. With *task failed*, it stops where
an attempt of a task fails, whatever failed it. In the test above, *ensure
failed* stops on the first draft, at the `task draft` line, with `ensure
failed: note.words <= 40`; continue, and the second draft passes.

## A run

A test is the safe way to debug: it is played the same every time. To step
through a run on the real models, add a configuration to `.vscode/launch.json`
(*Run > Add Configuration...*, then *Leash: Debug a run*):

```json
{
  "version": "0.2.0",
  "configurations": [
    {
      "type": "leash",
      "request": "launch",
      "name": "Leash: Debug a run",
      "program": "${workspaceFolder}/welcome",
      "workflow": "welcome",
      "inputs": { "name": "Ana", "company": "Atelier Nord" },
      "as": "owner",
      "stopOnEntry": true
    }
  ]
}
```

`program` is the program's folder or its `main.leash`; `workflow`, `inputs`
and `as` are what [`leash run`](ch15-01-runs.md) takes; `stopOnEntry` stops
at the first step. The run is written to a journal, a new file under the
program's `runs/` unless `journal` names one: a journal already begun goes
on where it stood, and *Leash: Show Run* draws it. *Leash: Debug a test*
writes the same with `test` in place of the run's fields.

The run reaches its models, and needs their keys, as `leash run` does. Where
it asks a person, it stops, and the stop says who is asked what: `waiting
for owner: Send this note?`. Answer in the debug console:

```text
answer approve
recorded: owner answered `approve` to 1.2. Continue, and the run goes on.
```

`answer reject`, and `answer` followed by a value (for an `ask ... -> Text`,
or a `provide`), work the same way. The answer is recorded in the journal as
[`leash answer`](ch09-01-ask.md) records it, by the role that started the
run. Continue, and the run is played again from its journal: the steps it
already played are walked past without stopping, and it goes on from the
question.

Stopping the debugger ends it. A run on a journal stays where it stood, and
`leash run --journal` goes on with it.

## In other editors

`leash dap` reads the protocol's messages on its standard input and writes
them on its standard output, so any editor that speaks the Debug Adapter
Protocol (Neovim's `nvim-dap`, for one) can start it with the launch
arguments above. Only VS Code's extension is tested with it.

## Summary

`leash dap` plays a test with its script, or a run on its models, and stops
where you ask: at a breakpoint on a step, at the next step in or out of a
block or a workflow, where an `ensure` or an attempt fails, and where a run
asks a person. Where it stops, you see the stack of workflows and blocks,
the values in reach, the run's events, and you can read any expression. The
next chapter, [Running](ch15-00-running.md), puts the program to work.
