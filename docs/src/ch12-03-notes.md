# Notes and carried work

A memory is about a subject: a customer, an order. Two other things outlive a
run, and belong to the work itself rather than to anyone it serves:

- what a **workflow** knows about its own past runs: when it last ran, how
  many times, which stores it has already seen. These are its *notes*.
- work that was found but **not finished**, and must be neither forgotten nor
  found a second time: a repair that has to wait until tomorrow. This is
  *carried work*, kept in a `queue`.

Both live on the board, beside the team's [figures](ch11-04-figures.md), and
both are on the journal. This section builds a desk that looks after online
stores, first with notes, then with a queue. The full desk, with a tool and a
rule, is [`examples/carried`](https://github.com/nooticr/leash/tree/main/examples/carried/).

## Notes

*Listing 12-11: a workflow that keeps notes (main.leash)*

```leash
use roles { owner }

workflow desk(found: List<Text> = ["north", "south"]) -> Text {
  notes {
    last_run: Text = ""
    runs:     Int = 0
    seen:     List<Text> = []
  }
  say "run {runs + 1}; the last was on {last_run}; {seen.len} store(s) seen"
  for store in found {
    if !seen.contains(store) {
      note seen += store
    }
  }
  note last_run = "{today}"
  note runs += 1
  return "{runs} run(s) so far"
}

test "a first run starts from the start values" {
  run desk(found: ["north"]) as owner
  expect done
  expect runs == 1
  expect seen == ["north"]
}

test "a later run reads what the last one left" {
  given runs = 4
  given seen = ["north"]
  run desk(found: ["north", "south"]) as owner
  expect done
  expect result == "5 run(s) so far"
  expect seen == ["north", "south"]
}
```

### Declaring notes

The `notes` block is written in the workflow:

```leash,fragment
notes {
  <name>: <type> [untrusted] = <start value>
  ...
}
```

Each note has a name, a type (any type) and a start value: what it holds
before any run has written it. A note is read by its name, like an input:
`{runs + 1}`, `seen.contains(store)`. Notes belong to their workflow: no
workflow reads another's. What workflows share is declared as [shared
notes](#notes-several-workflows-keep), or goes through a figure,
a signal or a queue.

Notes belong to a workflow that *begins* runs: one started from the command
line or a server, by a `schedule`, a signal, a `spawn`, or ready work. A
workflow that another one `run`s is part of that run, and has no runs of its
own to remember:

*Listing 12-12: notes in a workflow that is run by another (main.leash)*

```leash,fails
use roles { owner }
workflow step() -> Text {
  notes { runs: Int = 0 }
  note runs += 1
  return "x"
}
main() {
  run step() -> s
  return s
}
```

```text
main.leash:8:3: `run step`: it keeps notes, which belong to the runs it begins itself: begin it with `spawn`, a schedule or a signal
```

### Writing a note

```leash,fragment
note <name> = <value> [anyway]
note <name> += <value>
note <name> -= <value>
```

- `note last_run = "{today}"` sets the note.
- `note runs += 1` adds to a number, or an amount of money, and `note mugs -= 1` takes from it, on
  what is there at that moment: of two runs that each take one, both count. `note seen += store`
  appends to a list (an item, or a whole list).

What is written is held to the note's type:

*Listing 12-13: a text written to a number (main.leash)*

```leash,fails
use roles { owner }
workflow desk() -> Text {
  notes { runs: Int = 0 }
  note runs = "many"
  return "x"
}
```

```text
main.leash:4:8: what is written to note `runs` is a Text, where an Int is expected
```

### Two runs

```bash
$ leash run . desk --journal runs/r1.jsonl
```

```text
#1    1             desk             run.started         desk by owner  plan d51de1d7ae32…
#2    1             desk             workflow.started    
#3    1.1           say              said                run 1; the last was on ; 0 store(s) seen
#4    1             desk             loop.expanded       2 x store
#5    1[0]          desk             branch.taken        !seen.contains(store)  (then branch)
#6    1.2[0]        note_seen[0]     note.written        seen += north -> now ["north"] (version 1)
#7    1[1]          desk             branch.taken        !seen.contains(store)  (then branch)
#8    1.2[1]        note_seen[1]     note.written        seen += south -> now ["north","south"] (version 2)
#9    1.3           note_last_run    note.written        last_run = 2026-12-14 -> now 2026-12-14 (version 1)
#10   1.4           note_runs        note.written        runs += 1 -> now 1 (version 1)
#11   1             desk             workflow.done       
#12   1             desk             run.done            1 run(s) so far
-- done
"1 run(s) so far"
```

```bash
$ leash run . desk found='["east"]' --journal runs/r2.jsonl
```

```text
#1    1             desk             run.started         desk by owner  plan d51de1d7ae32…
#2    1             desk             workflow.started    
#3    1.1           say              said                run 2; the last was on 2026-12-14; 2 store(s) seen
#4    1             desk             loop.expanded       1 x store
#5    1[0]          desk             branch.taken        !seen.contains(store)  (then branch)
#6    1.2[0]        note_seen[0]     note.written        seen += east -> now ["north","south","east"] (version 3)
#7    1.3           note_last_run    note.written        last_run = 2026-12-14 -> now 2026-12-14 (version 2)
#8    1.4           note_runs        note.written        runs += 1 -> now 2 (version 2)
#9    1             desk             workflow.done       
#10   1             desk             run.done            2 run(s) so far
-- done
"2 run(s) so far"
```

The second run began knowing what the first left: two stores seen, and the
day. Each `note` step is one transaction on the board and one line on the
journal (`note.written`), with the value written, what the note became and
its version.

### What a run sees of its notes

The rules are few, and each exists so that a run is reproducible:

- **Read at the start, and recorded.** As a run begins, it reads its
  workflow's notes, and they go on its first line with the version of each.
  That is what the run sees, from its first step to its last, except for what
  it writes itself, which it reads back: after `note runs += 1`, `runs` is
  the new value, which is why the first run returned `1 run(s) so far`. A run
  played again reads its first line, never the board: it cannot see a value
  a later run wrote.
- **Under a lock, read again.** Once a [`hold`](ch12-04-locks.md) is had, the run sees
  its notes as they are at that moment, with what the run before it wrote. It is on the
  journal, on the line that says the lock was taken. So the place to decide on a note
  that others write is inside a lock.
- **After a branch, what it wrote.** The steps after a `parallel`, a `for … parallel` or
  a `race` read what their branches wrote to a note. Side by side, each branch reads what stood
  when it began and what it wrote itself, not what the others write meanwhile: to go on when one of them has written,
  [`wait until`](ch11-02-waiting.md#waiting-until-something-holds-wait-until) or a `hold` reads the note anew. Two that write the same note with `=` are two writers, as two runs are below.
- **For as long as the run lives.** A run that waits a week goes on with the notes it began with. What it is to
  decide on by then is read under a `hold`, or waited for with [`wait until`](ch11-02-waiting.md#waiting-until-something-holds-wait-until);
  a [memory](ch12-01-memory.md) and the team's [figures](ch11-04-figures.md) are read as they are when the step comes.
- **Written once.** A `note` step played again after a crash finds its
  answer on the board or its line on the journal, and changes nothing.
- **Two runs at once.** `note x = v` writes only if the note is still at the
  version this run last read or wrote. If another run wrote it in the
  meantime, the step fails, on record, saying who wrote it and when, and
  writes nothing; begun again, the run reads what the other wrote. `note x =
  v anyway` writes over whatever is there: the last writer wins. `note x +=
  v` is applied to what is there at that moment, so additions made side by
  side all count, and it never fails for that.
- **When the program changes.** A kept value that no longer fits the type the
  note is declared with stops the run before it does anything, and says
  which note and how to put it right. A value that still fits is read as it
  is.
- **Untrusted text** does not become the program's own by waiting a day. A
  note written with text that came from outside is refused unless the note
  is declared `untrusted`, the text is narrowed to a choice type, or
  `.vouch("why")` says why it is safe.
- A note is at most 64 KB as JSON: a note is what the next run must know; the
  journal is the record of what happened.

### Showing and editing notes

```bash
$ leash notes . desk --runs runs
desk
  last_run         = 2026-12-14   (version 2, written 2026-12-14 19:52:10Z by 1a2761cd220-c66-0)
  runs             = 2   (version 2, written 2026-12-14 19:52:10Z by 1a2761cd220-c66-0)
  seen             = ["north","south","east"]   (version 3, written 2026-12-14 19:52:10Z by 1a2761cd220-c66-0)
```

A person may set a note, held to its type, or clear it back to its start
value:

```bash
$ leash notes . desk set runs 10 --runs runs
`runs` of `desk` is now version 3
$ leash notes . desk set runs '"ten"' --runs runs
not a Int: expected Int, got ten
$ leash notes . desk clear seen --runs runs
cleared 1 note(s) of `desk`
$ leash notes . desk --runs runs
desk
  last_run         = 2026-12-14   (version 2, written 2026-12-14 19:52:10Z by 1a2761cd220-c66-0)
  runs             = 10   (version 3, written 2026-12-14 19:52:10Z by a person)
  seen             = []   (not written yet: what the program says it starts as)
```

On a server: `GET /notes/{workflow}`, `PUT /notes/{workflow}/{name}` with `{"value": …}` and
`DELETE /notes/{workflow}[/{name}]`. In a test, `given runs = 4` sets a note
as an earlier run left it, and `expect seen == […]` reads it as this run left
it.

## Carried work: `queue`

The desk finds stores with something wrong. Some can be repaired now; others
must wait, because the store is asleep until tomorrow. A note could hold a
list of stores to come back to, but a list in a note is fragile: two runs at
once would take the same store, a store found twice would be listed twice,
and nothing would say how many times a repair was tried. A `queue` is made
for this.

*Listing 12-14: a queue of fixes (main.leash)*

```leash
use roles { owner, ops }

type Fix { store: Text, problem: Text }

queue fixes: Fix by store

workflow desk(scan: List<Fix> = []) -> Text {
  on ready fixes as ops
  on fail { notify owner "The desk stopped"  abort }
  for f in scan {
    if f.problem == "feed empty" {
      add fixes f "found in the scan"
    } else {
      defer fixes f for 1d "the store is asleep until tomorrow"
    }
  }
  for f in fixes.ready limit 20 {
    if f.attempts > 3 {
      close fixes f blocked "tried {f.attempts - 1} times; last: {f.reason}"
    } else {
      say "repairing {f.store}: {f.problem}"
      close fixes f done "repaired: {f.problem}"
    }
  }
  return "the desk has looked"
}

test "what is ready is taken and closed, what waits stays" {
  run desk(scan: [Fix { store: "north", problem: "feed empty" }, Fix { store: "south", problem: "prices stale" }]) as owner
  expect done
  expect fixes.len == 2
  expect fixes.first.state == "done"
}
```

### Declaring a queue

```leash,fragment
queue <name>: <record type> by <field>
```

`queue fixes: Fix by store` is written at the top of a file. Each item is a
`Fix`, and the field after `by` (a text or a number) names it: **the same
store is the same item**, whichever run finds it. An item found again while
it is still open is not added twice, and keeps its history.

### The steps

| Step | What it does |
|---|---|
| `add fixes f` | carries the item, ready at once |
| `defer fixes f for 1d` | carries it, ready this long after the step |
| `defer fixes f until 2027-01-04` | carries it, ready on that date, where the program or the client is ([zone](std/time.md)), or at a moment |
| `defer fixes f until connected(f.store)` | carries it, ready when a `rule` holds, asked each time a run looks |
| `add fixes f replacing`, `defer fixes f replacing for 10m` | the same, and if the item is there already, what is said now takes the place of what was said |
| `for f in fixes.ready limit 20 { … }` | takes what is ready, at most 20 (or as many as a value says: `limit most`), and loops over it: the [urgent](#work-items-priority-due-next-evidence) first, then the first due, then the oldest |
| `close fixes f done` | ends the item |
| `close fixes f blocked "why"` | ends it, saying why it could not be done |
| `close fixes f done anyway` | ends it though a [person](ch11-08-people.md#a-queue-that-people-work) has it in hand; without `anyway` the step fails |

`add` and `defer` may end with a reason, a text, as here. Inside the loop, `f`
has the fields of `Fix` plus two the queue keeps: `f.attempts`, how many
times a run has taken it (counting this one), and `f.reason`, the last reason
anyone gave. The desk uses them to give up on a fix after three tries.

A `rule` named by `defer … until` may `check` a tool: it is how the
application's own data decides when work is ready. [`examples/carried`](https://github.com/nooticr/leash/tree/main/examples/carried/)
defers each fix `until connected(f.store)`, a rule that asks the shop's API
whether the store is connected.

### Only some of them: `where`

Two workflows may work through one queue, each taking what it can do. `where` after `.ready` says which items a loop takes:

*Listing 12-35: the letters for one machine, the parcels for another (main.leash)*

```leash
use roles { owner }

type Job { id: Text, kind: Text, pages: Int }
queue jobs: Job by id

workflow letters() -> List<Text> {
  printed = for j in jobs.ready where j.kind == "letter" && j.pages <= 20 limit 50 {
    close jobs j done
    yield j.id
  }
  return printed
}

test "a parcel stays where it is" {
  given queue jobs has [
    { id: "a", kind: "letter", pages: 2 },
    { id: "b", kind: "parcel", pages: 1 },
    { id: "c", kind: "letter", pages: 300 },
  ]
  run letters() as owner
  expect result == ["a"]
  expect jobs.filter(j => j.id == "b").first.state == "ready"
  expect jobs.filter(j => j.id == "b").first.attempts == 0
}
```

The condition reads the item by the loop's own name for it, and whatever else the run has at hand. What it leaves is not
touched: it keeps its place and its attempts, for another run. `limit 50` counts what is taken. A condition calls no
tool; to ask one, take the item, ask, and give it back with `defer`.

What is deferred is out of the runs' way, and not under lock and key: a [person](ch11-08-people.md#a-queue-that-people-work) for whom the queue is may still take it by its name before its time.

### The last word: `replacing`

A page is saved twenty times while somebody writes it, and is worth summing up once, when
they have stopped. `add` and `defer` keep the item they find: the first draft would stay.
With `replacing`, an open item found again takes the new value, the new reason and the new
time at which it is ready. It is still the item it was: among those that are ready, the oldest first, it is as old as
when it was first put there.

*Listing 12-14a: summed up once it has been quiet for ten minutes (main.leash)*

```leash
use roles { owner }

agent writer { provider: anthropic, model: "claude-haiku-5-5" }

type Edit { page: Text, text: Text untrusted }

queue edits: Edit by page

workflow saved(page: Text, text: Text untrusted) -> Text {
  defer edits Edit { page: page, text: text } replacing for 10m "it is still being written"
  return "kept"
}

workflow summaries() -> Int {
  on ready edits as owner
  agent: writer
  on fail { notify owner "a page has no summary" }
  done = for e in edits.ready limit 5 {
    task sum_up -> line: Text {
      goal: "One line about this page: {e.text}"
      ensure line.words <= 25
    }
    say "{e.page}: {line}"
    close edits e done
    yield e.page
  }
  return done.len
}

test "saved three times, summed up once, as it was last" {
  task sum_up when e.text == "Third draft" returns "A draft, the third."
  run saved(page: "home", text: "First draft") as owner
  run saved(page: "home", text: "Second draft") as owner
  run saved(page: "home", text: "Third draft") as owner
  later 10m
  run summaries() as owner
  expect result == 1
  expect said "home: A draft, the third."
}

test "not before it has been quiet for ten minutes" {
  run saved(page: "home", text: "First draft") as owner
  later 9m
  run saved(page: "home", text: "Second draft") as owner
  later 9m
  run summaries() as owner
  expect result == 0
}
```

```text
ok    saved three times, summed up once, as it was last  (28 events)
ok    not before it has been quiet for ten minutes  (16 events)
2 test(s), 0 failed
```

Each save puts the work off for ten minutes more. An item that a run holds is not taken
from it: that run finishes with what it took, and the queue opens the item again with what
was said since.

### An agent that looks again later

A queue is also how an agent decides, by itself, to come back to something. The agent below
is offered workflows as tools: one that puts a check-in in the queue, one that drops it.
When a check-in is ready, `on ready` begins a run that hands the agent its own words back:

*Listing 12-14b: an agent that plans its own check-ins (main.leash)*

```leash
use roles { operator }

agent watcher { provider: anthropic, model: "claude-sonnet-5-6" }

api graphs {
  url: GRAPHS_URL
  key: GRAPHS_KEY
  tool error_rate(service: Text) -> Text get "/rate/{service}" "The errors of a service, in the last minutes."
}

type CheckIn { id: Text, thread: Text, prompt: Text untrusted, at: Text untrusted }

queue check_ins: CheckIn by id

lock talk(thread: Text)

/// Look at this thread again later, in 2 to 1440 minutes. Answers the id of the check-in.
workflow schedule_check_in(thread: Text, prompt: Text untrusted, minutes: Int) -> Text {
  ensure minutes >= 2 && minutes <= 1440 else "Choose a delay between 2 and 1440 minutes."
  let made = uuid()
  let id = "{thread}/{made}"
  let at = now()
  let item = CheckIn { id: id, thread: thread, prompt: prompt, at: at.add_minutes(minutes) }
  defer check_ins item until item.at "asked in the thread"
  return id
}

/// Drops a check-in that is still to come.
workflow cancel_check_in(thread: Text, id: Text) -> Text {
  let s = check_ins.status(id)
  if s.state != "deferred" || !id.starts_with("{thread}/") { return "No such check-in." }
  close check_ins CheckIn { id: id, thread: thread, prompt: "", at: "" } done "cancelled in the thread"
  return "Dropped."
}

workflow on_message(thread: Text, text: Text untrusted) -> Text {
  agent: watcher
  on fail { retry 1  notify operator "could not read a message"  abort }
  hold talk(thread) {
    task respond -> reply: Text {
      goal:  "Someone writes: {text}. Answer, and schedule a check-in when a later look would help."
      tools: [error_rate, schedule_check_in(thread: thread), cancel_check_in(thread: thread)]
      ensure reply.words <= 120
    }
  }
  return reply
}

workflow look_again() -> Int {
  on ready check_ins as operator
  agent: watcher
  on fail { retry 1  notify operator "a check-in was missed"  abort }
  looked = for c in check_ins.ready limit 5 {
    hold talk(c.thread) {
      task look -> said: Text {
        goal:  "You asked to look again: {c.prompt}. Look now, and say what you see."
        tools: [error_rate, schedule_check_in(thread: c.thread)]
        ensure said.words <= 120
      }
    }
    say "{c.thread}: {said}"
    close check_ins c done
    yield c.id
  }
  return looked.len
}

test "asked to watch a deploy, it looks again a quarter of an hour later" {
  task respond calls schedule_check_in(prompt: "Is the error rate back?", minutes: 15) returns "I will look again in 15 minutes."
  task look calls error_rate(service: "shop") returns "Back to normal."
  tool error_rate returns "0.1%"
  run on_message(thread: "t-1", text: "Deploying the shop now") as operator
  expect check_ins.first.state == "deferred"
  later 15m
  run look_again() as operator
  expect result == 1
  expect check_ins.first.state == "done"
}
```

```text
ok    asked to watch a deploy, it looks again a quarter of an hour later  (42 events)
1 test(s), 0 failed
```

`schedule_check_in(thread: thread)` fixes the thread: the agent chooses the words and the
delay, and never where the answer goes. The id begins with the thread, so that
`cancel_check_in` drops a check-in of this thread and of no other. What it wrote is read again by a later agent, and it
wrote it after reading a message from outside, so the type marks `prompt` and `at`
`untrusted`, and leaves `thread`, which the program wrote.

### A run, and the next

Two stores are found; one can be repaired now:

```bash
$ leash run . desk scan='[{"store":"north","problem":"feed empty"},{"store":"south","problem":"prices stale"}]' --as owner --journal runs/r1.jsonl
```

```text
#1    1             desk             run.started         desk by owner  plan 66d1fda3ccea…
#2    1             desk             workflow.started    
#3    1             desk             loop.expanded       2 x f
#4    1[0]          desk             branch.taken        f.problem == "feed empty"  (then branch)
#5    1.1[0]        add_fixes[0]     queue.put           fixes north: ready
#6    1[1]          desk             branch.taken        f.problem == "feed empty"  (else branch)
#7    1.2[1]        defer_fixes[1]   queue.put           fixes south: deferred
#8    1.3           take_fixes       queue.taken         fixes: took 1, 1 waiting
#9    1             desk             loop.expanded       1 x f
#10   1[0]          desk             branch.taken        f.attempts > 3  (else branch)
#11   1.5[0]        say[0]           said                repairing north: feed empty
#12   1.6[0]        close_fixes[0]   queue.closed        fixes north: done (repaired: feed empty)
#13   1             desk             workflow.done       
#14   1             desk             run.done            the desk has looked
-- done
"the desk has looked"
```

`north` was added and taken in the same run; `south` waits for tomorrow.
`leash carried` shows the queue and each item's history:

```bash
$ leash carried . --runs runs
fixes            1 deferred, 1 done
$ leash carried . fixes --runs runs
```

```text
north            done      attempts 1    last: repaired: feed empty
    2026-12-14 19:54:52Z added 1a2761f4b61-1781-0: found in the scan
    2026-12-14 19:54:52Z taken 1a2761f4b61-1781-0
    2026-12-14 19:54:52Z done 1a2761f4b61-1781-0: repaired: feed empty
south            deferred  attempts 0  until 2026-12-15 19:54:52Z  last: the store is asleep until tomorrow
    2026-12-14 19:54:52Z deferred 1a2761f4b61-1781-0: the store is asleep until tomorrow
```

The store woke early, and a person says so (an application would call `POST
/carried/fixes/south/ready`). The next run, given nothing new, takes it:

```bash
$ leash carried . fixes ready south --runs runs
`south` of `fixes`: ready done
$ leash run . desk --as owner --journal runs/r2.jsonl
```

```text
#1    1             desk             run.started         desk by owner  plan 66d1fda3ccea…
#2    1             desk             workflow.started    
#3    1             desk             loop.expanded       0 x f
#4    1.3           take_fixes       queue.taken         fixes: took 1, 0 waiting
#5    1             desk             loop.expanded       1 x f
#6    1[0]          desk             branch.taken        f.attempts > 3  (else branch)
#7    1.5[0]        say[0]           said                repairing south: prices stale
#8    1.6[0]        close_fixes[0]   queue.closed        fixes south: done (repaired: prices stale)
#9    1             desk             workflow.done       
#10   1             desk             run.done            the desk has looked
-- done
"the desk has looked"
```

```bash
$ leash carried . --runs runs
fixes            2 done
```

### Taken, not shared

Taking an item is one transaction: two runs side by side never take the same
one. A taken item is held by its run. One the run does not close is let go
when the run ends (done or cancelled), ready again, with its attempts
one more and the reason on its history. One the run failed on waits first
([below](#work-a-run-fails-on)). A run parked on a `wait` or a
question keeps what it took. A run that died without ending holds its items
until it is resumed, or until a person says `leash carried <program> fixes
release ID`.

**Work that is given up while the run goes on** gives back what it had taken there and then, and not as the run
ends. So a `try` that begins again finds the items it had not dealt with:

```leash,fragment
done = try {
  for f in fixes.ready { call repair(store: f.store)  close fixes f done }
  yield "all repaired"
} on fail transient { retry 2 backoff 1m }
```

Those the first try closed are done, and stay so. The others are ready for the second, under the same reason, each with its attempts one more.
What becomes of the items depends on how the work ended:

| The work that had them | Its items |
|---|---|
| is tried again | ready, as the next try begins |
| failed, and the run goes on: a `try` or a `run` with `skip`, an item of an `isolated` loop, a workflow an agent called | the one it had begun waits, [as after a run that failed](#work-a-run-fails-on), and the failure counts. Those behind it are ready |
| lost its `race`, came too late for a `first`, or was stopped by a `stop` | ready |

The journal says so in one line, `queue.released`. Where the loop over the queue is itself `isolated`, an item that fails is kept until the run ends, and waits from then.

No step reads a queue except by taking what is ready, by looking one item up
by its key ([below](#where-an-item-stands-status)) or by reading its [work
figures](#work-figures-figures), so no run decides on a list another run is
changing:

*Listing 12-15: counting a queue (main.leash)*

```leash,fails
use roles { owner }
type Fix { store: Text, problem: Text }
queue fixes: Fix by store
main() {
  return "{fixes.len} waiting"
}
```

```text
main.leash:5:12: `fixes` is a queue, not a value: `for x in fixes.ready` goes through what is ready, `let f = fixes.figures()` reads how it stands (`f.open`, `f.ready`), and `let s = fixes.status(id)` how one item does (`s.state`)
       5 |   return "{fixes.len} waiting"
         |            ^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

### Work a run fails on

An item whose run failed is not ready again at once: it would only fail
again, and each try is paid for. It waits five minutes after the first
failure, twenty after the second, and so on, four times longer each time and
six hours at most. When its time has come it is taken after every item no
run has failed on, so one that cannot be done does not stand before those
that can.

After three failed runs it is *set aside*: no run takes it, and it begins
none. The queue may say another number, after its type:

```leash,fragment
queue fixes: Fix by store at most 5 attempts
```

The run that fails for the last time says so once, in its journal
(`queue.aside`) and to the people its failure is told to. `leash carried .
fixes aside` lists what is set aside, with why the last run failed; once the
cause is gone, `leash carried . fixes ready ID` lets it be taken again, from
the start.

The workflow can say more itself: `on event queue.aside { ... }` is played in the run that failed
for the last time, and may tell people, call your application or [emit a signal](ch10-01-on-fail.md):

```leash,fragment
workflow deliver() -> Int {
  on event queue.aside { notify owner "An order cannot be delivered"  emit dead(order.id) }
  ...
```

Only a run that failed with the item in hand counts, or steps that failed in
[a run that went on without them](#taken-not-shared). The items behind it in the same loop are let go,
ready. What the program puts back itself, with `defer` or `add`, is no
failure, however often it does.

### Work that begins a run: `on ready`

`on ready fixes as ops`, in the desk, makes a run begin, as `ops`, when the
queue has an item ready: added, deferred to a moment that came, or made ready
from outside. `leash serve` looks every second, and at the very moment a deferred item is due, and begins one unless a
run it began that way is still going; several servers on one folder begin one between them. An item a run failed on waits, and is
set aside in the end; one taken three times by runs that ended well and
neither closed it nor put it back no longer begins runs by itself. So no
item begins runs without end. An item waiting on a rule does not begin a run,
since a rule is asked by a run; the application says when it holds, with
`POST /carried/fixes/ID/ready`.

Where the loop takes only some of the items, the others should begin no run. `skip` says which:

```leash,fragment
on ready jobs as owner skip j when j.kind != "letter"
```

A run begun by ready work is given no inputs:

*Listing 12-16: `on ready` on a workflow with a required input (main.leash)*

```leash,fails
use roles { owner }
type Fix { store: Text, problem: Text }
queue fixes: Fix by store
workflow desk(day: Text) -> Text {
  on ready fixes as owner
  return day
}
```

```text
main.leash:5:3: `on ready fixes`: a run begun by ready work is given no inputs, so every input of `desk` needs a default
```

### Something changed: `when` and `on change`

Ready work begins a run. So may anything else the program keeps: a shared note, a figure of the
team, how many items a queue holds.

*Listing 12-16a: an order as the shelf runs low, and a word at each change (main.leash)*

```leash
use roles { owner, ops }

notes shop { mugs: Int = 5 }

workflow sell(mugs: Int) -> Int {
  note shop.mugs -= mugs
  return shop.mugs
}

workflow restock() -> Text {
  when shop.mugs < 3 as ops
  return "ordered at {shop.mugs}"
}

workflow shelf(mugs: Int) -> Text {
  on change shop.mugs as ops
  return "{mugs} on the shelf"
}

test "one order as it runs low, and the shelf told each time" {
  run sell(mugs: 1) as owner
  expect begun restock 0 times
  expect begun shelf(mugs: 4)
  run sell(mugs: 2) as owner
  expect begun restock 1 times
  run sell(mugs: 1) as owner
  expect begun restock 0 times
  expect begun shelf(mugs: 1)
}
```

```text
ok    one order as it runs low, and the shelf told each time  (19 events)
```

- **`when <condition> as <role>`** begins one run as the condition comes to hold. While it goes on holding, no other
  begins; once it has stopped holding, the next time counts again. The run is given nothing: every input needs a default.
- **`on change <what> as <role>`** begins one at each change, and hands the first input what it has become, if that input is of its
  type. (An input of another type needs a default, like the rest.)
- **`on change customers as <role>`**, of a [memory](ch12-01-memory.md), begins a run for each record that a run writes, with the
  whole record: `workflow greet(who: Customer) { on change customers as clerk ... }`. A record forgotten, and one written as it was, begin nothing.

What the condition reads is what outlives a run: `shop.mugs < 3`, `margin > 85`, `jobs.figures().ready > 20`. It is looked at when one of
these is written, so a new day alone begins nothing: that is a [`schedule`](ch11-03-watchers.md). The run
that writes looks right after it, and begins what there is to begin. What a person changed (`leash notes . shop set mugs 2`) is seen by
`leash serve` within a second, or by the next `leash tick`. If the machine stops between the write and the run, the run
is owed and begins later, once.

A run that `on change` begins may change something in turn. Where that comes round to the first again, the compiler refuses it, unless the
workflow says how deep it may go, with [`depth:`](ch11-01-signals.md#what-the-compiler-refuses):

```text
main.leash:4:10: workflow `a` begins itself by what it changes (`on change`): it would never end (a -> a). Say among the settings of one of them how many of it may begin one another, `depth: 4`, and with an `if` when nothing is written. What only goes on when something is not as it should be is a condition, `when shop.mugs < 3 as owner`
```

A `when` that puts right what it waits for is no such ring: it restocks, and the condition holds no more. One that does not is
stopped after 32 in a row.

### Hands on the queue

A queue is worked by runs, and looked after by its operator with these. One that says `for clerk, manager` is worked by people too:
[Work given to people](ch11-08-people.md#a-queue-that-people-work).

| | Command line | Server |
|---|---|---|
| queues, what is in each state, and the owner | `leash carried <program>` | `GET /carried` |
| the items of a queue, who handled each last, with history | `leash carried <program> <queue> [state]` (`overdue` and `aside` too) | `GET /carried/{queue}[?state=]` |
| hand work in from outside | `… <queue> add JSON [replacing] [until DATE] [due DATE] [expires MOMENT] [priority high]`; it expires as the queue says where it says nothing | `POST /carried/{queue}` `{"item": …, "until"?, "due"?, "expires"?, "priority"?, "reason"?, "replacing"?}`; any other field is refused |
| let go, make ready, close, drop | `… <queue> release\|ready\|drop ID`, `close ID done\|blocked [why]` | `POST /carried/{queue}/{id}/release\|ready\|close`, `DELETE /carried/{queue}/{id}` (or `/carried/{queue}`: every item of it, open and closed) |
| drop each item that is so, open or closed | `… <queue> drop --where 'kind == "old" && state == "ready"'` | `DELETE /carried/{queue}?where=…` |
| take, pass on, note, by a person of a queue `for` them | `… <queue> take ID`, `pass ID NAME`, `note ID "…"`, with `--as` and `--who` | `POST /carried/{queue}/{id}/take\|pass\|note` |

An item that a run holds is closed by the operator only once it is released, so that two do not write over each other.

In a test, `expect fixes.first.state == "done"` reads the queue as a list of
its items, each with its fields and `id`, `state`, `by`, `attempts`, `failed`, `aside` and `reason`.

**How an item came here** is `received(j)`, in the loop that takes it: who put it on the queue, when, and by which signals and queues it came
([Where a signal has been](ch11-01-signals.md#where-a-signal-has-been-trail)).

## Work shared by several workflows

A desk that does one thing a day keeps its past in its notes and its
unfinished work in a queue. A business soon has more: several employees, each
with several routines. Two needs come with them. One employee's work is
better split into workflows that each do one thing, on their own schedule (the
events of the day, a daily triage, a weekly review), and those still share
one past. And work that several employees come across must have one owner,
with a way for the others to see where it stands.

### Notes several workflows keep

Notes declared at the top of a file, under a name, belong to no one
workflow. Every workflow that begins a run reads them by the name and the
note, `care.week`, and writes them with `note care.week = 0`:

*Listing 12-17: three workflows of one care desk, and what they keep together (main.leash)*

```leash
use roles { owner }

type Event { kind: Text, about: Text }

// What the care desk keeps, for every workflow of it.
notes care {
  last_run: Text = ""
  handled:  List<Text> = []
  week:     Int = 0
}

// The events of the day: what came in is counted for the week.
workflow on_events(events: List<Event> = []) -> Text {
  for e in events {
    if !care.handled.contains(e.about) {
      note care.handled += e.about
    }
  }
  note care.week += events.len
  return "{care.handled.len} handled in all"
}

// The daily triage.
workflow triage() -> Text {
  schedule cron "0 9 * * *" zone "Europe/Paris" as owner
  note care.last_run = today
  return "{care.handled.len} thread(s) handled so far"
}

// The weekly review, on its own schedule, reads what the others kept.
workflow weekly() -> Text {
  schedule cron "0 8 * * 1" zone "Europe/Paris" as owner
  let week = care.week
  note care.week = 0
  return "{week} event(s) this week; the last triage was on {care.last_run}"
}

test "the weekly review reads the week and starts it again" {
  given care.week = 12
  given care.last_run = "2026-12-14"
  run weekly() as owner
  expect result == "12 event(s) this week; the last triage was on 2026-12-14"
  expect care.week == 0
}
```

The events come in, the triage runs, and on Monday the weekly review reads
what both kept:

```bash
$ leash run . on_events events='[{"kind":"support.email","about":"t1"},{"kind":"support.email","about":"t2"}]' --journal runs/r1.jsonl
$ leash run . triage --journal runs/r2.jsonl
$ leash run . weekly --journal runs/r3.jsonl
#1    1             weekly           run.started         weekly by owner  plan 1d220e7cb1af…
#2    1             weekly           workflow.started    
#3    1.1           note_care.week   note.written        care.week = 0 -> now 0 (version 2)
#4    1             weekly           workflow.done       
#5    1             weekly           run.done            2 event(s) this week; the last triage was on 2026-12-15
-- done
"2 event(s) this week; the last triage was on 2026-12-15"
$ leash notes . care --runs runs
care  (shared: read by on_events, triage, weekly)
  last_run         = 2026-12-15   (version 1, written 2026-12-15 10:33:47Z by 1a27943f895-2f5-0)
  handled          = ["t1","t2"]   (version 2, written 2026-12-15 10:33:47Z by 1a27943f88a-2f4-0)
  week             = 0   (version 2, written 2026-12-15 10:33:47Z by 1a27943f8a5-2f6-0)
```

Shared notes are notes in all else, held to the same rules:

- A run reads the sets its workflow uses as it begins, and they go on its
  first line, under `shared`, with the version of each note; a workflow that
  uses none reads none. A run played again reads them from there.
- Two runs that write the same note are told of each other, whichever
  workflows they are runs of: `note care.week = 0` fails, on record, if
  another run wrote `care.week` since this one read it; `+=` adds to what is
  there.
- Each write is a line `note.written`, untrusted text is refused unless the
  note says `untrusted`, and the `policy` keeps and redacts them as it does
  a workflow's own.
- A workflow that keeps [one run for each](ch11-07-one-for-each.md) keeps its own notes for each; a
  shared set is one for all of them.
- `leash notes <program> care`, `GET /notes/care` and `PUT
  /notes/care/{name}` show and edit them; `given care.week = 12` and `expect
  care.week == 0` in a test.
- A workflow that another `run`s may use them too: it reads them as it
  begins, on a line `notes.read`. (It may not keep notes of its own.)
- The set's name is a name of the program: no workflow, queue, figure, signal, input or note may
  have it.

### The data of one case: `per run`

What is known of a claim grows as it is handled, and every part of the handling asks after it. Handed from
workflow to workflow, as inputs and results, it is written out again at each step. `per run` after the name
of the set gives each run its own, and all the workflows it plays have the same before them:

*Listing 12-17b: one claim, whoever handles it (main.leash)*

```leash
use roles { owner, adjuster }

// What is known of this claim, for every part of its handling.
notes claim per run {
  stage: Text = "received"
  found: List<Text> = []
}

workflow inspect(part: Text) -> Text {
  ask adjuster -> seen: Text { label: "What is broken?"  show: part }
  note claim.found += "{part}: {seen}"
  return seen
}

workflow decide() -> Bool {
  ask adjuster -> pay: Bool { label: "Pay for this?"  show: claim }
  note claim.stage = if pay { "paid" } else { "refused" }
  return pay
}

main(parts: List<Text>) -> Text {
  parallel {
    for p in parts { run inspect(p) -> seen }
    workflow warn() -> told: Bool {
      wait until claim.found.len >= 2 timeout 30d
      say "a large one: {claim.found.join(", ")}"
      return true
    }
  }
  run decide() -> paid
  return "{claim.stage}, after {claim.found.len} part(s)"
}

test "every part of the handling has the same claim before it" {
  run main(parts: ["roof", "wall", "door"]) as owner
  answer seen when part == "roof" with provide "two tiles" as adjuster
  answer seen when part == "wall" with provide "a crack" as adjuster
  answer seen when part == "door" with provide "nothing" as adjuster
  answer pay with provide true as adjuster
  expect said "a large one: roof: two tiles, wall: a crack"
  expect claim.stage == "paid"
  expect result == "paid, after 3 part(s)"
}
```

- A run begins with the notes as they are declared, and nobody else reads or writes them: not the next run,
  and not one it begins with `spawn` or `begin again`, which are cases of their own and are given what they need.
- Every workflow it plays, by `run` or as a tool of an agent, reads them as they stand when it begins, and
  what it wrote is read after it. Branches read their own while they are side by side, and two that write one
  note fail, in a test too, unless each does it inside a `hold`. `+=` adds up what
  all of them write, and `wait until` waits for what another writes, as `warn` does here.
- They are on the run's journal and on no board. A run that is played on in another process goes on with
  them, `leash status RUN.jsonl` shows them (`notes`, in JSON), and a [fork](ch15-01-runs.md) has them
  as they stood at its step.
- They need no lock and no `given`, and begin no run by `when` or `on change`: the compiler says so.

What the program is to know of a customer from one case to the next is a [memory](ch12-01-memory.md).

### Whose work it is: `owned by`

`owned by` gives a queue an owner: an agent, the employee whose workflows do
that work. A workflow run by another agent may hand work over (`add`,
`defer`), but not take it, close it, or begin when it is ready:

*Listing 12-18: one employee taking another's reviews (main.leash)*

```leash,fails
use roles { owner }

agent reputation { provider: http  url: "http://agent.invalid" }
agent community { provider: http  url: "http://agent.invalid" }

type Review { id: Text, stars: Int }

queue reviews: Review by id owned by reputation

workflow sweep() -> Text {
  agent: community
  for r in reviews.ready {
    close reviews r done "answered"
  }
  return "swept"
}
```

```text
main.leash:12:12: `take reviews` takes the items of `reviews`, which `reputation` owns, and workflow `sweep` is run by community: hand the work over with `add` or `defer`, and let `reputation` take it, or read where it stands with `let s = reviews.status(key)`
main.leash:13:5: `close reviews` closes the items of `reviews`, which `reputation` owns, and workflow `sweep` is run by community: hand the work over with `add` or `defer`, and let `reputation` take it, or read where it stands with `let s = reviews.status(key)`
```

The owner is an agent rather than a workflow because one employee's work is
often several workflows, and any of them may take it. A person, on the
command line or on the server, is not held to it.

### Where an item stands: `status`

`let s = reviews.status(key)` reads one item by its key, without taking it.
`s` is a `Carried`: `s.state` is one of `"none"` (the queue does not have
it), `"ready"`, `"deferred"`, `"taken"`, `"done"` and `"blocked"`; `s.by` is
the workflow whose run took it, closed it or carried it last; `s.owner` is
the queue's owner; `s.reason` and `s.attempts` are what a taken item says.
Another employee can then leave what is someone else's, and hand over what
is nobody's:

*Listing 12-19: handing over what nobody has (main.leash)*

```leash
use roles { owner }

agent reputation { provider: http  url: "http://agent.invalid" }
agent community { provider: http  url: "http://agent.invalid" }

type Review { id: Text, stars: Int }

// The reputation manager's work: its workflows take and close reviews.
queue reviews: Review by id owned by reputation

workflow triage() -> Text {
  agent: reputation
  for r in reviews.ready {
    close reviews r done "answered"
  }
  return "triaged"
}

// The community manager comes across reviews too. It hands them over, and
// says where each stands.
workflow sweep(found: List<Review> = []) -> Text {
  agent: community
  for r in found {
    let s = reviews.status(r.id)
    if s.state == "none" {
      add reviews r "found under a video"
      say "{r.id}: handed to {s.owner}"
    } else {
      say "{r.id}: {s.state}, by {s.by}"
    }
  }
  return "{found.len} seen"
}

test "a review nobody has is handed over" {
  run sweep(found: [Review { id: "r1", stars: 2 }]) as owner
  expect done
  expect reviews.first.state == "ready"
}
```

The community manager hands `r1` over, the reputation manager answers it,
and the next sweep sees that, and hands over only `r2`:

```bash
$ leash run . sweep found='[{"id":"r1","stars":2}]' --journal runs/r1.jsonl
$ leash run . triage --journal runs/r2.jsonl
$ leash run . sweep found='[{"id":"r1","stars":2},{"id":"r2","stars":1}]' --journal runs/r3.jsonl
#1    1             sweep            run.started         sweep by owner  plan d838c8192756…
#2    1             sweep            workflow.started    
#3    1             sweep            loop.expanded       2 x r
#4    1.1[0]        look_reviews[0]  queue.looked        reviews r1: done (by triage)
#5    1[0]          sweep            branch.taken        s.state == "none"  (else branch)
#6    1.4[0]        say[0]           said                r1: done, by triage
#7    1.1[1]        look_reviews[1]  queue.looked        reviews r2: none
#8    1[1]          sweep            branch.taken        s.state == "none"  (then branch)
#9    1.2[1]        add_reviews[1]   queue.put           reviews r2: ready
#10   1.3[1]        say[1]           said                r2: handed to reputation
#11   1             sweep            workflow.done       
#12   1             sweep            run.done            2 seen
-- done
"2 seen"
$ leash carried . --runs runs
reviews          1 ready, 1 done   (owned by reputation)
```

Each look is a step, a line `queue.looked` with what it answered: a run
played again reads that line and decides as it did. It is written with `let`
and nothing else on the right, so that each look is one line on record.

### Work items: priority, due, next, evidence

An item is more than a value waiting. `add` and `defer` may say, on the same
line, how urgent it is, when it is due, who is to do it, at what stage it is and
what is to be done next; `close` may say what proves it is done:

```leash,fragment
add fixes f "found" priority high due in 2d assign ops next "repair it"
close fixes f done evidence "repaired {f.store}"
mark fixes f stage "waiting for parts" next "call the supplier"
```

`priority` is one of `urgent`, `high`, `normal` (the default) and `low`.
`due` is a date (`due "2026-12-20"`), or a time from now (`due in 2d`).
`assign` writes a name on it, an agent (`ops`), a role (`manager`) or a person (`assign "ana"`): it is there to be
read (`f.assignee`), and keeps nobody else from taking the item. A queue that is one agent's is [`owned by`](#whose-work-it-is-owned-by) it.
`mark` changes them later, without taking the item. `evidence` is a text, or,
with `evidence Photo` on the queue (`queue fixes: Fix by store evidence
Photo`), a value of that type, checked as any other. Each is on record: the
history of the item says who set it, in which run.

A workflow reads them on the item it took: `f.priority`, `f.due`,
`f.assignee`, `f.stage`, `f.next`, `f.evidence`, `f.reopened`, `f.overdue`.
`q.ready` gives the items in the order they are to be done: the urgent first,
then the ones due first, then the oldest. An item past its date is
`overdue` (`leash carried` writes `OVERDUE`); an item closed and then put
again counts `reopened`.

Two more clauses say a [signal](ch11-01-signals.md), once. `due in 2d else emit late(f)` says it when the item is due and still
open; `then emit mended(f)` when it is closed, by a run or by a person. A workflow that listens begins, and a run that waits for the
signal goes on.

### Until when: `expires`

Some work is worth nothing later: a code that is good for ten minutes, a table held until eight. `expires` says until when an
item is for anybody:

*Listing 12-36: what nobody took in time (main.leash)*

```leash
use roles { owner, driver }

type Ride { id: Text, from: Text }
queue rides: Ride by id expires in 2h to missed
queue missed: Ride by id
signal unserved: Ride

workflow ask_for(ride: Ride, hurry: Bool = false) -> Text {
  if hurry {
    add rides ride expires in 10m else emit unserved(ride)
  } else {
    add rides ride
  }
  return ride.id
}

test "nobody came within ten minutes" {
  run ask_for(ride: Ride { id: "R1", from: "station" }, hurry: true) as owner
  later 11m
  expect rides.first.state == "blocked"
  expect rides.first.reason == "expired"
  expect missed.first.state == "ready"
  expect emitted unserved 1 times
}

test "without a hurry it has two hours" {
  run ask_for(ride: Ride { id: "R2", from: "station" }) as owner
  later 1h
  expect rides.first.state == "ready"
  expect missed.len == 0
}
```

An item that nobody has in hand at that moment is closed, `blocked`, with the reason `expired`. What follows `else` is said
once: `notify owner "..."`, `emit unserved(ride)`, or both. One that a run or a person holds then is left to them.

The time may be worked out: `expires in ride.minutes * 1m`. On the queue, `expires in 2h` is said of every item that says no time of its own. `to missed` puts what has expired in another
queue of the same items, where a person or another workflow finds it. `mark rides r expires in 1h` gives an item more time.

`due` is the other time: a day by which it should be done. Past its `due` an item is late, and still to be done; past its
`expires` it is nobody's.

### Handing over, with terms: `hand`

`hand` gives an item to another queue, and says by when it is to be taken and
by when done:

```leash,fragment
hand fixes f to pricing within 1d done within 3d else notify owner "pricing did not take {f.store}"
```

The item is closed in `fixes` (its stage is `handed to pricing`) and put in
`pricing`, with the terms. It is accepted when a workflow of the receiver
takes it, not before. If a day passes and nobody has, the board says so,
once: the item is `escalated`, made `urgent`, and the role is told. With `else emit late(f)`, beside the
`notify` or in its place, a signal says so to the program: the run that handed it over can wait for that, and do
otherwise. So it goes when the item was taken and is not closed `done within` its time. `leash serve`, `leash tick` and the next
`take` look at the terms, and in a test `later` does. What the item had goes with it: its priority, its date, its stage, what is to be
done next and its evidence. The receiver may also say no:

```leash,fragment
refuse pricing p "the outlet sets its own prices"
```

The item is `blocked` in `pricing`, and the one it came from is open again in
`fixes`, `reopened`, with the reason as its stage. The sender reads where its
work stands with `let s = pricing.status(f.store)`: `s.handed_by`,
`s.accepted`, `s.accept_by`, `s.done_by`, `s.escalated`, `s.refused`.

### Several hands: `helped by`, and `at most N taken`

An owner is one agent; others may help. `helped by care, sales` lets their
workflows add evidence and a comment to an item with `mark`, and read where
it stands, and hand items in with `add`; they may not take an item, close it,
or change its priority, its date or who has it. `at most 2 taken` lets no
more than two items of the queue be taken at once: a `take` over the limit
takes what is left of it, and the rest stay ready.

*Listing 12-20: fixes with a priority, a date and a proof; a handoff with terms; a helper (main.leash)*

```leash
use roles { owner }

agent ops { provider: http  url: "http://agent.invalid" }
agent pricer { provider: http  url: "http://agent.invalid" }
agent care { provider: http  url: "http://agent.invalid" }

type Fix { store: Text, problem: Text }

queue fixes: Fix by store owned by ops helped by care at most 2 taken
queue pricing: Fix by store owned by pricer

workflow desk(scan: List<Fix> = []) -> Text {
  agent: ops
  for f in scan {
    add fixes f "found on the morning scan" priority high due in 2d next "repair it"
  }
  for f in fixes.ready {
    if f.problem == "price" {
      hand fixes f to pricing within 1d done within 3d else notify owner "pricing did not take {f.store}"
    } else {
      close fixes f done evidence "repaired {f.store}"
    }
  }
  let w = fixes.figures()
  return "open {w.open}, overdue {w.overdue}, reopened {w.reopened}"
}

workflow price() -> Text {
  agent: pricer
  for p in pricing.ready {
    if p.store == "outlet" {
      refuse pricing p "the outlet sets its own prices"
    } else {
      close pricing p done evidence "price list sent to {p.store}"
    }
  }
  return "priced"
}

workflow helper(f: Fix) -> Text {
  agent: care
  mark fixes f comment "the customer called again" evidence "call log 12"
  let s = fixes.status(f.store)
  return "{s.state} {s.priority}, {s.responsible} has it"
}

test "urgent first, at most two taken, a price handed on" {
  run desk() as owner
  clock "2026-12-15T10:00:00Z"
  given queue fixes has [
    { store: "a", problem: "x" },
    { store: "b", problem: "price", priority: "urgent" },
    { store: "c", problem: "y", due: "2026-12-14" },
  ]
  expect done
  expect fixes.filter(x => x.store == "a").first.state == "ready"
  expect fixes.filter(x => x.store == "b").first.stage == "handed to pricing"
  expect pricing.first.accepted == false
}

test "a handoff not taken in a day escalates, once" {
  run desk(scan: [Fix { store: "z", problem: "price" }]) as owner
  clock "2026-12-15T10:00:00Z"
  later 2d
  expect done
  expect pricing.first.escalated == true
  expect pricing.first.history == ["handed in", "escalated"]
}

test "a refusal goes back, reopened" {
  run price() as owner
  given queue fixes has [{ store: "outlet", problem: "price", state: "done" }]
  given queue pricing has [{ store: "outlet", problem: "price", handoff: { from: "fixes", by: "desk" } }]
  expect done
  expect fixes.first.state == "ready"
  expect fixes.first.reopened == 1
}
```

`given queue fixes has [...]` puts items in a queue before the run: the
fields of the type, and those of the board (`state`, `priority`, `due`,
`assignee`, `stage`, `next`, `evidence`, `reopened`, `handoff`). A `later`
after the run moves the clock on and lets the board look at its terms again:
that is how a test sees an escalation. `expect` reads the items with what the
board keeps on them: `history` is the list of what happened to each, by name.

A desk that found two fixes, and a helper that added a call to one:

```bash
$ leash run . desk scan='[{"store":"north","problem":"price"},{"store":"south","problem":"fridge"}]' --journal runs/r1.jsonl
$ leash run . helper f='{"store":"north","problem":"price"}' --journal runs/r2.jsonl
$ leash carried . pricing --runs runs
owned by pricer: only the workflows it works in take or close these
north            ready     normal  (pricer) attempts 0  by desk    last: handed by desk
    handed by desk from fixes, to take by 2026-12-16 11:28:41Z, to finish by 2026-12-18 11:28:41Z
    2026-12-15 11:28:41Z handed in 1a279763c7f-7a90-0: handed by desk
```

### Work figures: `figures()`

The history of the items says how the work goes. `let w = fixes.figures()`
gives a `CarriedFigures`: how many items are `open`, `ready` (and of each priority: `ready_urgent`,
`ready_high`, `ready_normal`, `ready_low`), `taken`,
`done`, `blocked`, `overdue`, `reopened`, `escalated` and `handed_in`, and
the mean minutes from put to taken (`take_minutes`), to closed
(`close_minutes`) and from handed to accepted (`accept_minutes`). It is a
step: the run plays again with the figures it read. `leash carried <program>
--figures` and `GET /carried/figures` give them per queue and per owner, and
how long approvals waited (by agent and by role, how many went to a backup,
how many were not answered in time), read from the journals.

## All of it, or none: `together`

Each `add`, `close` and `note` above is kept by itself. That is enough where a run that stops goes on later: it does the rest
then. It is not enough where another run must never see half of it, or where the second change may be refused after the first is
kept. `together` keeps what its steps write as one change, and says its signals only then:

*Listing 12-37: an order packed, whole (main.leash)*

```leash
use roles { owner, clerk }

type Order { id: Text, sku: Text, count: Int }
type Parcel { id: Text, order: Text }
queue orders: Order by id
queue parcels: Parcel by id
notes shop { left: Int = 10 }
signal packed: Order

workflow pack() -> Int {
  done = for o in orders.ready {
    ensure o.count <= shop.left else "only {shop.left} left"
    let parcel = uuid()
    together {
      close orders o done
      note shop.left -= o.count
      add parcels Parcel { id: parcel, order: o.id }
      emit packed(Order { ...o })
    }
    yield parcel
  }
  return done.len
}

workflow label(o: Order) -> Text {
  on signal packed as clerk
  return "To {o.id}: {o.count} x {o.sku}"
}

test "one order" {
  given queue orders has [{ id: "A7", sku: "lamp", count: 2 }]
  run pack() as owner
  expect result == 1
  expect shop.left == 8
  expect orders.first.state == "done"
  expect parcels.first.order == "A7"
  expect begun label 1 times
}
```

Another run finds the order open and ten lamps left, or the order closed, eight left and a parcel to send; it finds nothing in
between. If one step is refused, because the item is no longer this run's or another run has written the note since, none of
it is kept, no signal goes out, and the block fails and names the step. Put a [`try`](ch10-01-on-fail.md) around it to begin
again:

```leash,fragment
try {
  let left = shop.left - o.count
  together {
    close orders o done
    note shop.left = left
  }
} on fail { retry 3 backoff 1s }
```

In the block stand the steps that write to the board or say something: `add`, `defer`, `close`, `mark`, `hand`, `refuse`, `note`
of shared notes and of a workflow's own, and `emit`; and `let`, `if` and `for` around them. A tool, an agent or a person cannot
be taken back in this way, so a `call`, a `task` or an `ask` in the block is refused: do it before, and write what came of it in
the block. For what a tool did, there is [`undo`](ch10-03-undo.md); alone under a `note`, an `add` or a `together`,
[it puts back what they changed](ch10-03-undo.md#what-leash-keeps-it-puts-back-undo-alone) when the workflow fails later on.

A run that stops right after the change goes on, finds that it was kept, and says the signals that were still to be said. They
are said once, also where the run was cancelled in that moment. The journal has the line `together.kept`, then a line for each
step.

## A result used again: `reuse`

Some work is the same from one run to the next: the same product page read
again, the same sentence translated, the same question sorted. A task that
says `reuse:` asks its agent once, and gives the result to every run that
would have asked the same thing, for as long as it says:

```leash
use roles { owner }

agent translator { provider: anthropic  model: "claude-haiku-5-5" }

workflow main(lines: List<Text>, language: Text) -> List<Text> {
  agent: translator
  let out = for line in lines {
    task translate -> said: Text {
      goal: "Say this in {language}: {line}"
      reuse: 90d
      ensure said.len <= line.len * 2 + 20 else "about as long as the line"
      on fail { retry 1  notify owner "a line was not translated" }
    }
    yield said
  }
  return out
}

test "a line said twice is translated once" {
  run main(lines: ["Hello", "Goodbye", "Hello"], language: "French") as owner
  task translate when line == "Hello" returns "Bonjour"
  task translate when line == "Goodbye" returns "Au revoir"
  expect result == ["Bonjour", "Au revoir", "Bonjour"]
  expect event task.reused
}
```

"The same" is strict. The task's own words, the model and its settings, every
value the goal or a check reads, the passages a `knows:` found: change any of
them, and the agent is asked. The checks the engine computes are looked at
again on the result it finds, so a rule you tighten holds for old results too.

The last 1000 results of each task are kept. `reuse: 90d at most 200` says another number, up to
10000; the oldest go first.

The compiler refuses `reuse:` where a result is not all the task gives. A
task offered a tool that sends or books something would not do it the second
time; give that to a `call` step after the task. A task that reads a
`memory` people may ask to have erased cannot keep a copy of what it made of
it.

```bash
$ leash reuse . --runs runs            # what is kept, from which run, until when
$ leash reuse . clear translate        # forget it: the next run asks
```

## How long it is all kept

The `policy` says how long notes and closed items are kept, as it does for
journals:

```leash,fragment
policy {
  keep notes 180d        // a note nobody has written for this long is cleared
  keep carried 30d       // an item is dropped this long after it was closed
  redact emails after 7d
}
```

`leash prune`, and `leash serve` every hour, carry this out. Open work
(ready, deferred or taken) is never dropped or scrubbed: it is the work
itself.

The next section, [Locks and unique ids](ch12-04-locks.md), is about runs that
meet: how one of them does something while the others wait.
