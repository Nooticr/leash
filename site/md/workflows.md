## Workflows

The order of the text is the order of execution. Loops, branches and nested workflows are all on the plan before anything runs.

### Steps in order

`let`, `say`, `task`, `ask`, `call` and `run` are steps. `run` plays another workflow as one step. Both branches of an `if` are in the plan. The one played is decided by a value and written to the journal.

_if and match give a value_

```leash
tone = if line.words > 15 { yield "long" } else if line.words > 8 { yield "medium" } else { yield "short" }

verdict = match report.outcome {
  Sent(to, at) => {
    task thank -> t: Text { goal: "Thank {to}"  ensure t.exists }
    yield "thanked {t}"
  }
  Bounced(reason, _) => { yield "bounced: {reason}" }
  Skipped            => { yield "nothing" }
}
```

A `match` that leaves a value with no arm is refused by the compiler.

### Loops

_for, in parallel_

```leash
contacts = for lead in leads parallel 5 {
  workflow one_contact -> contact: Contact { … }
  yield contact
}
```

With `parallel N`, up to N items run at once. Results are gathered in the order of the list. An item waiting for a person does not hold the others back. A failure stops the loop, unless it is `isolated`.

_different steps side by side_

```leash
parallel {
  task summary -> s: Text { … }
  task tags    -> t: List<Text> { … }
  run enrich(lead) -> extra
}
```

### isolated: items that fail alone

A mailbox of fourteen emails should not stop at the fifth because one reply never got past its checks. `isolated as name` makes each item a run of its own as far as failure goes.

_examples/desk_

```leash
let handled = for t in open parallel 4 isolated as lost {
  task reply -> text: Text { … on fail { retry 2  notify owner "{t.id} is left for a person"  abort } }
  yield text
}
let report = lost.map((n, why) => "{open.at(n).id}: {why}")      // (position, reason)
```

- An item that fails is set aside. The others go on. Its own `on fail` still plays first, so the people it names are told.
- `handled` holds what the other items yielded, in order. `lost` holds the position of each failed item, from 1, with its reason.
- Each failure is on record (`item.failed`) and one `notify.sent` goes to those who decide.
- What belongs to the run is not set aside: a `limit turns` or `limit money` reached, or a run told to stop.

### repeat until

`repeat up to N until …` runs at most N rounds. The condition is read at the end of each round. If it still does not hold after the last round, the workflow fails. Each round's tasks are told the condition, the round number, and what every earlier round produced.

_a bounded loop_

```leash
code = repeat up to 4 until verdict.evaluation == "PASS" {
  let attempt: Attempt = task "Write it: {job}"
  let verdict: Verdict = task "Evaluate this code: {attempt.response}"
  yield attempt.response
}
```

`repeat until …` with no `up to` ends the first time the condition holds, after one round or a thousand. What carries a value from one round to the next is `previous(name)`. It is none the first time.

_a loop with no ceiling of its own_

```leash
reached = repeat until n == 1 {
  let n = collatz(previous(n) ?? start)     // `previous(n)` is none the first time
  yield n
}
```

There is no `while`. A `repeat until` over a value carried with `previous` is a `while` that can end. How such a loop is held is in [Turing complete, and its limits](#limits).

_a chain: each item works on the one before_

```leash
made = for step in steps {
  task apply -> out: Text { goal: "{step}:\n\n{previous(out) ?? text}" ensure out.exists }
  yield out
}
return made.last ?? text
```

### Not waiting: start, await, spawn

_start / await / spawn_

```leash
start enrich(lead) -> job          // begins now; what follows goes on beside it
task draft -> note: Text { … }
await job -> profile               // waits here; its result is `profile`

spawn archive(note) -> child       // a run of its own; this one does not wait
```

`start` without an `await` in the same block does not compile. `spawn` begins a separate run with its own id, journal and audit. A workflow cannot spawn itself.

### Starting on its own: schedule

_schedules_

```leash
workflow digest(topic: Text = "the week") -> Text {
  schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner   // weekdays at nine
  schedule every 6h as owner
  schedule at "2027-01-04T09:00" zone "Europe/Paris" as owner // once
  schedule every 1d as owner with (topic: "yesterday")       // what the run is given
  …
}
```

`leash serve` is what begins them, from the moment it starts. What was due while it was down is not made up for. While the last run a schedule began has not ended, the next moment is skipped; add `overlap allow` to begin it anyway. `leash schedule ` says when each fires next.

### A program over folders

Every `.leash` file under a program's directory is part of it. A file in a folder is a module named by its path. What a module declares is its own unless it says `public`.

_layout_

```text
main.leash                    the program's top: model, agents, roles, main
workflows/email.leash         workflows::email
tasks/writing.leash           tasks::writing
tools/search/web.leash        tools::search::web
```
