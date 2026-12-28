# Signals

A *signal* says that something happened: sign-ups spiked, an order was paid,
a customer replied. A workflow *emits* it; every workflow that *listens* for
it begins a run of its own, with what is known of the event as its first
input. The workflow that emits does not know who listens, and does not wait
for them. That is the whole of how the workflows of a team work together.

This section builds a small team of two workflows: `count`, which looks at a
day's sign-ups, and `celebrate`, which reacts to a good day.

## Declaring and emitting a signal

A signal is declared at the top of a file, with a name and the type of what is
known when it happens:

*Listing 11-1: a signal, emitted by a workflow (main.leash)*

```leash
use roles { owner }

type Spike { day: Text, signups: Int }

signal signup_spike: Spike

main(day: Text = "Monday", signups: Int = 120) {
  if signups > 100 {
    emit signup_spike(Spike { day: day, signups: signups })
  }
  return "{signups} on {day}"
}
```

The form of each:

```leash,fragment
signal <name>: <type>
emit <signal>(<value>)
```

- `signal signup_spike: Spike` declares the event and its type. Any type
  works; a record says the most.
- `emit signup_spike(…)` is a step. It says the event happened, with this
  value. The compiler checks the value against the signal's type.

Nobody listens yet. The signal is emitted all the same, and on record:

```bash
$ leash run .
```

```text
#1    1             main             run.started         main by owner  plan be74f208d984…
#2    1             main             workflow.started    
#3    1             main             branch.taken        signups > 100  (then branch)
#4    1.1           signup_spike     signal.emitted      {"day":"Monday","signups":120}  -> nobody listens
#5    1             main             workflow.done       
#6    1             main             run.done            120 on Monday
-- done
"120 on Monday"
```

This is the point of a signal: the workflow that knows what happened does not
have to know who cares. Adding a listener later changes nothing in it.

The step is done once the signal is on record. It does not wait for anybody to hear it. Where an [`events`](ch15-02-serving.md#events-between-programs-cloudevents)
block sends the signal to another program, `emit signup_spike(s) sent within 10s` waits until that has happened, and [fails where it cannot](ch15-02-serving.md#until-it-has-gone-sent-within).

## Listening: `on signal`

Now add a listener, and rename `main` to `count`, since the program has two
workflows:

*Listing 11-2: a workflow begun by a signal (main.leash)*

```leash
use roles { owner, marketing }

type Spike { day: Text, signups: Int }

signal signup_spike: Spike

workflow count(day: Text = "Monday", signups: Int = 120) -> Text {
  if signups > 100 {
    emit signup_spike(Spike { day: day, signups: signups })
  }
  return "{signups} on {day}"
}

workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing
  say "{spike.signups} people joined on {spike.day}"
  return "celebrated {spike.day}"
}

test "a spike is said" {
  run count(day: "Monday", signups: 120) as owner
  expect done
  expect emitted signup_spike
  expect begun celebrate
}

test "a quiet day says nothing" {
  run count(day: "Tuesday", signups: 40) as owner
  expect done
  expect result == "40 on Tuesday"
}
```

The form:

```leash,fragment
on signal <signal> as <role>
```

`on signal signup_spike as marketing`, written in a workflow, means: each
time `signup_spike` is emitted, begin a run of this workflow, as the role
`marketing`, with the signal's value as its first input. The role matters:
the run is started by nobody in particular, so the program says whose
authority it runs under, and the role must be one that may run the workflow.
The first input, `spike`, must have the signal's type. Any other input needs
a default, since nobody is there to give it.

Ten signals begin ten runs, side by side, and any of them may end first. Where what came first
has to be done first, say `one per` what they are about: `one per spike.day` ([One for each](ch11-07-one-for-each.md)).

The tests say what each run should do. `expect emitted signup_spike` holds
when the run said the signal, whoever listens; `expect begun celebrate` holds
when a signal (or a `spawn`) began that workflow. A line `run begun celebrate` below them plays the
run it began, in the same test ([A whole process](ch14-01-tests.md#a-whole-process-the-runs-that-a-run-begins)).

```bash
$ leash test . --holes off
```

```text
ok    a spike is said  (6 events)
ok    a quiet day says nothing  (5 events)
2 test(s), 0 failed
```

Run `count` for real, keeping its journal in a folder:

```bash
$ leash run . count --as owner --journal runs/count.jsonl
```

```text
#1    1             count            run.started         count by owner  plan 37076383561a…
#2    1             count            workflow.started    
#3    1             count            branch.taken        signups > 100  (then branch)
#4    1.1           signup_spike     signal.emitted      {"day":"Monday","signups":120}  -> celebrate
#5    1             count            workflow.done       
#6    1             count            run.done            120 on Monday
-- done
"120 on Monday"
```

Line 4 now says who heard the signal. `count` did not wait for `celebrate`:
its run was done at once. The listener's run is a run of its own, with its
own journal beside the first, begun in a process of its own:

```bash
$ ls runs
1a276189707-7227-0-1_1-celebrate.jsonl
1a276189707-7227-0-1_1-celebrate.log
count.jsonl
signals
$ leash status runs/1a276189707-7227-0-1_1-celebrate.jsonl .
```

```text
plan 37076383561a   run: done   5 event(s)
version: the newest
begun by: signal signup_spike, from run 1a276189707-7227-0 at step 1.1
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ✓ celebrate  done
```

Every run records what began it on its first line, and `leash status` shows
it: here, the signal, the run that emitted it and the step. The listener's id
is made from the emitting run, its step and the listener, so a run that is
played again after a crash begins nobody twice.

## Signals from outside

Many events happen outside the program: a payment, a web hook, a mail. The
application says so with the same signal, from the command line or over
HTTP, without naming who should care. A service that calls an address itself, as
GitHub, Stripe and Slack do, is heard by a
[`webhook`](ch15-02-serving.md#what-another-service-says-webhook).

```bash
$ leash emit . signup_spike --as owner --value '{"day":"Friday","signups":300}' --runs runs
began celebrate as marketing: runs/sig-signup_spike-7a1d1759cd854e19-celebrate.jsonl
$ leash status runs/sig-signup_spike-7a1d1759cd854e19-celebrate.jsonl .
```

```text
plan 37076383561a   run: done   5 event(s)
version: the newest
begun by: signal signup_spike, from outside (said by owner)
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ✓ celebrate  done
```

The value is held to the signal's type before anything begins:

```bash
$ leash emit . signup_spike --as owner --value '{"day":"Friday"}' --runs runs
signal `signup_spike`: Spike has no `signups`
```

A sender that may deliver the same event twice (a web hook retried after a
timeout) gives it an id with `--id`. The second delivery is recognised and
begins nothing new:

```bash
$ leash emit . signup_spike --as owner --value '{"day":"Friday","signups":300}' --id order-hook-42 --runs runs
began celebrate as marketing: runs/sig-signup_spike-c33d37200517df83-celebrate.jsonl
$ leash emit . signup_spike --as owner --value '{"day":"Friday","signups":300}' --id order-hook-42 --runs runs
signal signup_spike (order-hook-42): already received
celebrate began with it already: runs/sig-signup_spike-c33d37200517df83-celebrate.jsonl
```

Both lines name the same run: the second delivery found it there and began
no other.

On a server (`leash serve`, see [Serving](ch15-02-serving.md)), the same is
`POST /signals` with the signal, its value and the role that says it. The
answer lists what it began, which waiting runs it woke, and which listeners
skipped it or gathered it (the next section explains those):

```bash
$ curl -s -X POST http://127.0.0.1:7731/signals -H 'Content-Type: application/json' \
    -d '{"signal":"signup_spike","value":{"day":"Sunday","signups":250},"as":"owner"}'
```

```text
{"signal":"signup_spike","id":"signup_spike-1a27618af08-p723an0","duplicate":false,"begun":[{"workflow":"celebrate","id":"sig-signup_spike-4b268cc9773aeab6-celebrate"}],"woke":[],"skipped":[],"gathered":[],"urgent":[]}
```

An `Idempotency-Key` header, or an `id` in the body, plays the part of
`--id`.

## What a signal says of itself

Some of what is known of an event is not the event: which delivery this is, where it comes from, until when it matters. An
`emit` says it beside the value, and a listener reads it with `received(…)`:

*Listing 11-56: an offer that expires, and a listener that reads where it is from (offers/main.leash)*

```leash
use roles { owner, robot }

type Offer { id: Text, price: Int }
signal offered: Offer

workflow publish(o: Offer) -> Text {
  access { run: [owner] }
  emit offered(o) {
    id: o.id
    source: "https://shop.example"
    attributes: Map { "region": "eu" }
    expires: 30m
  }
  return "published"
}

workflow answer(o: Offer) -> Text {
  on signal offered as robot
  skip o when (received(o).attributes.get("region") ?? "") == "us"
  access { run: [owner, robot] }
  let r = received(o)
  if r == none { return "begun by hand" }
  return "{o.id} from {r.source ?? "nowhere"}"
}

test "from the shop" {
  run answer from signal offered(Offer { id: "A7", price: 5 }) { source: "https://shop.example" }
  expect result == "A7 from https://shop.example"
}

test "one for the other side of the sea" {
  run answer from signal offered(Offer { id: "A7", price: 5 }) { attributes: Map { "region": "us" } }
  expect refused
}
```

```bash
$ leash test offers
```

```text
ok    from the shop
ok    one for the other side of the sea
2 test(s), 0 failed
```

- **`id`** makes two of them one: whichever run says `offered` with the id `A7` again, nobody begins twice. Give one whenever the event has a name of its own
  (an order, an invoice). Without it, the id is made of the run and the step.
- **`expires`** takes a length of time (`30m`, or `hours * 1h`), a date or a moment. After it, nobody hears the signal: no run begins with it, and a run that waits does not take it.
- **`type`** is what such an event is called elsewhere, `order.placed.v2`: [what goes to other programs](ch15-02-serving.md#events-between-programs-cloudevents) goes under it, and
  `received(o).type` is what the sender of one that came in calls it.
- **`subject`**, **`source`**, **`time`** and **`attributes`** are for whoever listens. They are [untrusted text](ch08-02-untrusted.md) where they are read, since a signal may come from another
  service.
- `received(o)` is none for a run that somebody began by hand, so the compiler asks you to say what happens then.

A wait reads them too: `wait for signal paid where p.id == id && (received(p).source ?? "") == "https://bank.example" timeout 2d -> p`. From
outside they are `--type`, `--subject`, `--source`, `--time` and `--expires` of `leash emit`, and fields of the same names in the body of `POST /signals`.

A signal is kept a week, or as long as its declaration says, for a run that is under way and has not come to its wait yet
([Exactly once](ch11-02-waiting.md#exactly-once)). `leash signals` shows those that are kept, and takes back one that was said by mistake:

```text
$ leash signals . paid --where 'cents > 100'
paid             2026-12-25T11:22:24.901Z  A2  by owner  {"id":"A2","cents":200}
1 kept
$ leash signals . drop paid A2
1 signal(s) `paid` taken back
```

No run hears it after that; a run that it began goes on. If it was still waiting to go to
[another program](ch15-02-serving.md#events-between-programs-cloudevents), it does not go; if it had gone, the command says so. `drop paid --where '…'` takes back each of which the
condition holds. A server does the same at `GET /signals?name=paid&where=…`, `DELETE /signals/paid/A2` and
`DELETE /signals/paid?where=…`.

Another program can hear your signals, and you its, in a format that is not of Leash: see
[events between programs](ch15-02-serving.md#events-between-programs-cloudevents).

## Where a signal has been: `trail`

An order is placed, checked, booked and packed by four runs, each begun by what the one before it said. The last of them may want to know
how the order came to it. The engine keeps that: `received(…).trail` is every signal and item that led to this one, the first one first and this one last.

*Listing 11-58: what led to a parcel (past/main.leash)*

```leash
use roles { warehouse }

type Order { id: Text, what: Text }
signal order_placed: Order
signal order_checked: Order
queue parcels: Order by id

workflow check(o: Order) -> Text {
  on signal order_placed as warehouse
  emit order_checked(o) { id: "checked-{o.id}" }
  return "checked"
}

workflow book(o: Order) -> Text {
  on signal order_checked as warehouse
  add parcels o
  return "to be packed"
}

workflow pack() -> List<Text> {
  access { run: [warehouse] }
  packed = for p in parcels.ready {
    let past = received(p).trail.map(h => "{h.name} ({h.by})").join(" > ")
    close parcels p done
    yield "{p.what}: {past}"
  }
  return packed
}

test "an item that a test puts there begins its own" {
  given queue parcels has [Order { id: "A7", what: "a mug" }]
  run pack() as warehouse
  expect result == ["a mug: parcels (a test)"]
}
```

```bash
$ leash emit past order_placed --as warehouse --id A7 --value '{"id":"A7","what":"a mug"}' --runs past/runs
$ leash run past pack --as warehouse --runs past/runs
```

```text
[
  "a mug: order_placed (warehouse) > order_checked (check) > parcels (book)"
]
```

Neither `check` nor `book` passes anything on, and neither can forget to. A line of the trail is a `Hop`:

| Field | What it is |
|---|---|
| `name` | the signal, or the queue it was put on |
| `id` | its id, or what names the item |
| `by` | the workflow that said it or put it there; from outside, the role |
| `run` | the run of that workflow; none from outside |
| `at` | the moment |
| `after` | the ids of what that run had been given by then: two or more where it had waited for several |
| `source` | the program it is of, where another one sent it along; none for your own |

- **The item of a queue has one too.** In a loop over `parcels.ready`, `received(p)` is what came with the item: `signal` is the queue's name, `id` what names it, `by` who put it there.
- It goes on **through every way** one run leads to another: a signal, a wait, an item, a `spawn`, a workflow run by name or used as a tool, `begin again`, and what a queue
  says by itself when an item expires or is closed. In a [workspace](ch13-02-workspaces.md) it goes on from member to member.
- **What comes from outside begins a trail.** Nobody can send one along, so the lines in it are the engine's. An `id` in it may still be a stranger's words, and is
  [untrusted text](ch08-02-untrusted.md). Two programs that hear each other's events may agree to send it: [`trail: shared`](ch15-02-serving.md#from-one-program-to-the-next-trail-shared).
- It is **kept only where it is read**: in a program that says `.trail` somewhere, and in the members of a workspace. Of a trail longer than 100 lines, the last 100 are kept.

## A run that several signals begin: `and`

Goods leave once the order is there and has been paid, and the two are said by different services, in either order. A listener that
names several signals begins one run when it has one of each:

*Listing 11-57: a run that begins once two signals have come (both/main.leash)*

```leash
use roles { warehouse }

type Order { id: Text, what: Text }
type Payment { order: Text, cents: Int }
signal order_placed: Order
signal order_paid: Payment

workflow ship(o: Order, p: Payment) -> Text {
  access { run: [warehouse] }
  on signal order_placed and order_paid where p.order == o.id within 3d as warehouse
  return "{o.what}, paid {p.cents}"
}

test "the payment of that order" {
  run ship from signal order_placed(Order { id: "a1", what: "a mug" }) and order_paid(Payment { order: "a1", cents: 1200 })
  expect result == "a mug, paid 1200"
}

test "the payment of another" {
  run ship from signal order_placed(Order { id: "a1", what: "a mug" }) and order_paid(Payment { order: "b2", cents: 900 })
  expect refused
}
```

- The **inputs** are the signals, in the order they are named.
- **`where`** says which of them belong together, by the names of the inputs. It reads each of them; without it, the first of each go together.
- **`within 3d`** is how far apart the first and the last may come. Without it, each waits for as long as its signal is kept.

What comes first is kept until the others are there, and the run begins with the last of them. A signal is given to one run of the workflow at most. What
is still waiting for its others is in `GET /follows`, by signal, and `received(o)` and `received(p)` are what came with each.

Where the run has something to do as soon as the first one is there, begin it with that signal and
[wait](ch11-02-waiting.md) for the other in it.

## What the compiler refuses

Signals are checked at both ends, so a listener never receives what it cannot
read.

A value of the wrong type:

*Listing 11-3: emitting the wrong type (main.leash)*

```leash,fails
use roles { owner, marketing }
type Spike { day: Text, signups: Int }
signal signup_spike: Spike
main(day: Text = "Monday") {
  emit signup_spike(day)
  return day
}
```

```text
main.leash:5:3: what `emit signup_spike` sends is a Text, where a Spike is expected
```

A listener whose first input is not the signal:

*Listing 11-4: a listener that expects something else (main.leash)*

```leash,fails
use roles { owner, marketing }
type Spike { day: Text, signups: Int }
signal signup_spike: Spike
workflow celebrate(day: Text) -> Text {
  on signal signup_spike as marketing
  return day
}
```

```text
main.leash:5:13: `celebrate` listens to `signup_spike`: its first input must be the signal, a Spike
```

A listener with another input that nobody gives:

*Listing 11-5: an input with no default (main.leash)*

```leash,fails
use roles { owner, marketing }
type Spike { day: Text, signups: Int }
signal signup_spike: Spike
workflow celebrate(spike: Spike, tone: Text) -> Text {
  on signal signup_spike as marketing
  return tone
}
```

```text
main.leash:5:3: `celebrate` is begun by a signal: nobody is there to give `tone`, give it a default
```

A role that may not run the workflow:

*Listing 11-6: a listener whose role may not run it (main.leash)*

```leash,fails
use roles { owner, marketing }
type Spike { day: Text, signups: Int }
signal signup_spike: Spike
workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing
  access { run: [owner] }
  return spike.day
}
```

```text
main.leash:5:3: `on signal signup_spike`: `marketing` may not run `celebrate` (see its `access`)
```

And, most important, **a ring of signals**: a workflow that, through its
listeners, would emit its own signal again. Each run would begin the next,
without end:

*Listing 11-7: two workflows that begin each other (main.leash)*

```leash,fails
use roles { owner, marketing }
type Spike { day: Text, signups: Int }
signal signup_spike: Spike
signal post_published: Spike
workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing
  emit post_published(spike)
  return spike.day
}
workflow share(spike: Spike) -> Text {
  on signal post_published as marketing
  emit signup_spike(spike)
  return spike.day
}
```

```text
main.leash:5:10: workflow `celebrate` begins itself through a signal: it would never end (celebrate -> share -> celebrate). Say among the settings of one of them how many of it may begin one another, `depth: 4`, and with an `if` when the signal is not said. A run that goes on for ever ends with `begin again(input: value)`, and a fresh one goes on in its place
```

An `if` around the `emit` may well end it, and the compiler cannot see that it does. So one of them says how far
it may go: with `depth: 4` among the settings of `celebrate`, at most four of its runs begin one another, and the
`emit` that would begin a fifth fails, in the run that says it. Work that comes back changed and ends by itself, as when
two agents answer each other until one is content, needs no more than that. A ring in which a listener
[gathers](ch11-02-waiting.md#signals-that-do-not-flood-gather-at-most-skip) stays refused: a run that answers many has no line to be counted in.

`on signal` is also refused in a nested workflow (one that another `run`s),
since a nested workflow does not begin runs of its own, and a signal that is
not declared is refused where it is emitted or heard.

## What a team cannot do

No agent sends a message to another while both work: within one task they
[hand it over, or talk](ch08-05-together.md), and between workflows none reads
another's result except through a signal's value, a queue, notes or a figure (the
last section of this chapter). Everything that passes between workflows is typed, on record in
both journals, and in the audit. A signal is not a request: it does not ask
anyone to do anything, it says what happened, and the listeners decide,
each under its own role, policy and checks.

The next section, [Waiting](ch11-02-waiting.md), shows the other side of a
signal: a run that is already under way, waiting for one.
