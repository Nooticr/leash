# Putting right what was done

A workflow that books a hotel, books a flight and charges a card can fail at the
charge. The two bookings stay, and nobody wants them. Retrying does not help, and
neither does telling the owner, who then has to cancel both by hand.

`undo` says, next to a step, how what the step did is taken back. It is played only
if the workflow does not come to its end. Elsewhere this is called a *saga*, or
*compensation*.

## The form

*Listing 10-28: the form of `undo`*

```leash,fragment
<a step that does something>
undo { <steps that take it back> }
```

*Listing 10-29: a trip that lets go of what it booked (main.leash)*

```leash
use roles { owner }

main(price: Int = 500) {
  say "Hotel booked"
  undo { say "Hotel let go of" }

  say "Flight booked"
  undo { say "Flight let go of" }

  if price > 400 { fail "the card was refused for {price}" }
  return "Paid {price}"
}
```

The `say` steps stand where a real program calls its tools, so that this one runs as
it is:

```bash
$ leash run . --as owner --view lines
```

```text
#1    1             main             run.started         main by owner  plan e52539d55781…
#2    1             main             workflow.started    
#3    1.1           say              said                Hotel booked
#4    1.2           undo             undo.ready          
#5    1.4           say              said                Flight booked
#6    1.5           undo             undo.ready          
#7    1             main             branch.taken        price > 400  (then branch)
#8    1             main             undo.begun          2 thing(s) to put right: the card was refused for 500
#9    1.6           say              said                Flight let go of
#10   1.5           undo             undo.done           
#11   1.3           say              said                Hotel let go of
#12   1.2           undo             undo.done           
#13   1             main             workflow.failed     the card was refused for 500
#14   1             main             notify.sent         -> owner: `main` failed: the card was refused for 500
#15   1             main             run.failed          the card was refused for 500
-- failed: the card was refused for 500
   at main.leash:10, in main/fail
```

Where an `undo` stands, nothing is played: it is written down (`undo.ready`), with the
values its steps read as they are at that moment. When the workflow fails, those it wrote
down are played, the last one first: the flight, then the hotel. With `price=300` nothing
fails, and neither is played.

The same happens when somebody stops the run (`leash cancel`), and when the machine dies
in the middle of it: the run that is taken up again plays the `undo`s that are left, each
once, and none of the workflow's own steps.

What puts a thing right can depend on why. In an `undo`, `stopped` is `true` when the run was told to stop, and
`false` when the workflow failed; `failure_reason` is what it failed for, or the reason given for stopping it:

```leash,fragment
undo {
  if stopped { call cancel_hotel(id: hotel.id) -> gone: Text }
  else       { call refund_and_apologise(id: hotel.id, why: failure_reason) -> sent: Text }
}
```

A name of your own by one of these two is still yours.

## When the answer never came

There is a worse failure than a refusal: the hotel's server says nothing. Was the room
booked? Nobody knows, and an `undo` written after the call was never reached. So write it
*before* the call, and give the booking a key that the program chose:

*Listing 10-30: an `undo` ahead of the call it takes back (main.leash)*

```leash
use roles { owner }

type Booking { id: Text }

api travel {
  url: "https://travel.example/api"
  tool book_hotel(key: Text, city: Text) -> Booking post "/hotels" "Books a hotel."
  tool cancel_hotel(key: Text) -> Text post "/hotels/{key}/cancel" "Cancels the booking made with this key, if there is one."
  tool charge(cents: Int) -> Text post "/charge" "Takes the money."
}

main(city: Text = "Lyon", cents: Int = 42000) {
  let key = uuid()
  undo { call cancel_hotel(key: key) -> gone: Text }
  call book_hotel(key: key, city: city) -> hotel: Booking {
    on fail transient { retry 3 backoff 2s }
  }
  call charge(cents: cents) -> paid: Text
  return "Booked {hotel.id} in {city}"
}

test "a refused card lets go of the hotel" {
  run main() as owner
  tool book_hotel returns { id: "h-1" }
  tool charge fails "402 card declined"
  tool cancel_hotel returns "cancelled"
  expect failed "card declined"
  expect called book_hotel then charge then cancel_hotel
}

test "all went well: nothing is undone" {
  run main() as owner
  tool book_hotel returns { id: "h-1" }
  tool charge returns "ok"
  expect result == "Booked h-1 in Lyon"
  expect !called cancel_hotel
}
```

```text
ok    a refused card lets go of the hotel  (18 events)
ok    all went well: nothing is undone  (12 events)
2 test(s), 0 failed
```

`uuid()` gives an id nobody else has, and the same one if the run is played again. The
hotel is asked to cancel whatever was booked under that key, and a service that finds
nothing says so. `expect called book_hotel then charge then cancel_hotel` is the whole
point of the program in one line, and `expect !called cancel_hotel` its other half.

An `undo` written ahead may also be played though its call was never made: the run was
told to stop just before it. So let it call only what does no harm when there is nothing
to take back, as a cancel by key does.

And mark a call that acts `once` where its service knows a call by its key. If the machine dies with the call out, and the run is then stopped,
such a call is [asked again](ch15-01-runs.md#stopping-a-run-leash-cancel) what it did, so that an `undo` *after* it can be played. Of any other, nobody knows:
the `undo` after it is not played, and those who decide are told.

## What Leash keeps, it puts back: `undo` alone

You say what takes a booking back, for only you know the hotel. A [note](ch12-03-notes.md), a
[memory](ch12-01-memory.md) and an item of a [queue](ch12-03-notes.md) are kept by Leash itself, so there `undo` needs no
block. Alone on its line, it puts back what the step above it changed:

*Listing 10-32: a lamp and a parcel put back by themselves (main.leash)*

```leash
use roles { owner }

type Parcel { id: Text, to: Text }

api stores {
  url: "https://stores.example/api"
  tool label(id: Text) -> Text post "/labels" "Prints the label of a parcel."
}

notes stock { lamps: Int = 40 }
queue parcels: Parcel by id

main(order: Text = "A-7", city: Text = "Lyon") -> Text {
  sent = try {
    note stock.lamps += -1
    undo
    add parcels Parcel { id: order, to: city }
    undo
    call label(id: order) -> printed: Text
    yield printed
  } on fail { retry 2 backoff 5s  skip }
  let f = parcels.figures()
  return "{sent ?? "not sent"}: {stock.lamps} lamps left, {f.ready} to pack"
}

test "the label is printed the second time: one lamp is gone" {
  run main() as owner
  tool label fails "503 busy" then returns "label 1"
  expect result == "label 1: 39 lamps left, 1 to pack"
}

test "the label is never printed: nothing has changed" {
  run main() as owner
  tool label fails "503 busy"
  expect result == "not sent: 40 lamps left, 0 to pack"
}
```

```text
ok    the label is printed the second time: one lamp is gone  (28 events)
ok    the label is never printed: nothing has changed  (49 events)
2 test(s), 0 failed
```

Without the two `undo`s, each of the tries would take a lamp: the first test would find 38 left, and the second 37, with
one parcel to pack that has no label.

What is put back is what this step did, and no more. Another run may have changed the same things in the meantime:

- What `+=` added to a note is taken out again, and what others added stays.
- What `=` wrote over stands there again, unless somebody has written it since: then it stays as it is.
- So it is with a memory, field by field. A subject of which nothing was remembered before is forgotten.
- An item that was added is out of the queue again, unless somebody has it in hand or has dealt with it.

What could not be put back is said in the reason the workflow failed for, as with any `undo`.

Under a `together`, `undo` puts back all that it wrote. Under any other step it is refused, and the compiler says why: a
signal that was said has been heard, and what puts a `call` right is yours to write.

## What it may hold

Any step that does not wait for somebody: a `call`, with its own `on fail`; a `say`; a
task; a `run`. The rest is refused, since a run told to stop ends with its `undo`s, and
cannot stand there for days:

*Listing 10-31: an `undo` that waits for a person (main.leash)*

```leash,fails
use roles { owner }
main(city: Text = "Lyon") {
  say "Booked in {city}"
  undo { ask owner -> sure: Text { label: "Cancel it?" } }
  return city
}
```

```text
main.leash:4:10: `ask` waits for a person, and an `undo` is played as the run ends, even one told to stop at once: tell them with `say` or a `call`, and go on
```

An `undo` that fails does not keep the others from being played. What could not be put
right is told to the people who decide in the workflow, and is in the reason it failed for,
because somebody has to finish the job by hand.

## Which workflow undoes what

An `undo` belongs to the workflow it is written in. One that was begun with `run` and
ended well has nothing left to undo, even if its caller fails later: the caller writes an
`undo` of its own, next to the `run`.

In a loop, each item writes its own. When the loop is `isolated` (an item that fails is
set aside), that item's are played at once and the others keep what they did.

## Undoing what came too late

Some work is given up while the workflow goes on: a way that lost its [`race`](ch11-05-side-by-side.md), an item
that a loop with `first` no longer needs, a branch that a `stop` ended. What it had done is undone then, before the steps after the block begin.
Here two hotels are asked at once, and one room is enough:

*Listing 10-33: the hotel that answers second (main.leash)*

```leash
use roles { owner }

api travel {
  url: "https://travel.example/api"
  tool ask_hotel(hotel: Text, night: Text) -> Text once post "/hotels/{hotel}/rooms" "Asks for a room, and gives the number of the booking."
  tool let_go(booking: Text) -> Text once post "/bookings/{booking}/cancel" "Cancels a booking."
}

main(night: Text = "Friday") -> Text {
  room = race {
    call ask_hotel(hotel: "sea", night: night) -> booked: Text
    undo { call let_go(booking: booked) }
    yield booked
  } or {
    call ask_hotel(hotel: "park", night: night) -> booked: Text
    undo { call let_go(booking: booked) }
    yield booked
  } or {
    wait 10m
    yield "no room"
  }
  return room
}

test "the one that answers second is let go" {
  run main() as owner
  tool ask_hotel when hotel == "sea" takes 3m returns "S-1"
  tool ask_hotel when hotel == "park" takes 1m returns "P-1"
  tool let_go returns "cancelled"
  later 5m
  expect result == "P-1"
  expect called let_go(booking: "S-1") 1 times
  expect !called let_go(booking: "P-1")
}
```

```text
ok    the one that answers second is let go  (24 events)
1 test(s), 0 failed
```

The park answers after a minute, and has won. The sea had been asked already, and answers two minutes later: S-1 is
booked, and nobody wants it. So its answer is waited for, and its `undo` is played. What the way that won did stands.

- In such an `undo`, `stopped` is `true`, and `failure_reason` says "the race is over", or what else it was given up for.
- An item of a loop with `first` that came to its end with nothing to yield was not given up: what it did stands.
- An `undo` is let take its time. It may wait an hour, try again (`on fail { retry 3 backoff 10m }`), or wait for a
  [lock](ch12-04-locks.md), though the race is over or the time of a `try within` has run out.
- One thing is not waited for: a call whose own time is over, by a `within` on it or a `try within` around it. An `undo` below that call is not
  reached. Write it [ahead](#when-the-answer-never-came) there. `leash analyze` shows you where (`late-undo`).
- A workflow that a way `run`s puts right what it did if it is stopped in the middle, in its last step too. If it came to its end a moment before the race was
  over, it has nothing left to undo. Write an `undo` right after the `run`: it is played then, in place of the workflow's own, never beside it.
- An `undo` in a `hold` may be played while the lock is still held, where the work stops there. So a lock it takes, itself or in a workflow it `run`s, is held to
  the [order of locks](ch12-04-locks.md) as the steps around it are; the lock that is held already it has.
  `leash analyze` shows you where one is missing (`run-undo`).

`undo` is refused in a `follow` and in a `watch`, which play their steps again at each look. Put the steps, with their `undo`,
in a workflow, and `run` it there.

## Summary

- `undo { … }` next to a step says how it is taken back; it is played if the workflow fails
  or is stopped, the last one first, each once, a crash included.
- Alone under a `note`, a `remember`, an `add` or a `together`, it puts back what that step changed.
- For a call that may fail without an answer, write it ahead of the call, with a key of the
  program's.
- What a lost `race`, a `first` or a `stop` gives up is undone at once, and the workflow goes on.
- It waits for nobody, and one that fails is told to a person.
- `expect called a then b` in a test holds the order.

The chapter as a whole: a failure in Leash always reaches someone, said in the program's own
words, with the cure that fits its kind, and what was done for nothing is put right. The next
chapter, [Teams, signals and waiting](ch11-00-teams.md), lets several workflows work together,
and lets a run wait for days for what it needs.
