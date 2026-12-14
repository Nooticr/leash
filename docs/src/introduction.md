# Introduction

An agent that is given a list of steps will skip one, stop early, or say "done"
when it is not. A longer prompt does not fix that: the model is still the one
holding the list.

In Leash the list is the program. The compiler turns it into a fixed plan, the
engine walks that plan one step at a time, and a task is finished only when the
checks written beside it pass. The agent does the work inside a step. It cannot
choose the next step, drop one, or declare itself done.

```
// 1. The model: fetched once, then read from a cache on this machine.
let model = await hub::text::qwen_0_5b

// 2. The agent that runs it. The engine starts the model's server, and
//    stops it when the run is over. An agent takes inputs, as a workflow
//    does, and says itself what happens when its work fails.
agent here(company: Text) {
  provider: local
  model: model
  system: "You write for {company}: short, warm, and never more than asked."
  on fail {
    retry 2
    notify owner "The note for {company} did not get there"
    abort
  }
}

// 3. A tool and a task. The task says what "done" means; the engine refuses
//    anything else and asks again.
use tools { word_count }
use roles { owner }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  tools: [word_count]
  ensure note.contains(name)               else "the note names the person"
  ensure note.contains(company)            else "it names the company"
  ensure note.words <= 30                  else "at most thirty words"
  ensure note.lower.contains("welcome")    else "it welcomes them"
}

// 4. What `leash run` plays. It hands the agent what the agent asks for.
main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: here(company)

  run welcome(name, company) -> note
  ensure note.exists
  return note
}
```

Four parts, in the order you read them: the model, the agent that runs it, a
tool and a task, and `main`, which `leash run` plays and which hands the
agent its `company`. The engine downloads the
model once, starts it on this machine, and asks it for the note. If the note
runs to 60 words, the engine refuses it, tells the model what it measured, and
the model tries again. After two more refusals the owner is told. Nothing ends
in silence.

The same language is short when the work is simple. Three calls in a row
are three lines, and each is still tried again when it fails, kept on
record, and played by a test with no model:

```
agent writer { provider: local  model: hub::text::qwen_3b }

main(report: Text) {
  let figures = task "The figures of this report, one a line:\n{report}"
  let sorted  = task "These lines, the largest figure first:\n{figures}"
  return task "A markdown table of:\n{sorted}"
}
```

Held to nothing but its type, a task lets a wrong answer through, and
`leash test` says so, task by task. Braces after the goal are where it is
held to more: `{ ensure sorted.lines.len == figures.lines.len }`.

## What the language promises

1. **The order is fixed before anything runs.** A program compiles to a plan in
   which every step has an address (`1.2[3].1`). The plan has a fingerprint, and
   a run refuses to continue on a program whose plan changed.
2. **A task is done when its checks pass.** A result must have the declared
   type and satisfy every `ensure`. A check is an expression, a call the engine
   makes itself (`check fetch_page(…)`), or a judge. The compiler refuses a task
   written out with no `ensure`, and one that rests on a judge alone; a task
   written as a call (`let x = task "..."`) is held to its type and to having
   something in it, and reported as held to nothing more. A result that is
   the task said again is refused by the engine, and `leash test` says which
   wrong results the checks of each task would still let through. A run
   that ends `done` on a text no check of its task read says so at its
   end, names the text, and fails on request (`--unchecked fail`); the one
   way to silence that is a line of the program, `unchecked: ok`.
3. **Nothing is skipped without a person knowing.** A failure retries, then
   notifies or asks a declared role. The compiler refuses an `on fail` that
   tells nobody; where a program writes none, a task is tried three times,
   then the run fails with its reason and whoever started it is told.
4. **A run survives a crash.** Every event goes to an append-only journal.
   Resuming walks the plan again and skips what the journal already holds.
   Every tool call carries a stable key, so a service can refuse to do the same
   thing twice.
5. **A finished run can be proved.** `leash audit` reads a journal against the
   plan and says whether every step was played, in order.

What it does not promise: that the model is clever. A model that cannot meet a
check fails the task, loudly, and a person is told. The guarantee is that this
is never mistaken for success.

## Where to go from here

- [Install](install.md) Leash, then write [a first workflow](first-workflow.md).
- The [language guide](language/programs.md) walks through the language. The
  [specification](https://github.com/nooticr/leash/blob/main/SPEC.md) is the reference, and is right where this book is short.
- [Examples](examples.md): the programs in the repository, from a hello to a team.
- [What it does not do yet](status.md) is worth reading before you rely on it.
