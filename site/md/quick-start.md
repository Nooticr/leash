## Quick start

Make a program, test it, run it, answer a question it asks, and check that every step was played.

### A program with no model

```sh
leash new hello          # a program to start from
leash test hello         # plays its test: no model, no key, no network
leash run  hello         # plays `main`: Hello, world!
leash run  hello name=Ana
```

`leash new` writes `hello/main.leash`. Its comments are trimmed here:

_hello/main.leash_

```leash
// A Leash program. `leash run` plays the workflow named `main`.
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

### A first agent

`--agent` makes a program that asks a model, with a test that needs no key.

```sh
leash new note --agent anthropic    # or: --agent local
leash test note                    # passes at once: scripted answers
```

[`examples/welcome`](#welcome-example) is the same idea with a person's yes before the note is sent. It is the program the rest of this page keeps coming back to.

### The welcome example

_examples/welcome/main.leash_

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
```

### The plan comes first

The compiler turns the program into a fixed plan. Every step has an address, and the plan has a fingerprint. A run refuses to continue on a program whose plan changed.

_leash plan examples/welcome_

```sh
leash plan examples/welcome
```

_output_

```text
plan 76222b476381
1               welcome                    workflow  
1.1               draft                    task      tools=[] ensure x3
1.2               ok                       ask       owner decides
```

### Run it, answer it, prove it

The journal is the run. Kill the process at any point and the same command resumes it: steps already played are not played again.

```sh
leash test examples/welcome     # 1 test, 0 failed: no model, no network

leash run examples/welcome name=Ana company="Atelier Nord" --journal run.jsonl
                                               # stops at 1.2: the owner is asked
leash answer run.jsonl 1.2 approve --as owner
leash run examples/welcome --journal run.jsonl # picks up where it stopped
leash audit examples/welcome run.jsonl         # was the whole plan played?
```

In a terminal, `leash run` draws the run as its plan, a tree of every step, kept up to date as it goes. A question opens in the tree where it was asked and is answered right there. In a pipe or a log, or with `--view lines`, the run is one line per event.

```sh
leash status .leash/runs/main-20261213-104711.jsonl   # where a run stands, who is awaited, what it cost
leash status run.jsonl examples/welcome --watch yes   # kept up to date until it ends
```

> **Exit codes.** `0` done, `2` waiting for a human, `3` cancelled, `1` failed or refused.
