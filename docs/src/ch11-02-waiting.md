# Waiting

Some work has to wait: three days for a customer to answer, a week before a
reminder, until the bank says a refund is paid. A program that waits by
keeping a process asleep loses the wait when the machine restarts, and holds
memory for days for nothing. In Leash a long wait **parks** the run: the
moment it ends, or the signal it waits for, is written on its journal, the
process ends, and the run is played on from the journal when the time comes.
Nothing is held in memory, and a restart changes nothing.

This section follows one customer through three forms of waiting: a fixed
wait, a wait for their answer, and, on the side of the listeners, the
waiting that turns a flood of signals into a few runs.

## A fixed wait: `wait`

*Listing 11-8: a follow-up three days later (main.leash)*

```leash
use roles { owner }

main(customer: Text = "Ana") {
  say "A note to {customer} about their order"
  wait 3d
  say "A gentle follow-up to {customer}"
  return "followed up"
}
```

The form is `wait <duration>`: `30s`, `5m`, `1h`, `3d`, up to 10 years. A
real program would have tasks where the two `say` steps are; they are left
out so that the program runs with no model.

```bash
$ leash run . --journal r.jsonl
```

```text
#1    1             main             run.started         main by owner  plan cdd351361a56…
#2    1             main             workflow.started    
#3    1.1           say              said                A note to Ana about their order
#4    1.2           wait             wait.started        for 3d
-- waiting: a `wait` until 2026-12-17 19:45 UTC; `leash serve` goes on with it then, or play it again with `leash run <program> --journal r.jsonl`
```

The process has ended; the run has not. The journal holds the moment the wait
ends (`wait.started`, with `until`). Asked where it stands:

```bash
$ leash status r.jsonl .
```

```text
plan cdd351361a56   run: waiting   4 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
```

Played again before its moment, the run reads its journal, finds the wait
still running, and parks again, asking nobody and calling no model:

```bash
$ leash run . --journal r.jsonl
```

```text
-- resuming: 4 event(s) already in the journal
-- waiting: a `wait` until 2026-12-17 19:45 UTC; `leash serve` goes on with it then, or play it again with `leash run <program> --journal r.jsonl`
```

Three rules complete the picture:

- A wait of an hour or less is slept through by the process; a run killed
  while it waits waits only what is left. In a test it goes by at once, and the
  test's clock with it.
- `leash serve` knows the moment each of its parked runs goes on at, and plays
  the run when it comes. What came before the `wait` is read back
  from the journal, not done again.
- `on finalize` and `on error` do not play while a run is parked: it has not
  ended.

A wait is for the run that is already there, with the customer and the order
it holds. For something that recurs, every morning or every hour, a
`schedule` begins a new run each time ([Watchers and
follow-ups](ch11-03-watchers.md)). The compiler says so if you try to wait
too long:

*Listing 11-9: a wait of eleven years (main.leash)*

```leash,fails
use roles { owner }
main(thread: Text = "t-17") {
  wait 4000d
  return thread
}
```

```text
main.leash:3:3: `wait` takes up to 10 years (30s, 5m, 1h, 3d, 180d); for something that recurs, give the workflow a `schedule`
```

### A wait the run works out

How long is not always known when the program is written. `wait n * 6h` waits as many
times six hours as `n` says, and `wait until day` waits up to a day or a moment:

*Listing 11-10: two days before the guest arrives (main.leash)*

```leash
use roles { owner }

type Booking { guest: Text, arrives: Text, reminders: Int }

main(b: Booking = Booking { guest: "Ana", arrives: "2027-01-14", reminders: 2 }) {
  wait until b.arrives.add_days(-2)
  sent = for n in range(1, b.reminders) {
    say "Reminder {n} to {b.guest}"
    wait n * 6h
    yield n
  }
  return "{sent.len} reminders sent to {b.guest}"
}

test "two days before, then twice" {
  run main() as owner
  clock "2027-01-10T09:00:00Z"
  later 40h
  later 6h
  later 12h
  expect said "Reminder 2 to Ana"
  expect result == "2 reminders sent to Ana"
}
```

```text
ok    two days before, then twice  (13 events)
1 test(s), 0 failed
```

A day, `"2027-01-14"`, is its first minute where the program or the client is
([the zone](std/time.md)); a moment says its offset, `"2027-01-14T09:00:00Z"`. One that
has gone by is no wait at all: a guest who books the day before is reminded at once. What
was worked out is on the journal, so a run that is played again waits for the same moment,
even if the value it was worked out from has changed since. When the number itself is worked out, it
goes in parentheses: `wait (n + 1) * 6h`.

## Waiting for a signal

A fixed wait follows up whether or not the customer answered. Better: wait
for the answer, and follow up only if it does not come.

*Listing 11-11: waiting for the customer's reply (main.leash)*

```leash
use roles { owner }

type Reply { thread: Text, text: Text }

signal customer_replied: Reply

main(thread: Text = "t-17") {
  say "We wrote to the customer on thread {thread}"
  wait for signal customer_replied where reply.thread == thread timeout 3d -> reply
  let said = reply?.text ?? "no reply in three days"
  return said
}

test "the customer answers in time" {
  run main(thread: "t-17") as owner
  signal customer_replied(Reply { thread: "t-99", text: "not me" })
  signal customer_replied(Reply { thread: "t-17", text: "Thanks, it arrived." })
  expect done
  expect result == "Thanks, it arrived."
}

test "the customer never answers" {
  run main(thread: "t-17") as owner
  later 3d
  expect done
  expect result == "no reply in three days"
}

test "two days is not three" {
  run main(thread: "t-17") as owner
  later 2d
  expect waiting
}
```

The form:

```leash,fragment
wait for signal <signal> [where <condition>] timeout <duration> -> <name>
```

- `customer_replied` is the signal waited for, declared as in [the previous
  section](ch11-01-signals.md).
- `where reply.thread == thread` says which signals are this run's own.
  Inside the condition, `reply` (the name after `->`) is the signal's value,
  and every other name is the run's: here, the workflow's input `thread`.
  Many runs may wait on `customer_replied` at once, each for its own thread.
- `timeout 3d` is required, from 1 second to 10 years: no run is left waiting
  for ever. In a way of a `race`, which another way ends, it may be [left
  out](#waiting-for-one-thing-or-another). The run may work it out, from an
  input for example: `timeout days * 1d`.
- `-> reply` names the result, a `Reply?`: the signal's value, or `none` when
  the time ran out. The `?.` and `??` of the next line read it safely
  ([Optional values](std/optional.md)).

The tests show the three ways it can go. `signal customer_replied(…)` sends a
signal while the run waits: the first, for another thread, is not taken; the
second is. `later 3d` lets the time run out. `later 2d` does not, and the run
is still waiting.

```bash
$ leash test . --holes off
```

```text
ok    the customer answers in time  (7 events)
ok    the customer never answers  (7 events)
ok    two days is not three  (4 events)
3 test(s), 0 failed
```

Now for real. Start the run, keeping its journal in a folder:

```bash
$ leash run . --journal runs/r1.jsonl
```

```text
#1    1             main             run.started         main by owner  plan 1a3b8d885de4…
#2    1             main             workflow.started    
#3    1.1           say              said                We wrote to the customer on thread t-17
#4    1.2           reply            signal.waiting      
-- waiting: waiting for signal customer_replied (thread = t-17) until 2026-12-17 19:45 UTC; `leash emit` or `POST /signals` wakes it, `leash serve` looks at its time, or play it again with `leash run <program> --journal runs/r1.jsonl`
```

The run is parked, as for `wait 3d`. The line says `(thread = t-17)`: from the
`==` in the `where`, the engine wrote a *hint* on the journal, so that a
signal for another thread does not even wake this run. `leash status` shows
the same:

```bash
$ leash status runs/r1.jsonl .
```

```text
plan 1a3b8d885de4   run: waiting   4 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
1.2              ⏸ reply  waiting
waiting for signal customer_replied (thread = t-17) until 2026-12-17 19:45 UTC
```

The customer answers, and the application says so:

```bash
$ leash emit . customer_replied --as owner --value '{"thread":"t-17","text":"Thanks, it arrived."}' --runs runs
woke the run waiting for it: runs/r1.jsonl
```

The run is played on in a process of its own, whose output goes to
`runs/r1.wake.log`:

```text
-- resuming: 4 event(s) already in the journal
#5    1.2           reply            signal.received     
#6    1             main             workflow.done       
#7    1             main             run.done            Thanks, it arrived.
-- done
"Thanks, it arrived."
```

### Exactly once

A signal can wake a run and begin `on signal` listeners at the same time:
the two are independent. What matters for a waiting run is that it takes a
signal **once**, however often it is played:

- Signals are kept in an inbox, the folder `signals/` beside the journals,
  for seven days, one file per signal id.
- A run takes a signal by writing `signal.received`, with the signal whole,
  on its own journal. That line is the commit. A run killed before it takes
  the signal when played again; one killed after reads the signal from its
  journal and never asks the inbox again.
- A signal that arrived after the run was asked for, but before it reached its wait,
  is kept for it. One that came before that is not its own.
- What the run emits itself, it hears too, if a wait of its own comes after.
- One signal is taken by one wait of the run. Of two branches of a `parallel` that wait for the same, the first to wait has the
  first that comes, and the other goes on waiting: a `where` says which is whose.
- At the timeout, `signal.timeout` is written and the result is `none`. A
  signal that arrives after it is not taken.

`leash serve` plays a waiting run as soon as a signal fits it, and looks at all of its
runs when it starts, which covers signals that came while
the server was down.

### What the compiler refuses

A wait with no end:

*Listing 11-12: no timeout (main.leash)*

```leash,fails
use roles { owner }
type Reply { thread: Text, text: Text }
signal customer_replied: Reply
main(thread: Text = "t-17") {
  wait for signal customer_replied where reply.thread == thread -> reply
  return reply?.text ?? "none"
}
```

```text
main.leash:5:3: a wait for a signal has an end, so that the run is never left waiting for ever: `wait for signal customer_replied timeout 3d -> reply`
```

A condition that is not true or false:

*Listing 11-13: a `where` that is a text (main.leash)*

```leash,fails
use roles { owner }
type Reply { thread: Text, text: Text }
signal customer_replied: Reply
main(thread: Text = "t-17") {
  wait for signal customer_replied where reply.thread timeout 3d -> reply
  return reply?.text ?? "none"
}
```

```text
main.leash:5:36: `where reply.thread` is a Text: it must be true or false
```

And a result read as if it were always there, when the time may have run
out:

*Listing 11-14: forgetting the timeout's `none` (main.leash)*

```leash,fails
use roles { owner }
type Reply { thread: Text, text: Text }
signal customer_replied: Reply
main(thread: Text = "t-17") {
  wait for signal customer_replied where reply.thread == thread timeout 3d -> reply
  return reply.text
}
```

```text
main.leash:6:15: `.text` is read of a Reply?, which may be none: read it with `?.text`, say what stands for none with `??`, or `match` it
```

### Waiting for one thing or another

`timeout` is the one thing that can end a `wait for signal` besides its signal.
When a run waits for whichever of several things comes first (two signals, a
person's answer or a deadline, a tool or a word from the customer), each is a
way of a `race`: `race { wait for signal paid -> bill … } or { wait 30d … }`. The other way is
the end of the wait, so it needs no `timeout` of its own, and `bill` is there for certain. If
every way waits for a signal, one of them says a `timeout`. The run is parked just the same, and wakes on the first. [Side by
side, and whichever comes first](ch11-05-side-by-side.md) covers it.

## Signals that do not flood: `gather`, `at most`, `skip`

The listener's side has its own kind of waiting. A shop receives reviews one
by one. Begin a run with a model for each, and a busy afternoon becomes a
large bill, mostly spent on five-star reviews that need no answer. Three
words on `on signal` shape the flow:

*Listing 11-15: a listener that gathers, caps and skips (main.leash)*

```leash
use roles { owner }

type Review { id: Text, stars: Int }

signal review_received: Review

workflow triage(batch: List<Review>) -> Text {
  on signal review_received as owner gather 30s at most 6 per hour skip r when r.stars >= 4
  let worst = batch.min_by(r => r.stars)
  say "{batch.len} review(s) to answer; the worst: {worst?.id ?? "none"}"
  return "{batch.len} reviews"
}

test "three reviews arrive, two are worth a run" {
  run triage(batch: [Review { id: "r1", stars: 1 }, Review { id: "r2", stars: 3 }]) as owner
  expect done
  expect result == "2 reviews"
}
```

The full form of `on signal`:

```leash,fragment
on signal <signal> as <role> [gather <duration>] [at most <N> per hour] [skip <name> when <condition>] [urgent <name> when <condition>]
```

- **`skip r when r.stars >= 4`** is read first, for each signal, with the
  signal as `r`. A signal it holds for begins nothing: no model, tool or
  person is asked.
- **`gather 30s`** keeps the signals that arrive. Once the first has waited
  thirty seconds, one run begins with all of them, so the first input is a
  **list**: `batch: List<Review>`.
- **`at most 6 per hour`** counts the runs begun in the last hour. What
  arrives over the cap is not lost: it waits, and rides on the next run.

Three reviews arrive, one of them with five stars:

```bash
$ leash emit . review_received --as owner --value '{"id":"r1","stars":1}' --runs runs
triage: kept to be gathered; `leash tick` or `leash serve` begins the run when its window ends
$ leash emit . review_received --as owner --value '{"id":"r2","stars":5}' --runs runs
triage: skipped, its `skip` holds for this signal
signal review_received: nobody listens and no run waits for it now; it is kept for 7 days, for a run already begun that comes to wait for it
$ leash emit . review_received --as owner --value '{"id":"r3","stars":1}' --runs runs
triage: kept to be gathered; `leash tick` or `leash serve` begins the run when its window ends
```

`leash tick` begins the runs whose window has ended. Asked at once, it has
nothing to do:

```bash
$ leash tick . --runs runs
nothing to begin
triage: 2 signal(s) of review_received waiting for their window or for the hour's cap
```

Thirty seconds later:

```bash
$ leash tick . --runs runs
began triage as owner: runs/gather-triage-0945c7e322a8c010.jsonl
```

and the run's own log:

```text
#1    1             triage           run.started         triage by owner  plan 55997ab4faf6…
#2    1             triage           workflow.started    
#3    1.1           say              said                2 review(s) to answer; the worst: r1
#4    1             triage           workflow.done       
#5    1             triage           run.done            2 reviews
-- done
"2 reviews"
```

One run for two reviews, and none for the five-star one. `leash serve` does
the ticking by itself, every five seconds. A batch is written whole, once,
before its run begins, and the run's id is made from it: a process that
dies between the two leaves a batch the next look begins, and no signal is
ever in two batches. A signal waits at most a day to be gathered.

`at most` needs `gather`, since what is over the cap must ride on a later
run:

*Listing 11-16: a cap with nowhere to put the rest (main.leash)*

```leash,fails
use roles { owner }
type Review { id: Text, stars: Int }
signal review_received: Review
workflow triage(review: Review) -> Text {
  on signal review_received as owner at most 6 per hour
  return review.id
}
```

```text
main.leash:5:3: `on signal review_received ... at most N per hour`: what comes over the cap is gathered into the next run, so it needs `gather` (`gather 2m at most 6 per hour`)
```

And a workflow that gathers takes the list:

*Listing 11-17: gathering into a single value (main.leash)*

```leash,fails
use roles { owner }
type Review { id: Text, stars: Int }
signal review_received: Review
workflow triage(review: Review) -> Text {
  on signal review_received as owner gather 2m
  return review.id
}
```

```text
main.leash:5:13: `triage` gathers `review_received`: its first input must be the list of them, a List<Review>
```

`skip` alone needs nothing else: `on signal review_received as owner skip r
when r.stars >= 4` begins one run per review that is not skipped.

### What cannot wait: `urgent`

Gathering is right for routine work, and wrong for a site that is down: that
signal should not wait two minutes for others, nor for the hour's cap.
`urgent e when …` says which signals begin their run at once, alone:

*Listing 11-18: a listener with an urgent path (main.leash)*

```leash
use roles { owner }

type Event { kind: Text, about: Text }

signal site_event: Event

workflow watch_site(events: List<Event>) -> Text {
  on signal site_event as owner gather 2m at most 6 per hour urgent e when e.kind == "site.down"
  say "{events.len} event(s): {events.map(e => e.kind).join(", ")}"
  return "{events.len} event(s)"
}

test "the run is given what it gathered" {
  run watch_site(events: [Event { kind: "site.slow", about: "/" }]) as owner
  expect result == "1 event(s)"
}
```

```bash
$ leash emit . site_event --as owner --value '{"kind":"site.slow","about":"/cart"}' --runs runs
watch_site: kept to be gathered; `leash tick` or `leash serve` begins the run when its window ends
$ leash emit . site_event --as owner --value '{"kind":"site.down","about":"/"}' --runs runs
watch_site: urgent, its `urgent` holds for this signal: a run of its own begins at once
began watch_site as owner: runs/urgent-watch_site-7021a1701187ea1e.jsonl
$ leash tick . --runs runs
watch_site: 1 signal(s) of site_event waiting for their window or for the hour's cap
```

- The condition is read as `skip` is, after it, with the signal as `e` and
  nothing else: no model, tool or person is asked.
- A signal it holds for is a batch of its own, made at the first look after
  it arrives (`leash emit` looks at once, `leash serve` every five seconds),
  and its run is given a list of one. It is not held back by `at most`, and
  not counted by it: the routine runs keep their six an hour.
- On record: the batch file and the run's first line say `urgent`, with the
  condition, and the run's id begins with `urgent-`. `GET /follows` counts
  the urgent runs of the last hour.
- An urgent signal is never in a routine batch: those are made of what is
  left, so each signal is in one batch, whichever process looks first.

`urgent` needs `gather`: without it, every signal begins its run at once
already.

### What began the run: `received`

A workflow that listens for a signal reads `received`: one `Received` for
each signal of its batch, in the same order, with the signal's `id`, the
moment it arrived (`at`), who said it (`by`), its `priority` and whether it
came `urgent`. The priority is the declaration's:

*Listing 11-19: each signal by its id (main.leash)*

```leash
use roles { owner }

type Alert { kind: Text }

signal alert: Alert priority high

workflow on_alert(batch: List<Alert>) -> Text {
  on signal alert as owner gather 2m urgent a when a.kind == "down"
  let r = received.first
  return "{received.len}: {r?.id ?? ""} {r?.priority ?? ""} {r?.at ?? ""}"
}

test "each signal is read with its id" {
  clock "2026-12-15T10:00:00Z"
  run on_alert(batch: [Alert { kind: "slow" }, Alert { kind: "late" }]) as owner
  expect result == "2: alert-test-1 high 2026-12-15T10:00:00Z"
}
```

It is read from the run's first line, so a run played again reads the same.
The same delivery twice, with the same id (a webhook that retried), is one
event: kept once, its moment the first's, its run begun once:

```bash
$ leash emit . alert --as owner --value '{"kind":"down"}' --id evt-9 --runs runs
$ leash emit . alert --as owner --value '{"kind":"down"}' --id evt-9 --runs runs
signal alert (evt-9): already received at 2026-12-15 10:00:00Z: the same event, nothing is begun twice
```

## Summary

- `wait 3d` parks a run until a moment; up to an hour, the process sleeps.
  `wait n * 6h` and `wait until day` wait what the run works out.
- `wait for signal … where … timeout … -> name` parks it until its own signal
  comes, or the time runs out, and takes the signal exactly once.
- `gather`, `at most` and `skip` let a listener turn many signals into few
  runs, with no model asked for those it skips; `urgent` lets the few that
  cannot wait begin their run at once, alone; `received` says which
  signals began a run, by their ids.

The next section, [Watchers and follow-ups](ch11-03-watchers.md), begins
runs on the clock, and looks at the outside world without a model.
