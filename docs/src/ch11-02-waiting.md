# Waiting

Some work has to wait: three days for a customer to answer, a week before a
reminder, until the bank says a refund is paid. A program that waits by
keeping a process asleep loses the wait when the machine restarts, and holds
memory for days for nothing. In Leash a long wait **parks** the run: the
moment it ends, or the signal it waits for, is written on its journal, the
process ends, and the run is played on from the journal when the time comes.
Nothing is held in memory, and a restart changes nothing.

This section follows one customer through a fixed wait and a wait for their
answer; then a run that waits until what the program itself keeps is as it
says; and, on the side of the listeners, the waiting that turns a flood of
signals into a few runs.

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
times six hours as `n` says, and `wait until day` waits up to a day or a moment. A moment says where it is meant
(`2027-01-04T09:00:00Z`, or `+01:00`); one that does not is read in the program's [`zone`](ch11-03-watchers.md), as a day is:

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
wait for signal <signal> [where <condition>] [from now] timeout <duration> -> <name>
```

- `customer_replied` is the signal waited for, declared as in [the previous
  section](ch11-01-signals.md).
- `where reply.thread == thread` says which signals are this run's own.
  Inside the condition, `reply` (the name after `->`) is the signal's value,
  and every other name is the run's: here, the workflow's input `thread`.
  Many runs may wait on `customer_replied` at once, each for its own thread.
- `from now`, when it is written, leaves out what was said before the wait
  began. Without it a signal that came since the run began is heard, however
  long before the wait: nothing is missed because a step took its time. A
  bell that rang while nobody was at the door is one to leave out.
- `timeout 3d` is required, from 1 second to 10 years: no run is left waiting
  for ever. In a way of a `race`, which another way ends, it may be [left
  out](#waiting-for-one-thing-or-another), and in a branch that [another one
  stops](ch11-05-side-by-side.md#stopping-some-of-them-stop-and-while). The run may work it out, from an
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
-- waiting for signal customer_replied (thread = t-17) until 2026-12-17 19:45 UTC; `leash emit` or `POST /signals` wakes it, `leash serve` looks at its time, or play it again with `leash run <program> --journal runs/r1.jsonl`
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
  for seven days, one file per signal id. `signal pallet: Pallet kept 30d` keeps those of one signal for longer, or less long
  (from 1h to 3650d): a pallet may come weeks before the run is ready to wait for it.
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
main.leash:6:15: `.text` is read of a Reply?, which may be none: read it with `?.text`, say what stands for none with `??`, or `match` it and name what is there (`none => ..., it => it.text`)
```

### Waiting for one thing or another

`timeout` is the one thing that can end a `wait for signal` besides its signal.
When a run waits for whichever of several things comes first (two signals, a
person's answer or a deadline, a tool or a word from the customer), each is a
way of a `race`: `race { wait for signal paid -> bill … } or { wait 30d … }`. The other way is
the end of the wait, so it needs no `timeout` of its own, and `bill` is there for certain. If
every way waits for a signal, one of them says a `timeout`. The run is parked just the same, and wakes on the first. [Side by
side, and whichever comes first](ch11-05-side-by-side.md) covers it.

### Two signals that belong together

A parcel goes out once there is an order and the payment of that order, and either may be first. Name both, and say in the `where` what makes them a pair:

*Listing 11-60: a parcel waits for its order and its payment (pair/main.leash)*

```leash
use roles { warehouse }

type Order { id: Text, city: Text }
type Payment { order: Text, cents: Int }
signal order_placed: Order
signal order_paid: Payment

main(city: Text = "Oslo") {
  say "the van for {city} is at the door"
  wait for signal order_placed and order_paid
    where p.order == o.id && o.city == city
    timeout 8h -> o, p
  if o == none || p == none { return "nothing for {city} today" }
  return "{o.id} goes to {city}, paid {p.cents}"
}

test "the payment came first" {
  signal order_paid(Payment { order: "A7", cents: 1200 })
  signal order_placed(Order { id: "B2", city: "Oslo" })
  signal order_placed(Order { id: "A7", city: "Oslo" })
  run main() as warehouse
  expect result == "A7 goes to Oslo, paid 1200"
}

test "nobody paid" {
  signal order_placed(Order { id: "B2", city: "Oslo" })
  run main() as warehouse
  later 8h
  expect result == "nothing for Oslo today"
}
```

- The names after `->` are in the order of the signals. The `where` reads each of them, and what the run has.
- The run takes the pair or nothing. `B2` was never paid, so it is still there for whatever waits next.
- When the time is over both names are `none`, and the compiler asks about each of them.
- There may be more than two: `wait for signal order and payment and label … -> o, p, l`.

A workflow that has nothing to do before both are there [begins with them](ch11-01-signals.md#a-run-that-several-signals-begin-and) instead: `on signal order_placed and order_paid where …`.

## Hearing several signals until it is over: `listen`

One signal is often not the whole story. A patient on a ward sends temperatures and pulses for days, until the day they go home. `listen`
hears several kinds of signal, one after the other, and says for each what is done with it:

*Listing 11-59: a patient is watched until they go home (main.leash)*

```leash
use roles { nurse }

type Temperature { patient: Text, celsius: Number }
type Pulse { patient: Text, beats: Int }

signal temperature: Temperature
signal pulse: Pulse
signal discharged: Text

workflow watch_over(patient: Text) -> Text {
  chart = listen timeout 30d quiet 12h {
    on temperature where t.patient == patient -> t {
      if t.celsius < 38 { continue }
      yield "fever {t.celsius}"
    }
    on pulse where p.patient == patient -> p {
      if p.beats > 120 { notify nurse "{patient}: {p.beats} beats a minute" }
      yield "pulse {p.beats}"
    }
    until signal discharged where d == patient -> d
    until chart.len >= 100
  }
  return chart.join(", ")
}

test "from the first fever until they go home" {
  run watch_over(patient: "Ana") as nurse
  signal temperature(Temperature { patient: "Ana", celsius: 39.2 })
  signal pulse(Pulse { patient: "Louis", beats: 70 })
  signal pulse(Pulse { patient: "Ana", beats: 130 })
  signal temperature(Temperature { patient: "Ana", celsius: 36.8 })
  expect waiting
  signal discharged("Ana")
  expect notified nurse "130 beats"
  expect result == "fever 39.2, pulse 130"
}

test "nothing for half a day" {
  run watch_over(patient: "Ana") as nurse
  signal pulse(Pulse { patient: "Ana", beats: 70 })
  later 12h
  expect result == "pulse 70"
}
```

- **In the order they came.** Each round takes the first signal that fits one of them. One that comes while the steps of another are played waits its turn. So two
  readings are never dealt with at once: for that, a loop goes on with [`and each signal`](ch11-05-side-by-side.md#items-that-come-while-it-goes-on).
- **It is over** with the signal of an `until signal`, which may have steps of its own; when the condition of `until` holds, which is asked after each round; after the
  `timeout`, however much comes; once it was `quiet` for so long; or with a `break`. The run goes on after it either way. It needs a `timeout` or a `quiet`, or
  another way of a `race` to end it.
- **What it gives** is the list of what was yielded. The steps, the condition and the `where` of a line read it under its own name while it grows (`chart.len`), and `round` is which
  signal this is, from 1. A `continue` goes on to the next.
- `listen from now timeout 1h { … }` leaves out what came before it began.

Two things may have to happen before it is over, in whichever order: `and` says so. And who the first signal is about can say
which of the others are heard:

*Listing 11-63: until the patient is discharged and the bill is paid (main.leash)*

```leash
use roles { nurse }

type Pulse { patient: Text, beats: Int }
type Bill { patient: Text, cents: Int }

signal pulse: Pulse
signal discharged: Text
signal paid: Bill

workflow stay() -> List<Text> {
  heard = listen timeout 30d {
    on pulse where (heard.first ?? p.patient) == p.patient -> p {
      if round == 1 { yield p.patient }
      yield "{p.beats}"
    }
    until signal discharged and paid where b.patient == d && d == (heard.first ?? "") -> d, b { yield "paid {b.cents.to_money}" }
  }
  return heard
}

test "both have come, whichever was first" {
  run stay() as nurse
  signal pulse(Pulse { patient: "Ana", beats: 70 })
  signal pulse(Pulse { patient: "Louis", beats: 90 })
  signal paid(Bill { patient: "Ana", cents: 12000 })
  signal discharged("Louis")
  signal pulse(Pulse { patient: "Ana", beats: 72 })
  expect waiting
  signal discharged("Ana")
  expect result == ["Ana", "70", "72", "paid 120.00"]
}
```

The two are taken together, when the second comes. `on order and refund where … -> o, r { … }` is the same for a line
that goes on: its steps are played for each pair.

Between two signals the run is parked, for days if need be. Stopped in the middle and picked up, it goes on with the signal it was at and takes none twice.

## Going from one state to another: `stages`

An order is checked, waits to be paid, is sent. It may also be refused, for one reason or another, and it is reminded of twice before that. A drawing
of this has boxes, and arrows that lead back. `stages` writes it as drawn: steps under names, one of them played at a time, and `go to` for each arrow.

*Listing 11-61: an order that goes from state to state (main.leash)*

```leash
use roles { shop, clerk }

signal paid: Text

workflow order(id: Text, total: Int) -> Text {
  ended = stages {
    check {
      ask clerk -> stock: Bool { label: "Do we have all of it?"  show: id }
      if stock { go to pay }
      go to refused(why: "not in stock")
    }
    pay(reminders: Int = 0) {
      wait for signal paid where p == id timeout 2d -> p
      if p != none { go to ship }
      if reminders == 2 { go to refused(why: "never paid") }
      say "{id}: {total.to_money} is still to be paid"
      go to pay(reminders: reminders + 1)
    }
    ship {
      ask clerk -> parcel: Text { label: "The number on the parcel?"  show: id }
      yield "sent as {parcel}"
    }
    refused(why: Text) { yield "refused: {why}" }
  }
  return ended
}

test "paid after a reminder" {
  run order(id: "A7", total: 4200) as shop
  answer stock with provide true
  later 2d
  expect said "A7: 42.00 is still to be paid"
  signal paid("A7")
  answer parcel with provide "FR-118"
  expect result == "sent as FR-118"
}

test "never paid" {
  run order(id: "A7", total: 4200) as shop
  answer stock with provide true
  later 6d
  expect result == "refused: never paid"
}
```

- **It begins with the first**, `check`. Another one is named with `from`: `stages from pay(reminders: 1) { … }`.
- **`go to` ends the stage** and goes on at the one it names, forwards, back, or the same one anew. One that comes to its end without it is the last, as `ship` and
  `refused` are here.
- **A stage reads what it is given.** `pay` takes `reminders`, which has a value of its own the first time, and each `go to pay` gives the next. Two arrows lead to
  `refused`, and each says why. A name made in one stage is not known in another. What the workflow made before the `stages` is known in all of them.
- **What it gives** is what the last stage yields: `ended`. Without a name before it, no stage yields.
- `round` is how many stages have begun, this one included, and `stages at most 20 { … }` says how many there may be. Without it the policy's `limit rounds` holds them, as it does a
  [`repeat until`](ch03-05-control-flow.md#repeat-until-no-ceiling-of-its-own-and-the-limits). A person can take any time; an order cannot go round for ever.

The compiler follows the arrows. It refuses one that leads nowhere, one that forgets what the stage takes, a stage that no arrow leads to, and stages in which every
one goes on to another:

*Listing 11-62: an arrow that forgets why (main.leash)*

```leash,fails
main(stock: Bool = false) -> Text {
  ended = stages {
    check { if stock { go to ship }  go to refused }
    ship { yield "sent" }
    refused(why: Text) { yield "refused: {why}" }
  }
  return ended
}
```

```text
main.leash:3:38: `go to refused` does not give `why`, which stage `refused` takes: `go to refused(why: ...)`, or give it a value of its own where the stage is written, `refused(why: Text = ...)`
       3 |     check { if stock { go to ship }  go to refused }
         |                                      ^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A `go to` stands in the stage, or in an `if`, a `match` or a `hold` of it. A loop, a `race`, a `parallel` and a `try` are played for themselves and end as they end:
they `yield` what they found, and the `if` after them goes on by it.

The run is parked where it waits, in whichever stage that is. Its journal says how it went, `check` goes to `pay`, `pay` goes to `pay`, and `leash test --coverage yes`
names each stage that no test came to.

For three tasks in a row, write three tasks in a row. For a draft that is written until it is good, a `repeat` says more, and tells the writer what was wrong with the last one:
a task in a stage knows what its goal says, from what the stage was given.

## Waiting until something holds: `wait until`

What a run waits for is not always told. Often it is there to be read: the stock is no longer
empty, the queue has been worked off, the margin of a loan has fallen below its limit. `wait until`
takes the condition itself, and the run goes on as soon as it holds, whoever made it so:

*Listing 11-14a: an order that waits for its mug (shop/main.leash)*

```leash
use roles { owner }

notes shop { mugs: Int = 0 }
lock shelf

workflow restock(n: Int) -> Int {
  note shop.mugs += n
  return shop.mugs
}

workflow pack(order: Text) -> Text {
  repeat up to 20 until mine {
    wait until shop.mugs > 0 timeout 7d
    let mine = hold shelf {
      let there = shop.mugs > 0
      if there { note shop.mugs = shop.mugs - 1 }
      yield there
    }
  }
  return "{order} is packed"
}

test "it is packed once there is a mug" {
  run pack(order: "A-17") as owner
  expect waiting
  run restock(n: 2) as owner
  expect event until.held
  expect shop.mugs == 1
}

test "a mug is there already" {
  given shop.mugs = 5
  run pack(order: "A-17") as owner
  expect result == "A-17 is packed"
  expect event until.waiting 0 times
}

test "none comes in a week" {
  run pack(order: "A-17") as owner
  later 7d
  expect failed "did not hold within 7d"
}
```

The form:

```leash,fragment
wait until <condition> timeout <duration> [-> <name>]
```

- **What it can wait for** is what the program keeps between its runs and any of them may change:
  a [note](ch12-03-notes.md) (`shop.mugs`), one of the team's
  [figures](ch11-04-figures.md) (`margin`), what is [remembered](ch12-01-memory.md) of a subject
  (`(loans(id)?.margin ?? 100) < 85`; `loans(id)` is `none` until somebody writes of it), how an item of a queue stands
  (`fixes.status(id).state == "done"`), how the whole queue does (`fixes.figures().open == 0`), or how [another run](#waiting-for-another-run) does
  (`!archive.status(id).alive`). The rest of the condition may read anything the run has. One that reads none of
  these is refused, since nothing could make it come true.
- What a branch beside it works out is told with a note: `note desk.sum += x` there, `wait until desk.sum > 10` here.
- If the condition holds already, there is no wait at all.
- `timeout` is required, as for a signal: it may be worked out, and in a way of a `race`, or a branch that another one stops, it may be left out.
- `-> held` names how it ended: `true`, or `false` when the time ran out. With no name, a wait
  that ran out fails the run, which is what the last test shows.

```bash
$ leash run . --workflow pack --journal runs/r1.jsonl order=A-17
```

```text
#1    1             pack             run.started         pack by owner  plan 29374f6b1996…
#2    1             pack             workflow.started    
#3    1.1[0]        wait[0]          until.waiting       until shop.mugs > 0, at most 7d
-- waiting until shop.mugs > 0, at most until 2026-12-31 20:45 UTC; `leash serve` goes on with it as soon as it holds, or play it again with `leash run <program> --journal runs/r1.jsonl`
```

**Two may see the same mug.** All the runs that wait for `shop.mugs > 0` wake when one mug comes, and
only one of them can have it. That is why the listing takes a [lock](ch12-04-locks.md) and looks again:
under it, one run at a time reads what is there and takes from it. The others go
round and wait for the next. Where nothing is taken, as when a run waits for a queue to be empty, no lock is needed. Do not
wait *inside* a `hold` that whoever makes the condition true needs too: neither would go on.

**When it is looked at.** Under `leash serve`, at once when a run of that server writes, and within a second when something else does
(`leash notes … set`, `leash carried … close`, another server on the same folder). A run is played only when something its condition reads
has changed. If the condition was true for a moment while nobody looked, that moment may be missed: a signal is what is never missed.

To wait for each item of several, wait in a loop:

```leash,fragment
let all = for id in ids parallel 10 {
  wait until fixes.status(id).state == "done" timeout 2d -> mended
  yield mended
}
```

Which of the three to write follows from who knows:

| It is | Write |
|---|---|
| told: somebody says it, once, with a value | `wait for signal paid where … timeout 3d -> bill` |
| kept: the program's own runs write it down | `wait until shop.mugs > 0 timeout 7d -> held` |
| known to a service, which says nothing by itself | [`follow get_loan(id: id) -> loan: Loan every 10m for 2d until loan.margin < 85`](ch11-03-watchers.md) |

### Waiting for another run

A run that is [spawned](ch04-03-calling.md#spawn-a-run-of-its-own) goes on by itself, and the one that began it does not wait. Where it has to after all,
it waits for that run to end, and then reads how it went:

*Listing 11-14b: a run that waits for the one it began (main.leash)*

```leash
use roles { owner }

tools books {
  url: "https://books.example.com/mcp"
  tool export(year: Int) -> Text once "Writes the year's books to a file, and gives its address."
}

workflow archive(year: Int) -> Text {
  call export(year: year) -> file: Text
  return file
}

workflow close(year: Int) -> Text {
  spawn archive(year: year) -> kept
  say "Closing {year}"
  wait until !archive.status(kept).alive timeout 1d -> over
  if !over { return "{year}: still at it after a day" }
  let a = archive.status(kept)
  return "{year}: {a.result ?? a.error ?? a.state}"
}

test "it is kept" {
  run close(year: 2026) as owner
  expect waiting
  run begun archive
  tool export returns "books/2026.zip"
  run above close
  expect result == "2026: books/2026.zip"
}

test "it hears that it failed" {
  run close(year: 2026) as owner
  run begun archive
  tool export fails "disk full"
  expect failed "disk full"
  run above close
  expect result.contains("disk full")
}

test "a day goes by" {
  run close(year: 2026) as owner
  later 1d
  expect result.contains("still at it")
}
```

- `archive.status(kept)` is read as in [One run for each](ch11-07-one-for-each.md): by the id that `spawn` gave, or by what the workflow is
  `one per`. Any of its fields may be in the condition, `state`, `asks` and `shown` too.
- `alive` is false however the run ended: done, failed or cancelled. A run that was never there is not alive either.
- `run begun` plays the spawned run in the same test, and `run above` goes back to the first
  ([A whole process](ch14-01-tests.md#a-whole-process-the-runs-that-a-run-begins)). To speak of one that is not played, write `given archive("r-1") failed after 2h "disk full"`.
- Whoever waits goes on as soon as the other run ends. That holds with no server too: the `leash run` that plays the other one goes on with this one as it ends.

To wait for the result of a workflow in the same run, there is no need of all this: that is what `run` and `start … await` do.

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
on signal <signal> as <role> [gather <duration> [until <condition>]] [at most <N> per hour] [skip <name> when <condition>] [urgent <name> when <condition>]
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

### Enough before the time is over: `until`

A window alone makes a busy hour wait as long as a slow one. `until` says what is enough:

```leash,fragment
workflow bank(paid: List<Payment>) -> Text {
  on signal order_paid as shop gather 1d until paid.len >= 100 || paid.map(p => p.cents).sum >= 500_000
  …
}
```

The condition reads the list under the name of the input. The run begins with the payment that makes it true, and has those up to that one. Those that come after it are the start of the next batch. On a day
when it never holds, the run begins when the day is over, with what there is.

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
  comes, or the time runs out, and takes the signal exactly once. With
  `from now`, one said before the wait began is not heard.
- `wait until … timeout … -> held` parks it until the program's notes, figures or
  queues, or another run, are as the condition says.
- `gather`, `at most` and `skip` let a listener turn many signals into few
  runs, with no model asked for those it skips; `urgent` lets the few that
  cannot wait begin their run at once, alone; `received` says which
  signals began a run, by their ids.

The next section, [Watchers and follow-ups](ch11-03-watchers.md), begins
runs on the clock, and looks at the outside world without a model.
