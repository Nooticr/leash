# Watchers and follow-ups

Some work begins on the clock rather than because someone asked: a digest
every weekday morning, a look at the review site every ten minutes. Some
work, once begun, must keep looking at one thing until it is settled: a
refund until it is paid, a pull request until its checks are green. Neither
needs a model to decide *when* to look. Leash has three constructs for this,
and none of them calls a model by itself:

- **`schedule`** begins a whole run of a workflow at given moments;
- **`watch`** calls a tool on a clock and emits a signal for each item it has
  not seen before;
- **`follow`** calls a tool inside a run, again and again, until a condition
  holds or the time is up.

## Starting on the clock: `schedule`

*Listing 11-20: a workflow with four schedules (main.leash)*

```leash
use roles { owner }

workflow digest(topic: Text = "the week") -> Text {
  schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner
  schedule every 6h as owner
  schedule at "2027-01-04T09:00" zone "Europe/Paris" as owner
  schedule every 1d as owner with (topic: "yesterday")
  return "A digest of {topic}"
}
```

The forms:

```leash,fragment
schedule cron "<min hour day month weekday>" [zone "<IANA zone>"] as <role> [with (<input>: <value>, ...)] [late <duration>] [overlap allow]
schedule every <duration> as <role> [with (...)]
schedule after <duration> as <role> [with (...)]
schedule at "<YYYY-MM-DDTHH:MM>" [zone "<zone>"] as <role>
schedule at start as <role> [with (...)] [overlap allow]
```

- **`cron`** takes the five usual fields: minute, hour, day of month, month,
  day of week, with lists, ranges, steps and names (`mon`, `jan`).
  `"0 9 * * 1-5"` is nine o'clock on weekdays.
- **`every`** is counted from the round hour in UTC, not from the moment the
  server started: `every 6h` is midnight, six, noon and six. It may be seconds: `every 10s`.
- **`after`** begins a run that long after the last one has ended, however it ended: `after 10m` leaves ten minutes between two, whether a run takes a second
  or an hour. The first begins as soon as a server runs. One that came due while none did begins as soon as one is back.
- **`at`** happens once.
- **`at start`** is each time a server starts with the program: to tell a service the address it is to call,
  or to fill what the others read. Two servers on one folder each begin one.
- **`zone`** is an IANA time zone. Unset, it is the program's own `zone`
  (see [the day the run began](std/time.md#the-day-the-run-began-today-and-started)),
  else UTC. An hour the clocks skip does not happen; one they repeat happens
  once.
- **`as owner`**: a scheduled run is started by nobody, so it runs as the
  role named, which must be allowed to run the workflow.
- **`with (topic: "yesterday")`** gives the run its inputs, written out. Every
  other input needs a default. Two schedules may give different values.
- **`overlap allow`**: by default, while the last run a schedule began has
  not ended (it may be waiting for a person), the next moment is skipped.
  This lets it begin anyway.

`leash schedule` says when each fires next:

```bash
$ leash schedule .
```

```text
digest   schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner
    2026-12-15 09:00 CET
    2026-12-16 09:00 CET
    2026-12-17 09:00 CET
digest   schedule every 6h as owner
    2026-12-15 00:00 UTC
    2026-12-15 06:00 UTC
    2026-12-15 12:00 UTC
digest   schedule at "2027-01-04T09:00" zone "Europe/Paris" as owner
    2027-01-04 09:00 CET
digest   schedule every 1d as owner with (topic: "yesterday")
    2026-12-15 00:00 UTC
    2026-12-16 00:00 UTC
    2026-12-17 00:00 UTC

These begin while `leash serve` is running on this program.
```

As the last line says, schedules fire while `leash serve` runs. A moment that
came while it was down is made up for if it is less than a quarter of an hour
old, so replacing a server loses nothing. For a job that must not be lost to a
longer stop, say how late it may still begin:

```leash,fragment
schedule cron "0 2 * * *" as owner late 12h
```

A server that comes back at ten in the morning begins the run of two o'clock.
Where several were missed, one run begins, for the last of them. The
run's id is made from the workflow and the moment, so a server started again
begins a moment once.

The compiler refuses a schedule that could not start the run, or that never
comes:

*Listing 11-21: an input nobody gives (main.leash)*

```leash,fails
use roles { owner }
workflow digest(topic: Text) -> Text {
  schedule every 6h as owner
  return "A digest of {topic}"
}
```

```text
main.leash:3:3: schedule: nobody is there to give `topic` when `digest` starts on its own: write `schedule ... with (topic: value)`, or give every input a default
```

*Listing 11-22: the thirty-first of February (main.leash)*

```leash,fails
use roles { owner }
workflow digest(topic: Text = "x") -> Text {
  schedule cron "0 9 31 2 *" as owner
  return "A digest of {topic}"
}
```

```text
main.leash:3:3: schedule: this cron never comes
```

## Looking without a model: `watch`

A shop wants to answer new reviews. Asking a model every ten minutes whether
anything is new would cost money for nothing. A `watch` calls a tool on a
clock, compares what it finds with what it has seen, and emits a signal for
each new item. No model is asked.

*Listing 11-23: a watcher and its listener (main.leash)*

```leash
use roles { owner }

type Review { id: Text, stars: Int }

signal review_received: Review

api site {
  url: "http://127.0.0.1:7821"
  tool list_reviews() -> List<Review>  get "/reviews"  "The latest reviews."
}

watch r: Review in list_reviews() every 10m as owner by r.id from start emit review_received(r)

workflow thank(review: Review) -> Text {
  on signal review_received as owner
  say "review {review.id}: {review.stars} stars"
  return review.id
}
```

The form, written at the top of a file:

```leash,fragment
watch <name>: <type> in <tool>(<inputs>) every <duration> as <role> by <key> [changed] [from now | from start] emit <signal>(<value>)
```

- `r: Review in list_reviews()`: the tool answers a list; `r` is each item.
- `every 10m`: how often to look, from one minute to one day.
- `as owner`: the role each look runs as.
- `by r.id`: the key that says two items are the same item.
- `changed` (optional): also emit an item seen before whose content changed.
- `from now` (the default) only notes what is there at the first look;
  `from start` emits everything the first look finds.
- `emit review_received(r)`: the signal said for each new item.

A `watch` is a workflow of its own, named `watch_<signal>`, with a
`schedule every …`, so it is on the plan and each look is a run with a
journal. We can play one look by hand. Here the review site is a small local
server that answers two reviews:

```bash
$ leash run . watch_review_received --journal runs/look1.jsonl
```

```text
#1    1             watch_review_rec… run.started         watch_review_received by owner  plan baf8cb80ab87…
#2    1             watch_review_rec… workflow.started    
#3    1.1           seen_now         tool.called         site.list_reviews({})
#4    1.1           seen_now         tool.returned       ok  [{"id":"r1","stars":2},{"id":"r2","stars":5}]
#5    1.1           seen_now         call.done           
#6    1.2           watch            watch.looked        
#7    1.2[0]        watch[0]         signal.emitted      {"id":"r1","stars":2}  -> thank
#8    1.2[1]        watch[1]         signal.emitted      {"id":"r2","stars":5}  -> thank
#9    1.2           watch            watch.done          
#10   1             watch_review_rec… workflow.done       
#11   1             watch_review_rec… run.done            2
-- done
2
```

Both reviews are new (`from start`), so both are emitted, and `thank` begins
twice. A third review appears on the site, and the next look finds three:

```bash
$ leash run . watch_review_received --journal runs/look2.jsonl
```

```text
#1    1             watch_review_rec… run.started         watch_review_received by owner  plan baf8cb80ab87…
#2    1             watch_review_rec… workflow.started    
#3    1.1           seen_now         tool.called         site.list_reviews({})
#4    1.1           seen_now         tool.returned       ok  [{"id":"r1","stars":2},{"id":"r2","stars":5},{"id"…
#5    1.1           seen_now         call.done           
#6    1.2           watch            watch.looked        
#7    1.2[0]        watch[0]         signal.emitted      {"id":"r3","stars":1}  -> thank
#8    1.2           watch            watch.done          
#9    1             watch_review_rec… workflow.done       
#10   1             watch_review_rec… run.done            1
-- done
1
```

Only `r3` is emitted. The keys seen are kept in `runs/watch/`, beside the
journals, and only ever added to. Before anything is emitted, what is to be
told is written on the journal (`watch.looked`), so a look that dies half way
tells each item once, and played again calls no tool. Under `leash serve`,
the looks happen by themselves, every ten minutes.

Joined with the [`gather` and `skip`](ch11-02-waiting.md#signals-that-do-not-flood-gather-at-most-skip)
of the previous section, this is a review desk that asks a model only when
there is something worth answering, as
[`examples/reviews`](https://github.com/nooticr/leash/tree/main/examples/reviews/)
shows.

The clock has bounds:

*Listing 11-24: a watcher too eager (main.leash)*

```leash,fails
use roles { owner }
type Review { id: Text, stars: Int }
signal review_received: Review
api site {
  url: "http://127.0.0.1:7821"
  tool list_reviews() -> List<Review>  get "/reviews"  "The latest reviews."
}
watch r: Review in list_reviews() every 30s as owner by r.id emit review_received(r)
```

```text
main.leash:8:35: `every` takes from 1m to 1d (`every 10m`)
```

## Following one thing: `follow`

A `watch` looks at a list for the whole program. A `follow` looks at one
thing, inside one run: the refund this run asked for, until it is paid.

*Listing 11-25: following a refund until it is paid (main.leash)*

```leash
use roles { owner }

type Refund { id: Text, status: Text }

signal refund_updated: Refund

api payments {
  url: "http://127.0.0.1:7822"
  tool get_refund(id: Text) -> Refund  get "/refunds/{id}"  "A refund and its status."
}

main(order: Text = "A-17") {
  follow get_refund(id: order) -> refund: Refund every 6h for 2d until refund.status == "paid"
  wake on refund_updated as u where u.id == order {
    say "refund of {order}: still {refund.status}"
  }
  if refund.status != "paid" { fail "the refund of {order} was not paid in two days" }
  return "refund of {order} paid"
}

test "paid at the first look" {
  run main(order: "A-17") as owner
  tool get_refund returns "{\"id\": \"A-17\", \"status\": \"paid\"}"
  expect done
  expect result == "refund of A-17 paid"
}

test "never paid" {
  run main(order: "A-17") as owner
  tool get_refund returns "{\"id\": \"A-17\", \"status\": \"pending\"}"
  later 2d
  expect failed
}
```

The form:

```leash,fragment
follow <tool>(<input>: <value>, ...) -> <name>: <type> every <duration> for <duration> until <condition>
  [wake on <signal> as <value name> [where <condition>]] [{ <steps> }]
```

- `get_refund(id: order) -> refund: Refund` is the look: a tool call, whose
  answer is named `refund`. Each look is a `call`, recorded and played back
  like one.
- `every 6h for 2d until refund.status == "paid"`: look at once, then every
  six hours, until the condition holds or two days have passed. All three are
  required.
- `wake on refund_updated as u where u.id == order` (optional): a signal that
  fits brings the next look forward, so the run need not wait six hours when
  the payment service says something changed.
- `{ say … }` (optional): steps played after each look that did not end the
  follow, before the run parks.

After the follow, the run goes on **either way**: `refund` is the last look,
and the program tests it again. Here, an unpaid refund fails the run, so the
owner hears of it.

```bash
$ leash test . --holes off
```

```text
ok    paid at the first look  (11 events)
ok    never paid  (14 events)
2 test(s), 0 failed
```

For real, with the payment service (a small local server) answering
`pending`:

```bash
$ leash run . --journal runs/f.jsonl
```

```text
#1    1             main             run.started         main by owner  plan b93f683fe6e2…
#2    1             main             workflow.started    
#3    1.3           follow           follow.started      
#4    1.1[0]        refund[0]        tool.called         payments.get_refund({"id":"A-17"})
#5    1.1[0]        refund[0]        tool.returned       ok  {"id":"A-17","status":"pending"}
#6    1.1[0]        refund[0]        call.done           
#7    1             follow           follow.looked       
#8    1.2[0]        say[0]           said                refund of A-17: still pending
#9    1.3           follow           signal.waiting      
-- waiting for signal refund_updated (id = A-17) until 2026-12-15 01:46 UTC; `leash emit` or `POST /signals` wakes it, `leash serve` looks at its time, or play it again with `leash run <program> --journal runs/f.jsonl`
```

```bash
$ leash status runs/f.jsonl .
```

```text
plan b93f683fe6e2   run: waiting   9 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 1 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
1.3              ⏸ follow  waiting
following with get_refund every 6h until refund.status == "paid" (look 1, next 2026-12-15 01:46 UTC, or when refund_updated comes, gives up 2026-12-16 19:46 UTC)
```

The run is parked until the next look, six hours later, or until
`refund_updated` comes for this order. The bank pays, and the payment service
says so:

```bash
$ leash emit . refund_updated --as owner --value '{"id":"A-17","status":"paid"}' --runs runs
woke the run waiting for it: runs/f.jsonl
```

and in `runs/f.wake.log`:

```text
-- resuming: 9 event(s) already in the journal
#10   1.3           follow           signal.received     
#11   1.1[1]        refund[1]        tool.called         payments.get_refund({"id":"A-17"})
#12   1.1[1]        refund[1]        tool.returned       ok  {"id":"A-17","status":"paid"}
#13   1.1[1]        refund[1]        call.done           
#14   1             follow           follow.looked       
#15   1.3           follow           follow.done         until
#16   1             main             branch.taken        refund.status != "paid"  (else branch)
#17   1             main             workflow.done       
#18   1             main             run.done            refund of A-17 paid
-- done
"refund of A-17 paid"
```

The signal did not carry the answer; it only brought the look forward. The
run asked the tool again (line 11), as it would have at the six-hour mark,
and the condition held (`follow.done until`). Had two days passed first, the
line would say `follow.done deadline`. `GET /follows` on a server lists each
run's open follows.

A `follow` that does not say how long it may last is refused:

*Listing 11-26: a follow with no end (main.leash)*

```leash,fails
use roles { owner }
type Refund { id: Text, status: Text }
api payments {
  url: "http://127.0.0.1:7822"
  tool get_refund(id: Text) -> Refund  get "/refunds/{id}"  "A refund and its status."
}
main(order: Text = "A-17") {
  follow get_refund(id: order) -> refund: Refund every 6h until refund.status == "paid"
  return refund.status
}
```

```text
main.leash:8:3: a `follow` says how often, for how long and until what: `follow get_pr(id: id) -> pr: Pr every 30m for 2d until pr.checks == "green"`
```

## Summary

- `schedule` begins whole runs on the clock, as a role, under `leash serve`.
- `watch` looks at a tool on a clock and emits a signal for what is new,
  with no model.
- `follow` looks at one thing within a run until it is settled or the time
  is up, and a signal can bring the next look forward.

The last section, [Shared figures and team rules](ch11-04-figures.md), gives
the team a goal and figures every run reads.
