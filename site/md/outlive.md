## What outlives a run

A run reads its inputs and its journal. Two things carry across runs: a workflow's notes, and work that was not finished.

### Notes

A workflow that begins a run may declare `notes`. Each is typed, read by its name like an input, and written with `note name = value`. A number or a list can be added to with `+=`.

_notes in a workflow_

```leash
workflow desk(scan: List<Fix> = []) -> Text {
  on ready fixes as ops
  notes {
    last_run: Text = ""                  // its type, and what it is before any run has written it
    themes:   List<Text> = []
    runs:     Int = 0
  }
  say "run {runs + 1}; the last was {last_run}"
  …
  note last_run = today
  note runs += 1
}
```

- Read at the start and recorded: a run played again reads its own first line, not the store.
- Each `note` step is one transaction, written once.
- Two runs at once: `note x = v` writes only if the note is still at the version this run last read. Otherwise the step fails and says who wrote it. `note x = v anyway` writes over it, and `note x += v` is applied to what is there.
- A note is at most 64 KB as JSON. No workflow reads another's notes; what they share goes through a figure, a signal or a queue.

### Carried work

A `queue` carries items that were not finished and must not be forgotten or found a second time. Each item is named by a field, so the same store is the same item whichever run finds it.

_a queue_

```leash
queue fixes: Fix by store                // `store` names an item
rule connected(store: Text) = check store_status(store: store) == "connected"

for f in scan {
  defer fixes f until connected(f.store) "waiting for the store"
}
for f in fixes.ready limit 20 {
  if f.attempts > 3 {
    close fixes f blocked "tried {f.attempts - 1} times; last: {f.reason}"
  } else {
    call repair(store: f.store, problem: f.problem) -> out: Text
    close fixes f done "repaired: {out}"
  }
}
```

- `add fixes item`: Carries the item, ready at once.
- `defer fixes item until 2027-01-04`: Ready on that date. Also `for 1d`, or `until connected(item.store)` when a rule holds.
- `for f in fixes.ready { … }`: Takes what is ready, oldest first (`limit N`: at most N). Two runs never take the same item.
- `close fixes f done`: Ends the item. `blocked "why"` ends it and says why.

An item a run does not close is let go as the run ends, ready again with its attempts one more. `on ready fixes as ops` begins a run when an item is ready; `leash serve` looks every ten seconds.

### Showing, editing, keeping

```sh
leash notes   <program> [workflow]
leash notes   <program> <workflow> set NAME JSON
leash carried <program>                       # queues, and what is in each state
leash carried <program> fixes release ID
```

_how long things are kept_

```leash
policy {
  keep notes 180d        // a note nobody has written for this long is cleared
  keep carried 30d       // an item is dropped this long after it was closed
  redact emails after 7d
}
```

What is still open (ready, deferred or taken) is the work itself, and is never dropped by `redact`.
