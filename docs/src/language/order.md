# Order, loops and branches

### Large texts

*SPEC [§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), [`examples/report`](https://github.com/nooticr/leash/blob/main/examples/report/main.leash).* A
long prompt is a text between three quotes, indented with the code and
sent without its margin, or a file imported with what it reads: an input
the file never reads is refused, and so is a name it reads and is not
given. A long document is read in pieces (`doc.pieces(600)`, cut between
paragraphs) by a loop, side by side. A long result is held by its plan:
`report.headings`, `report.section("Risks")`, `report.paragraphs`. A long
text a task writes out is sent to the model once, and an answer cut at
the model's limit is refused as cut, never taken for a short one.

```
import "prompts/report.md" as brief(period: Text, reader: Text, notes: Text)

main(doc: Text, period: Text = "third quarter", reader: Text = "the board") {
  let notes = for piece in doc.pieces(600) parallel 4 {
    let note = task """
      The facts of this passage that a {period} report needs, one a line:

      {piece}
      """ {
      ensure note.lines.len <= 8   else "at most eight lines"
    }
    yield note
  }
  report: Text = task report {
    goal: brief(period, reader, notes.join("\n"))
    ensure report.headings == ["Summary", "Risks", "Next steps"]   else "the three headings, in that order"
    ensure report.section("Risks").words >= 10                     else "the risks, in ten words or more"
  }
  return report
}
```

## The specification: order, loops and branches

<!-- spec:begin "6. Order, loops and branches" intro level=3 -->

### 6. Order, loops and branches

The order of the text is the order of execution.

```
contacts = for lead in leads parallel 5 {
  workflow one_contact -> contact: Contact { … }
  yield contact
}
```

With `parallel N`, up to N items really run at the same time. Results are
gathered in the order of the list, whatever order they finish in. An item
waiting for a person does not hold the others back; a failure stops the loop:
no new item is begun, unless the loop is `isolated` (below).

<!-- spec:end -->

<!-- spec:begin "Items that fail alone" level=3 -->

### Items that fail alone: `isolated as`

A mailbox of fourteen emails should not stop at the fifth because one reply
never got past its checks, or because the owner said no to one refund.
`isolated as name` after the loop's list (and its `parallel N`, when it has
one) makes each item a run of its own as far as failure goes:

```
let handled = for t in open parallel 4 isolated as lost {
  task reply -> text: Text { … on fail { retry 2  notify owner "{t.id} is left for a person"  abort } }
  yield text
}
let report = lost.map((n, why) => "{open.at(n).id}: {why}")      // (position, reason)
```

- An item that fails (a task out of attempts, a person's no to an `ask` or
  an `autonomy: ask` task, a `fail "..."`, a workflow's `ensure` that does not
  hold) is **set aside**: what it had yielded is dropped, the other items go
  on, and a `parallel` loop does not stop beginning new ones. Each item's own
  `on fail` still plays first, so the people it names are told as before.
- The loop gives `handled` what the items that did not fail yielded, in the
  order of the list, and `lost` (a `List<(Int, Text)>`) the position of each
  one that did, **numbered from 1 as `.at(n)` takes it**, with its reason. The
  name after `as` is required: a loop that sets items aside says where they
  go, and `leash analyze` says when nothing reads it.
- It is on record and told: one `item.failed` in the journal for each, and one
  `notify.sent` to those who decide (the run's starter where nobody is named)
  saying how many of the items failed and why. A run that set items aside
  is `done`: its audit does not owe what a set-aside item did not do (the
  `item.failed` says why). A loop where every item was set aside gives an
  empty `handled` and a `lost` as long as the list.
- What is the run's and not the item's is not set aside: a `limit turns` or
  `limit money` reached, a workflow's spent credits or time, a run told to
  stop. The run fails (or stops) there, as it would without `isolated`.
- A run killed in the middle goes on as any other: the items that had failed
  fail again from the journal without a call to a model, and are written once.
- An item waiting on a person is not failed: as in any loop, it waits, and a
  `parallel` loop's other items go on.

`isolated as lost with kind` gives each item of `lost` a third value, the kind
of its failure ([§7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks), failure kinds), as text: `lost.filter((n, why, kind) =>
kind == "auth")`. Each `item.failed` carries it as well.

Without `isolated` nothing changes: the first failure ends the loop and the
run, as above. (`compare/care` uses it: one email's failure is reported under
"Not answered yet", the thirteen others are answered.)

```
verdict = if contacts.len > 10 {
  ask owner -> ok: Approval { label: "Send to everyone?" }
  yield "approved"
} else {
  yield "small batch"
}

final = repeat up to 3 until draft.len <= 300 {
  task rewrite -> draft: Text { … }      // `round` is 1, 2, 3
  yield draft
}
```

```
parallel {
  task summary -> s: Text { … }
  task tags    -> t: List<Text> { … }
  run enrich(lead) -> extra
}
```

- **`parallel { … }`**: different steps side by side (`task`, `workflow`,
  `run`, `ask`). None reads what another is producing; everything they produced
  is there once the block ends. A step waiting for a person does not hold the
  others back.
- **`if`**: both branches are in the plan. The one played is decided by a
  value and written to the journal (`branch.taken`); the other is not owed.
  What a branch produces stays inside it and comes out through `yield`.
  `else if` chains another choice, made only when the one before said no.
- **`match`**: the same, one branch for each arm, and the patterns of [§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means).

  ```
  verdict = match report.outcome {
    Sent(to, at) => {
      task thank -> t: Text { goal: "Thank {to}"  ensure t.exists }
      yield "thanked {t}"
    }
    Bounced(reason, _) => { yield "bounced: {reason}" }
    Skipped            => { yield "nothing" }
  }
  ```

  Each arm holds steps between braces: every arm is in the plan, the one
  played is on record (`branch.taken`, with the arm as it was written), and a
  run that stopped inside an arm goes on from there. Every value must have
  an arm, as for a `match` that gives a value, and the last arm has no `if`:
  it takes what the others left. `x = if … { … }` and `x = match … { … }`
  are the step when a branch holds a `yield`, and the value otherwise.
- **`repeat up to N until …`**: at most N rounds. The condition is read at the
  end of each round. If it still does not hold after the N-th, the workflow
  fails. Each round's tasks are told the condition, that their result must make
  it hold, the round number, and what every earlier round produced with what
  the condition measured on it (`draft.words is 5`). A goal that names
  `{rounds}` is told all this there, and says so in the file ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)).

  A round yields its work. When the condition reads something the round
  does not yield (a verdict another task gives on the work, a report a tool
  makes of it), that is a measure of the work. The task that makes it is
  told nothing of the loop: asked to make `verdict.evaluation == "PASS"`
  hold, a judge would say PASS. The others are told that what they hand in
  is then measured, and on the next round they are given the measure whole
  (the verdict with its reasons, not only the word the condition read).

  ```
  code = repeat up to 4 until verdict.evaluation == "PASS" {
    let attempt: Attempt = task "Write it: {job}"
    let verdict: Verdict = task "Evaluate this code: {attempt.response}"
    yield attempt.response
  }
  ```

- **`repeat until …`**: the same, with no `up to`. The condition is read at
  the end of each round, and the loop ends the first time it holds: after
  one round, after a thousand, after as many as the data asks for.

  ```
  reached = repeat until n == 1 {
    let n = collatz(previous(n) ?? start)     // `previous(n)` is none the first time
    yield n
  }
  ```

  What carries a value from one round to the next is `previous(name)`, and
  what a round leaves behind is what it `yield`s. A loop with no `up to` is
  still held, by the policy and not by the loop: `limit rounds` ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)) says how
  many rounds it may take, and when it still has not ended after them the
  workflow fails and says which limit it reached. The default is 1 000 rounds
  for a loop that calls a model, a tool or a person, and 1 000 000 for one
  that only computes; a program that means to go on says `limit rounds N` or
  `limit rounds unlimited`. A task in such a loop is told the last eight
  rounds, and how many came before them, not all of them.

- **A loop inside a loop.** A `repeat` may hold a `repeat`, and a `for` a
  `for`, either way round. Inside the inner `repeat`, `round` counts its own
  rounds; `let pass = round` before it keeps the outer one. A value of the
  program's own named `round` is still refused around a `repeat`.
- **`previous(name)`: what the round or the item before left.** In a
  `repeat`, it is what `name` was at the end of the round before; in a
  `for` whose items come one after the other, what it was at the end of the
  item before. The first time it is none, so it is a value that may be
  none (`previous(review)?.note ?? "nothing yet"`). It reads the nearest
  loop around whose own steps give `name` a value (a value given inside an
  `if` or a loop of its own is gone when the round ends); it is refused
  outside a loop and in a `for ... parallel`, whose items come in no order.
  A round can so read what the round before was answered:

  ```
  final = repeat up to 3 until review.ok {
    task write -> draft: Text {
      goal: "Write the memo. The manager said: {previous(review)?.note ?? "nothing yet"}"
      ensure draft.words <= 300
    }
    ask manager -> review: Review { label: "Review the memo" show: draft }
    yield draft
  }
  ```

  And a chain is a `for` over a list of any length, each item working on
  what the one before made; its last value is where the chain ends:

  ```
  made = for step in steps {
    task apply -> out: Text { goal: "{step}:\n\n{previous(out) ?? text}" ensure out.exists }
    yield out
  }
  return made.last ?? text
  ```

There is no `while`: a loop has no variable to change, so the only thing a
`while` could read is what never changes. `repeat until` over a value carried
with `previous` is a `while` that can end, and an `fn` that calls itself is a
loop in pure code. A workflow does not run itself, directly or through
another: its plan, with an address for every step, is made when the program
is compiled, and a run is the walk along it. What a recursive workflow would
do, a `repeat until` or an `fn` does, in the plan as it is.

<!-- spec:end -->

<!-- spec:begin "Computing without a bound" level=3 -->

### Computing without a bound

Leash is Turing complete. It has what is needed and nothing more: a value
that can grow without end (a list, a text, an `enum` that holds itself), a
choice (`if`, `match`), and a step that may be repeated as often as the data
says, written as an `fn` that calls itself or as a `repeat until` with no
`up to`. `examples/universal` is a Brainfuck interpreter and a machine of
counters written in the language and played on programs given as input, and
`tests/turing.rs` plays them, an Ackermann function, a recursion a hundred
thousand calls deep on a thread with a stack of 512 KB, and loops that end on
a condition no one could read from the program. Like every language that is
run on a machine, it is Turing complete up to what the machine has: a whole
number is 64 bits and a result too large for it is an error, not a wrap (a
tape of unbounded cells is a chain of `Cell`s, not a counter), and memory
is what the process is given.

What a run may do is still limited, for the reasons the old bounds
stood for, and each limit says so when it is reached:

| Limit | What it counts | Default | Raised or lifted by |
|---|---|---|---|
| `limit steps` | the expressions one evaluation works out (a `let`, a condition, a goal's text, an `ensure`) | 200 000 000 | `limit steps N`, `limit steps unlimited` |
| `limit depth` | the calls of `fn`s open at once, a call in tail position not counted | 250 000 | `limit depth N`, `limit depth unlimited` |
| nesting | an `fn` that calls itself through a method's own argument (`xs.map(x => f(x))`) is played by the engine's recursion | 200, fixed | write the recursion outside the method's arguments |
| `limit rounds` | the rounds of one `repeat until` with no `up to` | 1 000 if its steps call a model, a tool or a person; 1 000 000 if they only compute | `limit rounds N`, `limit rounds unlimited` |
| `up to N` | the rounds of one `repeat up to N until` | what it says | its own number |
| `limit turns` | model turns per run | none; 1 000 when the program has a `repeat until` with no `up to` that calls a model and no `limit turns` | `limit turns N` |
| `limit money` | what a run spends | none | `limit money "2.00" USD` |
| `budget` | credits and time of one workflow | none | the workflow's own `budget` |
| a stop | the owner telling the run to stop | | `leash cancel` ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) |

All of them but the money and the clock are counts of what the *program* does,
not of what the machine has: the same program given the same inputs reaches
the same limit at the same call on a laptop, a server and a thread with a small
stack, and a run played again from its journal is held to the same ones. A
limit is not a failure of the language but of the program: it is written in
the policy, which says what a run is allowed, and a policy that says `limit
steps unlimited` and `limit depth unlimited` allows everything a machine can
do. The two reasons they are on by default are that a program that was meant
to end and does not must not hold a server or a bill for ever, and that what
cannot be told in advance (whether a program ends is not decidable) can still
be bounded in what it costs.

*Pure code.* `fn`s, `rule`s and every expression write nothing to the
journal: a computation of a hundred million steps leaves the same single line
that one of ten does, and a run played again computes it again, to the same
value, since it reads nothing but its inputs. A computation that goes on is
stopped from outside like any step (the word is looked for every 65 536
steps), and the run ends `cancelled`.

*Loops in a workflow.* Every round of a `repeat until` is on the journal: one
`repeat.round` event with its number and whether the condition held (and no
`of`, since no ceiling was written), then what the round's own steps write.
A round that only computes writes that one line, some 150 bytes; a loop of a
million rounds is a journal of a hundred and fifty megabytes, which is
what the default ceiling allows and no more. A run resumed (after a wait for a
person, a crash, a stop) walks the loop again from its first round: each round
already on record gives its verdict back instead of working it out, and the
first that is not on record is played. The time to resume grows with the
rounds there were, not with the work they did. The journal is not compacted,
on purpose: it is the proof that every step of the plan was played, and a
journal with rounds folded together could not be audited round by round. What
a program does when a loop is long and wants no record of each round is
to put the work in an `fn` (one value out, nothing written) and loop outside
it, or to `spawn` a run for each batch.

*What the compiler says.* It accepts every program that can be read. It
warns of `until false` on a loop with no `up to` (`constant`: only a
`return`, a `fail` or the limit ends it), and hints (`unbounded`) at a loop
with no `up to` that calls a model, a tool or a person in a program whose
policy says nothing of `limit rounds`, `limit turns` or `limit money` and
whose workflow has no `budget`: the engine holds it to a thousand rounds and a
thousand turns, and the hint says where to say another number.

<!-- spec:end -->

<!-- spec:begin "Large texts" level=3 -->

### Large texts

A prompt of twenty lines, a report of ten pages to read, another to write:
each has its place, and none of them is the flow of the workflow.

**A long prompt** is a text between three quotes, or a file imported with
what it reads ([§1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)). The workflow then reads as its steps.

**A long text to read** is read in pieces. `.pieces(800)` cuts it into
pieces of at most 800 words, between paragraphs where it can (a paragraph
too long alone is cut between its lines, a line too long alone between its
words; nothing is lost and nothing is said twice). A loop reads them side
by side, and a last task reads what they gave:

```
main(doc: Text) {
  let notes = for piece in doc.pieces(800) parallel 4 {
    let note = task "The three facts that matter most in this passage, one a line:\n{piece}" {
      ensure note.lines.len <= 5   else "at most five lines"
    }
    yield note
  }
  return task "One page from these notes:\n{notes.join("\n")}"
}
```

```
leash run doc=@reports/q3.md --quiet yes > q3-summary.md
```

**A long text to write** is held by its parts. What a program can read of
a text of three pages is its plan:

| Written | Gives |
|---|---|
| `text.paragraphs` | what blank lines set apart, as a list |
| `text.headings` | the titles of its headings (`## Risks` is `"Risks"`), in order |
| `text.section("Risks")` | what stands under that heading, up to the next of its rank or above; `""` when there is none |
| `text.pieces(n)` | the text in pieces of at most `n` words |
| `text.lines`, `text.words`, `text.first_words(n)` | as for any text |

```
let report = task """
  A report with exactly these headings, each written `## Title`:
  Summary, Risks, Next steps.
  {notes.join("\n")}
  """ {
  ensure report.headings == ["Summary", "Risks", "Next steps"]   else "the three headings, in that order"
  ensure report.section("Risks").words >= 40                     else "the risks are said, in forty words or more"
  ensure report.words <= 900
}
```

Longer than one answer can be, it is made a part at a time: a task makes
the plan (a `List<Text>` of titles), a loop writes one part a task, each
held to its own checks, and `.join` puts them together. A part that fails
is tried again alone.

**What the engine does with size.**

- A text of more than 200 words that a task writes out whole in its goal
  is sent to the model once, in the task: among what the task can read,
  its place is kept and its size (`(written out in full in your task: 3120
  words, not said again here)`). For a model reached over an API, where
  every word sent is paid for, the same holds from twenty words up.
- An answer that stopped at the model's limit is not an answer. On every
  provider it is refused as such, with the limit and the agent to raise it
  on (`the model's answer was cut at `max_tokens: 700`, before its end`),
  and counts as a failed attempt: a text cut in the middle is never taken
  for a short one.
- The journal keeps every result whole; what is printed as a run goes is
  cut short for the eye, never what the next task reads.

<!-- spec:end -->

<!-- spec:begin "Not waiting" level=3 -->

### Not waiting: `start`, `await` and `spawn`

```
start enrich(lead) -> job          // begins now; what follows goes on beside it
task draft -> note: Text { … }
await job -> profile               // waits here; its result is `profile`

spawn archive(note) -> child       // a run of its own; this one does not wait
```

- **`start … await`** runs a workflow of the file *asynchronously*, inside
  this run. Everything written between the two goes on at the same time. It is
  a `parallel` of the workflow and of what follows it, so it is on the plan,
  in the journal and in the audit like any other step. A `start` with no
  `await` in the same block does not compile: nothing begun is left behind.
  What is started last is awaited first, and the result cannot be read before
  its `await`.
- **`spawn`** begins a run *in the background*: a separate run, with its own
  id, journal and audit, started as the same role. This run records
  `run.spawned` and goes on; the name it binds is the child's id (a `Text`).
  The id is the same each time that step of that run asks, so a run played
  again from its journal begins no second child. Who begins it is up to what
  embeds the engine: `leash run` starts a process on a journal beside its own,
  `leash serve` a run on the same server, a Rust program gives
  `Engine::on_spawn`. With nothing to begin it the step fails and says so. A
  workflow cannot spawn itself, directly or not.

From the command line, `leash run … --journal run.jsonl --background yes`
begins a run and returns at once; `leash status run.jsonl` follows it. Over
HTTP a run is always begun that way: `POST /runs` answers with its id.

<!-- spec:end -->

Waiting for days, schedules, signals and watchers are in [Teams and signals](../teams.md).
