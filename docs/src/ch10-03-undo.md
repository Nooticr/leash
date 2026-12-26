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
ok    a refused card lets go of the hotel  (17 events)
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

`undo` is refused in a way of a `race` and in a loop with `first`, which give up on what
they began. Put the steps, with their `undo`, in a workflow, and `run` it there: a workflow
that is given up on undoes what it did.

## Summary

- `undo { … }` next to a step says how it is taken back; it is played if the workflow fails
  or is stopped, the last one first, each once, a crash included.
- For a call that may fail without an answer, write it ahead of the call, with a key of the
  program's.
- It waits for nobody, and one that fails is told to a person.
- `expect called a then b` in a test holds the order.

The chapter as a whole: a failure in Leash always reaches someone, said in the program's own
words, with the cure that fits its kind, and what was done for nothing is put right. The next
chapter, [Teams, signals and waiting](ch11-00-teams.md), lets several workflows work together,
and lets a run wait for days for what it needs.
