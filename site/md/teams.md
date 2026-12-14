## Teams and signals

Several workflows work towards one goal. One says what happened, others begin because of it. Agents never talk to each other.

### A team

A team is the workflows of one program. Each has its own job, its own agent, its own plan, and each run is guaranteed as any run is. Three things make them a team: signals, figures and a goal.

_Diagram: Signals begin runs. Figures are the shared state. Nothing else passes between workflows, and all of it is typed and on record._

_examples/company_

```leash
signal signup_spike: Spike

team {
  goal: "More people signing up, on a platform that stays up"
  metric signups_this_week: Int = 0
  metric open_incidents:    Int = 0
  target signups_this_week >= 500
  target open_incidents == 0
}

// in one workflow
post signups_this_week += stats.signups
if stats.signups > 100 { emit signup_spike(Spike { day: stats.day, signups: stats.signups }) }

// in another
workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing
  …
}
```

- **Signals.** `emit name(value)` says that something happened. Every workflow with `on signal name as role` begins a run of its own, with the value as its first input. The emitter does not wait. The compiler checks what is emitted and what each listener expects. A ring of signals does not compile.
- **Figures.** `metric`s are an `Int`, a `Text` or a `Bool`. `post name = value` sets one, `post name += value` adds to it. A post is applied once, whatever is retried.
- **The goal.** Every agent is told the team's `goal`, the `target`s, and where the figures stand.

_from outside_

```sh
leash emit examples/company signup_spike --as owner --value '{"day": "Thursday", "signups": 120}'
leash team examples/company --runs runs/     # the goal, figures, targets and runs
```

### wait for signal

A run can wait for one signal that belongs to it. It is parked on its journal: no process holds it.

_wait for signal_

```leash
signal customer_replied: Reply

task write_to_customer -> note: Text { … }
wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
// `reply` is a Reply, or none when the three days went by
```

_Diagram: A run parked and woken. What came before the wait is read back from the journal, not done again._

- The `timeout` is 1 second to 90 days and is written as a moment on the journal.
- A signal reaches a run once, however often the run is played. Its own id (`--id`, the body's `id`, or `Idempotency-Key`) makes a retried delivery one signal.
- `wait 3d` parks the same way. A wait of an hour or less is slept through by the process; a longer one, up to 90 days, is parked.

### gather, at most, skip

_events that do not flood_

```leash
workflow triage(batch: List<Review>) -> Text {
  on signal review_received as owner gather 2m at most 6 per hour skip r when r.stars >= 4
  …
}
```

`skip … when` is read for each signal before anything else: no model, tool or person is asked. `gather 2m` keeps signals and, once the first has waited two minutes, begins one run given the list.

### watch

_a watcher that costs no model_

```leash
watch r: Review in list_reviews() every 10m as owner by r.id from now emit review_received(r)
```

A `watch` is a workflow of its own. It calls the tool, reads each item's key with `by`, compares the keys with those it has seen, and tells each new item with `emit`. `from now` (the default) only notes what is there on the first look; `from start` tells everything. `every` is 1 minute to 1 day.

### follow

_follow a tool until a condition holds_

```leash
follow get_pr(id: pr.id) -> now: Pr every 30m for 2d until now.checks == "green"
       wake on pr_updated as u where u.id == pr.id {
  say "still {now.checks}"
}
```

The tool is called at once, then after each interval, until the condition holds or the two days are over. Between looks the run is parked; with `wake on`, a signal that fits brings the next look forward.
