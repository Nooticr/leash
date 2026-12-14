## Tasks and ensure

A task is done when its checks pass. The agent's word does not count.

### A task

A task has a goal, the tools it may use, and its checks. It hands in a value of a declared type.

_examples/start/main.leash_

```leash
use tools { word_count }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  tools: [word_count]
  ensure note.contains(name)               else "the note names the person"
  ensure note.contains(company)            else "it names the company"
  ensure note.words <= 30                  else "at most thirty words"
  ensure note.lower.contains("welcome")    else "it welcomes them"
}
```

### ensure: what "done" means

The engine runs every `ensure` itself. If one fails, the engine refuses the result, tells the agent what it measured, and the agent tries again. After the tries are spent, `on fail` plays. A check is an expression, a call the engine makes itself (`check fetch_page(…)`), or a judge.

_Diagram: The loop of a task. The agent never decides that it is done._

- The compiler refuses a task written out with no `ensure`, and one that rests on a judge alone.
- A result that is the task said again (the goal or one of its checks handed back) is refused by the engine.
- A run that ends `done` on a text no check read says so at its end, and fails on request with `--unchecked fail`. The line `unchecked: ok` silences it.

_a check that calls a tool, and a named rule_

```leash
rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")

task research -> fact: Text {
  goal:  "One fact about {who.company}, from https://{who.company}.example/about"
  tools: [fetch_page]
  ensure check fetch_page(url: "https://{who.company}.example/about").contains(fact)
}
```

### The short form

A task written as a call has its goal where its name would be. It is held to its type and to having something in it, and is reported as held to nothing more. Braces after the goal take what any task takes.

_examples/chain_

```leash
agent writer { provider: local  model: hub::text::qwen_3b }

main(report: Text) {
  let figures = task "The figures of this report, one a line:\n{report}"
  let sorted  = task "These lines, the largest figure first:\n{figures}" {
    ensure sorted.lines.len == figures.lines.len
  }
  return task "A markdown table of:\n{sorted}"
}
```

A program with one agent need not name it. One that writes no `on fail` gets three attempts, then fails with its reason and tells whoever started the run.

### Open tasks, fixes, small models

_several candidates, one kept_

```leash
task draft -> line: Text {
  goal:    "An opening line for {first}, built on this fact: {fact}"
  tools:   []
  explore: 3
  pick:    "the most specific to the company"
  ensure brief(line, 25)
  ensure line.contains(first)
}
```

`fix:` repairs a result before it is checked, for example `fix: line.first_words(5)`. A type can be one of a few texts (`type Kind = "billing" | "bug" | "question"`), which small models answer well.

### What the checks would let through

A check holds what it reads and no more. `note.contains(name)` alone is passed by "Ana". So `leash test` also plays wrong results against each task's checks and says which would pass.

_output of leash test_

```text
checks that would let a wrong result through (...):
  welcome/draft
      `note` would pass as its input `name` given back (Ana)
```

`ensure note.words >= 8` closes that one. `--holes fail` makes an open hole a failure, for CI. `--holes ask` puts them to the program's judge, for real.

> **Judges.** What a text means takes a model: `ensure judge "..."`. On the machine the authors tried, models under 3B were not good judges. `leash test --holes ask` measures the one a program has.

### Nothing the agent is told is hidden

`leash explain` plays the tests and prints each turn as the engine made it: the message word for word, the shape the model is held to, and what a refusal adds to the next attempt. It begins with what the program leaves to the engine and no line of it says: who does a task, what holds its result, what happens when it fails.
