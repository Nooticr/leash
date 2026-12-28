# Calling workflows

One workflow is enough for a small job. As a program grows, parts of it
repeat (a total computed in three places), parts of it are worth naming (the
invoice text), and parts of it need not wait for each other (the shipping rate
and the thank-you note). This section shows the five ways a workflow uses
another piece of work: `run`, a workflow written inside another, `start …
await`, `spawn`, and a task declared once at the top of a file.

All five keep the property of the [last section](ch04-02-the-plan.md): what is
called is a step of the plan, with an address, on the journal, and in the
audit.

## `run`: play a workflow and wait for it

Split the order desk in three: a workflow that totals, one that prices
shipping, and `main`, which uses both.

*Listing 4-14: main runs two other workflows (desk/main.leash)*

```leash
type Line { item: Text, cents: Int }

workflow total(lines: List<Line>, discount: Int = 0) -> Int {
  let sum = lines.map(l => l.cents).sum
  ensure sum >= discount   else "the discount is larger than the order"
  return sum - discount
}

workflow shipping(cents: Int, free_from: Int = 5000) -> Int {
  return if cents >= free_from { 0 } else { 490 }
}

main(lines: List<Line>, discount: Int = 0) {
  run total(lines, discount: discount) -> sum
  run shipping(sum) -> postage
  run shipping(cents: sum, free_from: 10000) -> postage_later
  say "{sum} cents, shipping {postage} (from next month: {postage_later})"
  return "{sum + postage}"
}
```

The form is:

```leash,fragment
run <workflow>(<value>, <input>: <value>, ...) -> <name>
```

- `<workflow>` is a workflow of the program. In a program of several files it
  may be a path, `workflows::billing::total`; see
  [Files and modules](ch13-01-files.md).
- The values are given **in the order of its inputs** (`shipping(sum)`), **by
  name** (`shipping(cents: sum, free_from: 10000)`), or the first ones in order
  and the rest by name (`total(lines, discount: discount)`). An input passed
  over keeps its default; one with no default must be given, and the compiler
  says which is missing.
- `-> <name>` names the result for the steps after it. Its type is the called
  workflow's result type.

The called workflow reads only what it is given: it cannot see `main`'s
names. And it is checked as it would be if started alone: a role that may not
run `total` may not run it through `main` either.

```bash
leash run desk --view lines lines=@order.json discount=500
```

```text
#1    1             main             run.started         main  plan 2cc978ef8f24…
#2    1             main             workflow.started    
#3    1.1           total            workflow.started    
#4    1.1           total            ensure.passed       sum >= discount
#5    1.1           total            workflow.done       
#6    1.2           shipping         workflow.started    
#7    1.2           shipping         workflow.done       
#8    1.3           shipping         workflow.started    
#9    1.3           shipping         workflow.done       
#10   1.4           say              said                5500 cents, shipping 0 (from next month: 490)
#11   1             main             workflow.done       
#12   1             main             run.done            5500
-- done
"5500"
```

Each `run` is a step of `main` (`1.1`, `1.2`, `1.3`), and the called
workflow's events are written under it. When a called workflow fails, the
step fails, and so does the workflow that ran it unless its `on fail` says
otherwise. With a discount of 9000 cents:

```text
#1    1             main             run.started         main  plan 2cc978ef8f24…
#2    1             main             workflow.started    
#3    1.1           total            workflow.started    
#4    1.1           total            ensure.failed       sum >= discount
#5    1.1           total            workflow.failed     ensure failed: sum >= discount: the discount is larger than the order
#6    1             main             workflow.failed     ensure failed: sum >= discount: the discount is larger than the order
#7    1             main             run.failed          ensure failed: sum >= discount: the discount is larger than the order
-- failed: ensure failed: sum >= discount: the discount is larger than the order
   at main.leash:5, in main/total/ensure
```

## A workflow inside another

Sometimes a part of a workflow is worth a name, its own checks or its own
settings, but is used in one place only. Write it where it is used:

*Listing 4-15: a nested workflow (desk/main.leash)*

```leash
type Line { item: Text, cents: Int }

main(lines: List<Line>, discount: Int = 0) {
  let sum = lines.map(l => l.cents).sum

  workflow invoice(rows: List<Line> = lines, cut: Int = discount) -> text: Text {
    let due = sum - cut
    ensure due >= 0   else "the discount is larger than the order"
    let body = rows.map(l => "{l.item}: {l.cents}").join("\n")
    let text = "{body}\ndiscount: {cut}\ndue: {due}"
  }

  say "invoice ready, {text.lines.len} line(s)"
  return text
}
```

The form differs from a workflow at the top of a file in two places:

```leash,fragment
workflow <name>(<input>: <type> = <value>, ...) -> <output>: <type> {
  ...
}
```

- **Every input says its value.** Nobody calls a nested workflow: it is
  played where it stands. So each input is given there, from what the parent
  can read (`rows: List<Line> = lines`). The body may also read the parent's
  names directly, as `sum` does here.
- **The result has a name.** `-> text: Text` says the workflow's result is
  bound to `text` for the steps after it. Inside, the workflow gives that name
  a value (`let text = ...`), and the parent reads it once the workflow is
  done.

The names inside are the nested workflow's own. `main` cannot read `due` or
`body`; trying to is refused: `` `due` is read before anything produces it
(did you mean `sum`?)``. A nested workflow may also
carry settings and hooks of its own, an `agent:`, an `on fail`, an `after
workflow { notify ... }`, and may narrow its parent's `access` and
`autonomy`, never widen them. Moved to the top of the file, it is a workflow
that a `run` gives the same inputs.

```text
#1    1             main             run.started         main  plan d9b470d98b0a…
#2    1             main             workflow.started    
#3    1.1           invoice          workflow.started    
#4    1.1           invoice          ensure.passed       due >= 0
#5    1.1           invoice          workflow.done       
#6    1.2           say              said                invoice ready, 4 line(s)
#7    1             main             workflow.done       
#8    1             main             run.done            mug: 1800
teapot: 4200
discount: 500
due: 5500
-- done
"mug: 1800\nteapot: 4200\ndiscount: 500\ndue: 5500"
```

## `start` and `await`: two things at once

`run` waits for the workflow it plays. When the next steps do not need its
result yet, `start` begins it and lets them go on; `await` waits for it where
its result is needed.

```leash,fragment
start <workflow>(<values>) -> <job>
<steps that go on at the same time>
await <job> -> <name>
```

`<job>` is a handle, not a result: the only thing you can do with it is
`await` it. The result is bound to `<name>` at the `await`, and cannot be read
before.

*Listing 4-16: start, await and spawn (desk/main.leash)*

```leash
type Line { item: Text, cents: Int }

workflow total(lines: List<Line>) -> Int {
  return lines.map(l => l.cents).sum
}

workflow shipping(lines: List<Line>, free_from: Int = 5000) -> Int {
  let sum = lines.map(l => l.cents).sum
  return if sum >= free_from { 0 } else { 490 }
}

workflow archive(note: Text) -> Text {
  say "archived: {note}"
  return note
}

main(lines: List<Line>) {
  start shipping(lines) -> postage
  run total(lines) -> sum
  say "{lines.len} line(s), {sum} cents before shipping"
  await postage -> ship
  spawn archive("order of {sum} cents") -> child
  return "{sum + ship} cents to pay ({child})"
}
```

The plan shows the pair as one block, played side by side:

```text
plan 787c268c0401
1               main                       workflow  
1                 start, until its await     
1.1                 shipping               workflow (run)  
1.2                 total                  workflow (run)  
1.3                 say                    say       
1.4               archive                  spawn     a run of its own, not waited for
```

A `start … await` is a `parallel` of the started workflow and of the steps
between the two (see [Control flow](ch03-05-control-flow.md)). Being one block
of the plan, it is recorded, resumed and audited like any other step.

The compiler holds you to the `await`. A `start` with no `await` in the same
block is refused, so nothing begun is left behind:

*Listing 4-17: a start that is never awaited*

```leash,fails
workflow enrich(company: Text) -> Text {
  return "{company}: 40 people"
}

main(company: Text = "Nord") {
  start enrich(company) -> job
  return "begun"
}
```

```text
main.leash:6:3: `start enrich(...) -> job` is never awaited before the block hands something out: write `await job -> name` first
```

With several jobs, write the awaits one after the other, in any order. Where
something else is done between two awaits, what is started last is awaited
first.

## `spawn`: a run of its own

Listing 4-16 ends with `spawn archive(...) -> child`. A spawned workflow is
not part of this run at all. It is a **separate run**, with its own id, its
own journal and its own audit, started as the same role, and this run does
not wait for it. `child` is the new run's id, a `Text`.

```bash
leash run desk --view lines --journal order-run.jsonl lines=@order.json
```

```text
#1    1             main             run.started         main  plan 787c268c0401…
#2    1             main             workflow.started    
#3    1.1           shipping         workflow.started    
#4    1.2           total            workflow.started    
#5    1.2           total            workflow.done       
#6    1.3           say              said                2 line(s), 6000 cents before shipping
#7    1.1           shipping         workflow.done       
#8    1.4           archive          run.spawned         archive begun on its own as 1a27627dc52-33ae-0-1_4
#9    1             main             workflow.done       
#10   1             main             run.done            6000 cents to pay (1a27627dc52-33ae-0-1_4)
-- done
"6000 cents to pay (1a27627dc52-33ae-0-1_4)"
```

`leash run` began the child in a process of its own, with a journal beside
this one, `1a27627dc52-33ae-0-1_4.jsonl`, and its log beside that:

```text
#1    1             archive          run.started         archive  plan 787c268c0401…
#2    1             archive          workflow.started    
#3    1.1           say              said                archived: order of 6000 cents
#4    1             archive          workflow.done       
#5    1             archive          run.done            order of 6000 cents
-- done
"order of 6000 cents"
```

Under `leash serve` the child is a run of the same server. The child's id is
the same each time that step of that run is played, so a run resumed from its
journal begins no second child. Use `spawn` for work whose result this run
does not need: archiving, a follow-up, a report to someone else. (A run can [wait for
its end](ch11-02-waiting.md#waiting-for-another-run) later on, and read how it went.) Stopping a
run does not stop what it spawned unless asked (`leash cancel ... --spawned
yes`). What this run was given from outside (`use context`) is given to the child too.

The id may be left unnamed where nobody reads it: `spawn archive(note)`. The same goes for the
result of a `run`.

A workflow that spawns itself, directly or through others, says how many may begin one
another: nothing else would say when the runs stop coming.

*Listing 4-18: a workflow that spawns itself*

```leash,fails
workflow again(n: Int) -> Text {
  spawn again(n) -> id
  return id
}

main {
  run again(1) -> r
  return r
}
```

```text
main.leash:1:10: workflow `again` runs itself: it would never end (again -> again). Say among its settings how many of it may stand inside one another, or begin one another, `depth: 4`, and with an `if` that a part small enough is done without. A run that goes on for ever ends with `begin again(input: value)`
       1 | workflow again(n: Int) -> Text {
         |          ^^^^^
```

`depth: 4` among its settings is the bound, and is [below](#a-tree-of-runs) with what it is for.
A loop is the way to repeat work; see [Control flow](ch03-05-control-flow.md). For work
that never ends, such as the account of a customer, a run ends with `begin again(...)`, and a
fresh one goes on in its place: [A run that lives for years](ch11-06-long-lives.md).

## A workflow that runs itself: `depth`

Some work is cut in parts, and each part cut again the same way: a report too long to
read at once, a question that raises others, a folder of folders. Such a workflow runs
itself on the parts, and says how many of it may stand inside one another:

*Listing 4-18b: a summary of a text of any length (main.leash)*

```leash
use roles { owner }

agent reader { provider: anthropic  model: "claude-haiku-5-5" }

workflow summed_up(text: Text) -> Text {
  agent: reader
  depth: 6
  if text.words <= 2000 {
    task read -> short: Text {
      goal: "Sum this up in three sentences:\n\n{text}"
      ensure short.words <= 90
    }
    return short
  }
  notes = for piece in text.pieces(1000) parallel 4 {
    run summed_up(piece) -> note
    yield note
  }
  run summed_up(notes.join("\n\n")) -> whole
  return whole
}

main(report: Text) -> Text {
  run summed_up(report) -> short
  return short
}

test "four pieces, then their four notes" {
  run main(report: "word ".repeat(4000)) as owner
  task read when text.starts_with("word") returns "A piece."
  task read when text.starts_with("A piece.") returns "The whole."
  expect result == "The whole."
}
```

- The `if` is where it ends: a text short enough is read by the agent, and nothing is
  run again.
- `depth: 6` is the bound, itself counted, from 2 to 32. One more is not played: that `run`
  fails, and `summed_up` with it, unless it says what then
  ([`{ on fail { skip } }`](ch10-01-on-fail.md#a-workflow-that-may-fail)).
- Each time it goes down is a step like any other, with its address (`1.1.2[0].1`), so a run that
  stops goes on where it was, however deep.
- Where two workflows run each other, one of them says `depth`: it is that one that is counted.

### A tree of runs

`run` keeps all of it in one run: one journal, and a run that is stopped stops with all that is
inside. Where the parts are thousands, or each is to be seen, stopped and played again by itself,
the workflow begins itself with `spawn`, and what each part found comes back as a signal:

*Listing 4-18c: a list cut in halves, each half a run of its own (main.leash)*

```leash
use roles { owner }

type Part { root: Text, sizes: List<Int> }
signal measured: Part

workflow leaf(root: Text, notes: List<Text>) -> Int {
  emit measured(Part { root: root, sizes: notes.map(n => n.words) })
  return notes.len
}

workflow node(root: Text, notes: List<Text>) -> Int {
  depth: 12
  if notes.len <= 10 {
    spawn leaf(root, notes)
    return 1
  }
  let half = notes.len / 2
  spawn node(root, notes.take(half))
  spawn node(root, notes.skip(half))
  return 2
}

main(notes: List<Text>) -> Int {
  let me = run_id()
  spawn node(me, notes)
  sizes = repeat until sizes.len >= notes.len {
    let before = previous(sizes) ?? []
    wait for signal measured where p.root == me timeout 10m -> p
    let sizes = before + (p?.sizes ?? [])
    yield sizes
  }
  return sizes.sum
}

test "eleven notes are cut in two" {
  run node(root: "r", notes: range(1, 11).map(n => "note {n}")) as owner
  expect begun node
  expect result == 2
}
```

- `depth: 12` counts the runs that began one another, from the first `node` down. The `spawn` that
  would be one more begins nothing and fails, and so does the run that asked for it.
- It bounds how deep the tree goes and not how wide: `node` cuts in two, and one that cut in a hundred
  would begin a hundred.
- Each run is in `leash runs` and on the page of runs with a journal of its own. Stopping the first
  leaves the others at work, unless asked (`leash cancel ... --spawned yes`).

A workflow that runs itself says the type it gives (`-> Text`).

## A workflow an agent starts itself

`run`, `start` and `spawn` are the program's decisions: the plan says which
workflow runs, and when. Sometimes the choice belongs to the agent doing a
task: a creative producer with a toolbox of small design workflows decides,
while it works, whether the launch needs a banner, and in which sizes. A
workflow named in a task's `tools:` is offered to its agent as a tool:

```leash
use roles { owner }

agent producer { provider: local  model: hub::text::qwen_0_5b }

/// Draws one banner for a campaign, at the size given ("1200x628"), and
/// answers the path of the picture.
workflow make_banner(theme: Text, size: Text = "1200x628") -> Text {
  return "out/banner-{size}.png"
}

main(collection: Text = "autumn") -> Text {
  agent: producer
  plan: Text = task produce {
    goal:  "Prepare the launch of the {collection} collection: a banner, and one line to go with it."
    tools: [make_banner]
    ensure plan.contains(".png") else "names the banner it made"
    ensure plan.words <= 20      else "one line"
  }
  return plan
}

test "the producer draws a banner itself" {
  run main() as owner
  task produce calls make_banner(theme: "autumn") returns "Autumn, wrapped warm: out/banner-1200x628.png"
  expect done
  expect begun make_banner
}
```

The agent sees a tool named `make_banner`, described by the `///`
lines above the workflow and one sentence more, whose arguments are the
workflow's inputs (`size` has a default, so it may be left out) and whose
answer is its result:

```text
make_banner: Draws one banner for a campaign, at the size given
  ("1200x628"), and answers the path of the picture. Calling it starts a
  workflow of this program: it may take a while, and may wait for a
  person's approval.
  {"theme": string, "size"?: string}
```

The last sentence tells the model this is not a tool that answers at once. It
is left out for a workflow that does: one with no task, no question and no
wait in it, and no call a person may have to approve. `leash explain` shows
the tools as the model gets them. When it calls the
tool, the engine plays the workflow inside the run, as `run` would, and hands
its result back; a workflow that fails is a tool error the agent reads, and
its attempt goes on. A workflow in a module is named by its path, as
anywhere else: `tools: [workflows::design::make_banner]`. An input the program knows
is given there, `tools: [make_banner(theme: collection)]`, and the agent
[does not see it](ch08-01-declaring.md#what-the-program-gives-itself-refundcustomer-ordercustomer).
What the workflow writes to [shared notes](ch12-03-notes.md#notes-several-workflows-keep)
is there for the task and the steps that follow.

It is a tool from end to end. The policy calls it `workflow.make_banner`, so
`approve tool_call workflow.make_banner by owner` asks a person before each
start and `limit tool_call workflow.* to 6` counts them; what its tasks spend
is the run's. The journal holds `workflow.called` and `workflow.returned`
under the task, and the workflow's own steps below it, so a run played again
reads the result back instead of starting it twice. A person asked inside
the workflow parks the task that started it until they answer. In a test the
call is scripted like any (`task produce calls make_banner(...)`), the workflow's own tasks are scripted as
usual, and `expect begun make_banner` says it ran. [Untrusted text and
acting tools](ch08-02-untrusted.md) says which of these workflows *act*, and
what that changes.

A workflow an agent started is easy to find again. Every line the journal
writes for the call, and for each step inside the workflow, carries `call`:
the workflow's path, the call's key and its place (`1.1.tool1`), so one
`grep` of the key, or `jq 'select(.call.key == "...")'`, gives all of it.
`leash status` draws it under the task that started it, with its state:

```text
1              ● main  running
1.1              ⏸ produce  waiting
1.1.tool1          ⏸ make_banner  waiting on a person  (workflow make_banner, started as a tool by task produce, agent producer, call 39f9bcb85a61340753eccd98)
1.1.tool1.1          ⏸ ok  waiting
```

`leash trace` makes it a span of its own, `workflow make_banner`, under the
call in the task's attempt, with the call's key, the task, the agent and how
it ended as attributes. And `leash calls` lists every call of it across the
runs of a folder:

```text
$ leash calls shop --workflow make_banner --runs runs
run                  when             workflow                       task           agent        state                result
1a27ab536ba-494f-d   2026-12-15 17:17 make_banner                    produce        producer     done                 out/banner-1200x628.png
1a27ab536bb-494f-f   2026-12-15 17:17 make_banner                    produce        producer     waiting on a person
```

`--state waiting` keeps those still waiting, `--since 7d` the recent ones,
`--json yes` gives them to a script; a server answers the same at
`GET /runs?called=make_banner`.

A workflow may be offered to its own agent, which then hands parts of its work to others like
it, each with a context of its own. It says how deep, as one that runs itself does. (`SEARCH_URL` holds the whole address of the
search, `https://searx.example/search`.)

*Listing 4-20b: an agent that hands questions to its like (main.leash)*

```leash
use roles { owner }

use tools { web_search }

web_search { url: SEARCH_URL  protocol: searxng }

agent researcher { provider: anthropic  model: "claude-haiku-5-5" }

/// Answers one question. Give it a question that can be answered on its own.
workflow research(question: Text) -> Text {
  agent: researcher
  depth: 3
  task look -> answer: Text {
    goal: """
      {question}

      Where it holds several questions, hand each to `research` and put the answers together.
      """
    tools: [web_search, research]
    ensure answer.words <= 300
  }
  return answer
}

main(question: Text) -> Text {
  run research(question) -> answer
  return answer
}

test "two questions, each answered apart" {
  run main(question: "Compare the rents of Lyon and Nice") as owner
  task look when question.starts_with("Compare")
    calls research(question: "What is the rent in Lyon?") calls research(question: "What is the rent in Nice?")
    returns "Nice is dearer."
  task look returns "About 15 euros."
  expect result == "Nice is dearer."
}
```

The deepest of them is not offered `research`: it answers itself. A budget, a limit of money
and a policy hold over them all, however many there are. Without `depth`, the compiler refuses it:

```leash,fails
use roles { owner }

agent producer { provider: local  model: hub::text::qwen_0_5b }

/// Makes a banner, and asks for another.
workflow make_banner(theme: Text) -> Text {
  agent: producer
  b: Text = task draw {
    goal:  "A banner about {theme}"
    tools: [make_banner]
    ensure b.ends_with(".png") else "a png file"
  }
  return b
}

main { run make_banner("autumn") -> b  return b }
```

```text
main.leash:6:10: workflow `make_banner` runs itself: it would never end (make_banner -> make_banner)
```

## Tasks and workflows an agent makes

A workflow offered as a tool is one the program wrote. A task can also let
its agent make work of its own while the run goes on: `new_task` hands part
of the task to a task the agent describes, and `new_workflow` runs a workflow
the agent writes in Leash. Both are engine tools, named in `use tools` and in
the task's `tools:`:

```leash
use roles { owner }
use tools { new_task, word_count }

agent producer { provider: local  model: hub::text::qwen_0_5b }

main(collection: Text = "autumn") -> Text {
  agent: producer
  plan: Text = task produce {
    goal:  "Prepare the launch of the {collection} collection: one line to go with it."
    tools: [word_count, new_task]
    makes: 2
    ensure plan.words <= 20 else "one line"
  }
  return plan
}

test "the producer has a tagline written" {
  run main() as owner
  task produce calls new_task(goal: "A tagline for autumn.", tools: ["word_count"], checks: ["result.words <= 6"]) returns "Autumn, wrapped warm."
  task subtask returns "Autumn, wrapped warm."
  expect done
  expect event task.made
}
```

The agent says the goal, the tools the new task may use (among its own, never
more) and checks on its answer, `result`, written as the program writes
them. The engine writes that out as a person would, one task with an `ensure`
for each check, and compiles it; a check that does not compile comes back to
the agent with the compiler's words. A workflow the agent writes is compiled
in the same way, as one more workflow of the program: it reads the program's
types, functions and tools, and is refused if it declares anything else,
reaches a tool, a workflow or an agent the calling task does not have, or
steps outside the run (`spawn`, `start`, `emit`, a schedule). What compiles is
played like a workflow offered as a tool, under a place `made1` below the
task, and journaled with its source (`task.made`, `workflow.made`), so a run
played again plays the same thing. Two deep at most, `makes:` of them a task
(10 by default), and their turns and money are the run's. The policy names the
tools `leash.new_task` and `leash.new_workflow`: `approve tool_call
leash.new_workflow by owner` has a person read each workflow, shown whole,
before it runs. And `leash adopt shop runs/r1.jsonl --as autumn_tagline` keeps
one an agent wrote as `workflows/autumn_tagline.leash`, for a person to read
and keep.

## A task at the top of a file

The last kind of reusable work is a single task. A **task** is the step that
asks a model for a result; it is the subject of
[Tasks and `ensure`](ch06-00-tasks.md). A task you use in several workflows
can be declared once, at the top of a file, and played with `run` as a
workflow is.

*Listing 4-19: a task declared once, run from main (desk/main.leash)*

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

type Line { item: Text, cents: Int }

task thanks(name: Text, items: Int) -> note: Text {
  goal: "One friendly sentence thanking {name} for an order of {items} item(s)"
  ensure note.contains(name)   else "the sentence names the customer"
  ensure note.words >= 5       else "a sentence, not a name"
  ensure note.words <= 25      else "at most twenty-five words"
}

workflow total(lines: List<Line>) -> Int {
  return lines.map(l => l.cents).sum
}

main(name: Text, lines: List<Line>) {
  agent: writer
  on fail { retry 1  notify owner "No thank-you note for {name}"  abort }
  start total(lines) -> job
  run thanks(name, lines.len) -> note
  await job -> sum
  return "{note}\nTotal: {sum} cents"
}

test "the note and the total" {
  run main(name: "Ana", lines: [Line { item: "mug", cents: 1800 }])
  task thanks returns "Thank you, Ana, for your order of one mug!"
  expect done
  expect result.contains("1800 cents")
}
```

```leash,fragment
task <name>(<input>: <type>, ...) -> <result>: <type> {
  goal: "..."
  ensure ...
}
```

A task at the top of a file takes inputs as a workflow does, and names its
result (`-> note: Text`), which `run thanks(...) -> note` binds in the
workflow that plays it. The task borrows two things from that workflow:

- **its agent**: the `agent:` of the workflow that runs it, unless the task
  says `by:`;
- **its failure policy**: its own `on fail` if it has one, else its agent's,
  else that of the workflow that runs it.

Left unsaid, both have the defaults they have everywhere else. Take
`agent:` and `on fail` out of `main` and the program still compiles:
`writer` is its only agent, so it does the task, and with no `on fail`
anywhere the engine's own holds (the task is tried three times, then the run
fails and whoever started it is told). In a program with more than one
agent, the compiler checks where the task is run that someone does it:

```text
main.leash:20:3: `run thanks`: the task has no agent: add `by: name` to it, or `agent: name` here
```

The program ends with a **test**, which plays `main` with no model: the
line `task thanks returns "..."` is what the model would have handed in.
Tests are the subject of [Tests](ch14-01-tests.md); here they let you run the
listing with no key:

```bash
leash test desk
```

```text
ok    the note and the total  (14 events)
1 test(s), 0 failed
```

Listing 4-19 also puts this section's pieces together: `total` runs while the
model writes the note, and `main` awaits it only when it needs the sum.

## Summary

A workflow is the part of a program you decide: typed inputs, a typed result,
and steps in the order written. The compiler makes it a plan before anything
runs, and the run writes a journal as it walks that plan, so that a run can
wait, resume, be audited and finish on its own version. Workflows call each
other with `run`, or themselves where they say how deep, nest where a part is used once, go side by side with `start
… await`, begin separate runs with `spawn`, and are offered to agents as
tools when the agent should choose, or written by an agent and compiled
first; a task declared at the top of
a file is played the same way. So far every step has been computed; the
[next chapter](ch05-00-agents.md) brings in the agents that do the work a
program cannot compute.
