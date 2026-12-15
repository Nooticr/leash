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
workflow reads another's. What workflows share goes through a figure, a
signal or a queue.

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
```

- `note last_run = "{today}"` sets the note.
- `note runs += 1` adds to a number; `note seen += store` appends to a list
  (an item, or a whole list).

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
  seen               (not written yet: it is what the program says it starts as)
```

On a server: `GET /notes/{workflow}`, `PUT /notes/{workflow}/{name}` and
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
| `defer fixes f until 2027-01-04` | carries it, ready on that date (or a moment) |
| `defer fixes f until connected(f.store)` | carries it, ready when a `rule` holds, asked each time a run looks |
| `for f in fixes.ready limit 20 { … }` | takes what is ready, oldest first, at most 20, and loops over it |
| `close fixes f done` | ends the item |
| `close fixes f blocked "why"` | ends it, saying why it could not be done |

`add` and `defer` may end with a reason, a text, as here. Inside the loop, `f`
has the fields of `Fix` plus two the queue keeps: `f.attempts`, how many
times a run has taken it (counting this one), and `f.reason`, the last reason
anyone gave. The desk uses them to give up on a fix after three tries.

A `rule` named by `defer … until` may `check` a tool: it is how the
application's own data decides when work is ready. [`examples/carried`](https://github.com/nooticr/leash/tree/main/examples/carried/)
defers each fix `until connected(f.store)`, a rule that asks the shop's API
whether the store is connected.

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
when the run ends (done, failed or cancelled), ready again, with its attempts
one more and the reason on its history. A run parked on a `wait` or a
question keeps what it took. A run that died without ending holds its items
until it is resumed, or until a person says `leash carried <program> fixes
release ID`.

No step reads a queue except by taking what is ready, so no run decides on a
list another run is changing:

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
main.leash:5:12: `fixes` is read before anything produces it
```

### Work that begins a run: `on ready`

`on ready fixes as ops`, in the desk, makes a run begin, as `ops`, when the
queue has an item ready: added, deferred to a moment that came, or made ready
from outside. `leash serve` looks every ten seconds, and begins one unless a
run it began that way is still going. An item taken three times without
being closed no longer begins runs by itself, so a failing run does not
begin itself without end. An item waiting on a rule does not begin a run,
since a rule is asked by a run; the application says when it holds, with
`POST /carried/fixes/ID/ready`.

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

### Hands on the queue

| | Command line | Server |
|---|---|---|
| queues, and what is in each state | `leash carried <program>` | `GET /carried` |
| the items of a queue, with history | `leash carried <program> <queue> [state]` | `GET /carried/{queue}[?state=]` |
| hand work in from outside | `… <queue> add JSON [until DATE]` | `POST /carried/{queue}` |
| let go, make ready, close, drop | `… <queue> release\|ready\|drop ID`, `close ID done\|blocked [why]` | `POST /carried/{queue}/{id}/release\|ready\|close`, `DELETE /carried/{queue}/{id}` |

In a test, `expect fixes.first.state == "done"` reads the queue as a list of
its items, each with its fields and `id`, `state`, `attempts` and `reason`.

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

## Summary

The chapter in a few lines: a program keeps what it learns of each subject
in a **memory**, the turns of a conversation in a **session**, the text it
answers from as **knowledge**, a workflow's own past in **notes**, and
unfinished work in a **queue**. Each is typed, each read and write is on the
journal with a version, and none lets two runs overwrite each other in
silence. A run played again reads what it read the first time.

The next chapter, [Modules and workspaces](ch13-00-modules.md), splits a
program into files, and joins several programs into one organisation.
