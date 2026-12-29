# Locks and unique ids

A program that serves many customers plays many runs at once: a signal begins
one, a schedule another, and `leash serve` plays them side by side. Most of the
time they do not meet. Two things go wrong when they do:

- two runs **do the same thing at the same time**: both read a balance of 500,
  both find it enough, and both spend it;
- two runs **give the same name** to two different things, or one run gives a
  second name to the same thing after a crash.

A *lock* answers the first: what is done while a run holds it is done by one
run at a time. `uuid()` answers the second. This section builds a workflow
that credits an account, first safely, then without making anyone wait who
need not. The full desk is
[`examples/locks`](https://github.com/nooticr/leash/tree/main/examples/locks/).

## One run at a time

*Listing 12-21: an account credited by one run at a time (main.leash)*

```leash
use roles { owner }

lock account(id: Text)

workflow credit(id: Text, cents: Int) -> Text {
  let ref = uuid()
  hold account(id) {
    say "{cents} cents to {id}"
    wait 5s
  }
  return "{ref}"
}
```

`lock account(id: Text)` stands at the top of the file and says what there is
to hold. `hold account(id) { ... }` is a step: it waits until no other run
holds `account` for this `id`, plays its block, and lets go. The `wait 5s`
stands for the work: a call to a bank, a page rewritten by a model.

Started twice in two terminals, a second apart, the second run waits:

```bash
$ leash run . credit id=A-17 cents=500 --journal runs/r1.jsonl
$ leash run . credit id=A-17 cents=250 --journal runs/r2.jsonl
$ leash locks .
```

```text
account("A-17")
    held by run 1a29a7ab683-137b-0 (credit) since 2026-12-21T21:21:03Z
    waited for by run 1a29a7abb32-137e-0 (credit) since 2026-12-21T21:21:04Z
```

Its journal says for whom it waited, and when its turn came:

```text
#3    1.1           ref              uuid.made           01a29a7a-bb33-7f07-9a23-86b5f5f9be68
#4    1.2           account          lock.waiting        account("A-17"): run 1a29a7ab683-137b-0 (`credit`) holds `account("A-17")` since 2026-12-21T21:21:03Z
#5    1.2           account          lock.taken          account("A-17")
#6    1.3           say              said                250 cents to A-17
#7    1.4           wait             wait.started        for 5s
#8    1.4           wait             wait.done           
#9    1.2           account          lock.released       account("A-17")
```

A third run that credits `B-02` does not wait at all: `account("A-17")` and
`account("B-02")` are two locks. A hundred accounts are credited by a hundred
runs at once, and no account by two.

The locks are kept with the runs, in `runs/board.json`. Every process that
shares the runs folder shares them. For programs that have no folder in common,
on one machine or several, see [below](#held-by-several-programs).

### Declaring a lock

```leash,fragment
[public] lock <name>[(<key>: <type>, ...)] [at most <N>]
```

- With no key (`lock deploy`), there is one lock for the whole program.
- A key says which one is held. It is a `Text`, an `Int`, or a type of a few
  texts, and there may be several (`lock seat(show: Text, row: Int)`).
- `at most 2` lets two runs hold it at once. Use it for what has room for a
  few: a machine with two GPUs, a service that takes five calls at a time.

### Holding it

```leash,fragment
[<name> =] hold <lock>[(<key>, ...)] [shared], ... [within <duration>] {
  ...
} [else {
  ...
}]
```

Once the lock is had, the run's [notes](ch12-03-notes.md) and figures are read again: a
condition inside the block sees what the run before it left, so `if !desk.open { … note
desk.open = true }` opens the desk once, however many runs begin together.

The lock is let go of when the block ends, **whichever way** it ends: at its
last step, at a `break`, when a step in it fails, when the run is stopped.
There is no step to let go of it, and so none to forget. When a step in it fails, or the run is stopped, the
[`undo`s](ch10-03-undo.md) written inside the block are played first, and the lock is let go of after them.

A name the block makes can be read after it. The work that needs the lock
stays inside, and what only uses its result goes after, where nobody waits for
it:

```leash,fragment
hold account(id) {
  call balance(customer: id) -> owed: Int
}
say "{owed} cents"        // the lock is free again
```

Two branches of the same run keep each other out as two runs do, and so do two
items of a loop played side by side: `parallel { hold desk { … } } and { hold
desk { … } }` plays one block, then the other, in whichever order they come to it.

## When it cannot be had

A `hold` waits an hour, unless `within` says how long. Then the step fails,
and says who holds the lock. So a block that waits for a person or a signal while it holds
says how long the others are to be patient, `within 3d`: with the hour it has
by itself, a branch or a run beside it fails at noon because someone is at lunch. Where there is something else to do, an `else`
says what. `within 0s` does not wait at all:

*Listing 12-22: a deployment that steps aside (main.leash)*

```leash
use roles { owner }

lock deploy

workflow release(version: Text) -> Text {
  let said = hold deploy within 0s {
    say "deploying {version}"
    yield "{version} is out"
  } else {
    yield "another run deploys: {version} is not out"
  }
  return said
}

test "nobody else deploys" {
  run release(version: "1.4") as owner
  expect result == "1.4 is out"
}

test "another run deploys" {
  run release(version: "1.4") as owner
  given deploy held
  expect result == "another run deploys: 1.4 is not out"
}
```

A `hold` hands a value out as an [`if`](ch03-05-control-flow.md) does: each
block `yield`s, and the `hold` has a name. With an `else`, a name made inside
either block stays inside, since only one of the two is played.

## Many readers, one writer

Runs that only *read* a thing do not disturb each other. What they must not
meet is a run that changes it. `shared` says that a run only reads:

*Listing 12-23: a price list read by many and changed by one (main.leash)*

```leash
use roles { owner }

lock prices

api shop {
  url: "https://api.shop.example/v1"
  tool price(item: Text) -> Int  get "/prices/{item}"  "What an item costs, in cents."
  tool set_price(item: Text, cents: Int) -> Text  put "/prices/{item}"  "Change what an item costs."
}

workflow basket(items: List<Text>) -> Int {
  hold prices shared {
    costs = for item in items {
      call price(item: item) -> cents: Int
      yield cents
    }
  }
  return costs.sum
}

workflow reprice(item: Text, cents: Int) -> Text {
  hold prices {
    call set_price(item: item, cents: cents) -> said: Text
  }
  return said
}
```

Any number of `basket` runs hold `prices` together. A `reprice` waits until
they are done and is then alone, so no basket is made of half the old prices
and half the new. Runs are served in the order they reached the `hold`: a `basket` that
arrives after a waiting `reprice` waits behind it, so that the one that writes
has its turn however many read.

That is not always the order in which they were begun. Of ten runs begun by ten messages
in one second, the third may reach the `hold` first. Where the order of what comes matters
(the messages of one chat, the commands of one account), let one run hear it all, in order:
[One for each](ch11-07-one-for-each.md).

## What a lock is for: `guards`

A lock keeps apart the runs that take it. A step that writes the balance and forgot the lock is kept from nothing. `guards`
says what the lock is for, and the compiler finds that step:

*Listing 12-23a: balances that nobody touches without their lock (main.leash)*

```leash
use roles { owner }

type Balance { id: Text  cents: Int }
memory balances: Balance by id

lock account(id: Text) guards balances

workflow pay(from: Text, to: Text, cents: Int) -> Int {
  left = hold account(from), account(to) {
    recall balances(from) -> a
    recall balances(to) -> b
    remember balances(from) { cents: (a?.cents ?? 0) - cents }
    remember balances(to) { cents: (b?.cents ?? 0) + cents }
    yield (a?.cents ?? 0) - cents
  }
  return left
}

test "what one gives the other has" {
  given balances("ana") = { id: "ana", cents: 1000 }
  run pay(from: "ana", to: "bo", cents: 400) as owner
  expect result == 600
}
```

Read one ahead of the lock, as one easily does, and it is refused:

```text
main.leash:9:3: `recall balances(from)`: `balances` is guarded by the lock `account`: read it inside `hold account(from) shared { ... }`, or where it is held to be changed. What the steps after it need is handed out: `seen = hold account(from) shared { yield ... }`
       9 |   recall balances(from) -> seen
         |   ^^^^^^^^^^^^^^^^^^^^^
```

- A lock guards [shared notes](ch12-03-notes.md#notes-several-workflows-keep) (`lock desk guards shop`), a figure, a queue, a
  [memory](ch12-01-memory.md) or a session; several with commas. A thing has one lock that guards it.
- To change it takes the lock alone. To read it, `shared` will do.
- With a key, the lock held and the step name the same one, written the same way: inside `hold account(from)`, `balances(from)` is
  covered and `balances(to)` is not.
- The `hold` is in the workflow of the step. A workflow that is run inside a `hold` of another takes its own.
- An `undo` alone, under a note or a `remember` that a lock guards, may be played long after the block has ended. It takes the lock again, and waits for it up to an
  hour. In an `undo { … }` of your own, take it there: `undo { hold desk { … } }`.
- Four things read without the lock: a condition that waits or begins a run (`wait until`, `when`), a search in a memory, which knows
  no key before it has found one, what `on fail` and `on cancel` tell somebody, and a person at the command line.

## Two locks at once

A transfer touches two accounts. Both are taken in one step:

```leash,fragment
hold account(from), account(to) {
  ...
}
```

The run has both, or waits holding neither. Taking one inside the other is
refused:

*Listing 12-24: a lock taken inside itself (main.leash)*

```leash,fails
use roles { owner }

lock account(id: Text)

workflow transfer(from: Text, to: Text) -> Text {
  hold account(from) {
    hold account(to) {
      say "moving"
    }
  }
  return "moved"
}
```

```text
main.leash:7:10: `account` is taken while this run holds `account`: it would wait for itself. To hold two of them, take both at once: `hold account(a), account(b) { ... }`
```

The reason is another run that transfers the other way at the same moment: each
would hold one account and wait for the other, and neither would ever go on.
That is a *deadlock*. The compiler rules it out for every lock: a `hold` inside
another may only take locks **declared after** those it is inside of, and this is
checked through the workflows it runs, starts, or gives an agent as a tool, and in an `undo` written inside the block.

### A workflow that takes its own lock

Where the lock is for all of a workflow, it is said once, above the steps, and there is no block to close. `holds account(id)` is a
`hold` around every step, with `shared`, `within 10m` and several locks as there. If one cannot be had in time, the workflow fails.

`credit` holds the account it changes, because anyone may begin it. A transfer
that holds both accounts may run it all the same:

*Listing 12-34: a lock taken by a workflow that is played under it (main.leash)*

```leash
use roles { owner }

lock account(id: Text) guards balances

type Balance { id: Text, cents: Int }

memory balances: Balance by id

workflow credit(id: Text, cents: Int) -> Int {
  holds account(id)
  recall balances(id) -> b
  let sum = (b?.cents ?? 0) + cents
  remember balances(id) { cents: sum }
  return sum
}

workflow transfer(from: Text, to: Text, cents: Int) -> Int {
  left = hold account(from), account(to) {
    run credit(to, cents) -> _there
    run credit(from, 0 - cents) -> here
    yield here
  }
  return left
}

test "a transfer credits under the locks it holds" {
  given balances("A") = { cents: 500 }
  run transfer(from: "A", to: "B", cents: 200) as owner
  expect result == 300
}

test "begun by itself, it waits its turn" {
  given account("A") held for 5m
  run credit(id: "A", cents: 1) as owner
  later 5m
  expect result == 1
}
```

The run holds `account("A")` already, so `credit` goes straight on, and the lock
is let go of where the `hold` around it ends. Between the two credits nobody else
reads either balance.

Three things are refused, because nothing could keep the promise: a workflow that
takes alone what is held `shared` around it, one that takes it in branches played
beside each other (`parallel`, `race`, `for … parallel`), and a `one of` on either
side. A workflow that asks for *another* key than those held fails when it does so,
and says which: take both where the first is taken.

What the compiler cannot see is a wait for something else. A `hold` around an
`ask` keeps every other run out until a person answers, which may be tomorrow.
Ask first, and hold for what follows the answer.

## When a run dies

A run that is killed inside its block has let go of nothing:

```bash
$ leash run . credit id=A-17 cents=500 --journal runs/r1.jsonl
Killed
$ leash locks .
```

```text
account("A-17")
    held by run 1a29a7b1dd9-138d-0 (credit) since 2026-12-21T21:21:29Z
```

That is on purpose. Nobody knows how far it went, and a lock that let go of
itself after some minutes would also let go under a run that is only slow. The
run is played again (`leash serve` does that when it starts, and in time for the
runs of [another server that died](ch15-02-serving.md#in-production)), finds that it
still holds the lock, finishes the block, and lets go:

```bash
$ leash run . credit --journal runs/r1.jsonl
```

```text
-- resuming: 6 event(s) already in the journal
#7    1.4           wait             wait.done           
#8    1.2           account          lock.released       account("A-17")
#9    1             credit           workflow.done       
#10   1             credit           run.done            01a29a7b-1dda-7a34-8970-47edb19c4333
-- done
"01a29a7b-1dda-7a34-8970-47edb19c4333"
```

For a run that will never be played again, a person lets go of its lock with
`leash locks . release account A-17`, once they have looked at what it did.

Under `leash serve`, a run that waits for a lock does not take up a place. After
five seconds it is parked, or at once if another run waits for the place, and it
goes on when the lock is let go of. Thousands may wait like this at one server: each
lock is handed to the next run in line in some thousandths of a second. `leash status` says what it waits for, and who
holds it; [Serving](ch15-02-serving.md#who-holds-what-locks) shows the same over
HTTP.

## Held by several programs

In an organisation, billing a customer and refunding one are the work of two
programs, each with its own runs, and often its own machine
([Workspaces](ch13-02-workspaces.md)). They still must not be at one account at
the same time. One of them declares the lock `public`:

*Listing 12-24a: a lock for the whole workspace (finance/main.leash)*

```leash
use roles { owner }

/// One run at a time on a customer's account, whichever program it is of.
public lock account(id: Text)

workflow bill(id: Text, cents: Int) -> Text {
  hold account(id) {
    say "billing {cents} cents to {id}"
    wait 8s
  }
  return "billed"
}

test "a bill waits while care is at the account" {
  run bill(id: "A-17", cents: 500) as owner
  given account("A-17") held for 5m
  later 10m
  expect event lock.waiting
  expect result == "billed"
}
```

The other takes it with `use`, and holds it like one of its own:

```leash,fragment
// care/main.leash
use roles { owner }
use finance { account }

workflow refund(id: Text, cents: Int) -> Text {
  hold account(id) {
    say "refunding {cents} cents to {id}"
  }
  return "refunded"
}
```

`care` cannot say something else of the lock: its key and its `at most` are
what `finance` declares. A bill of `A-17` is running, and a refund is begun:

```bash
$ leash run finance bill id=A-17 cents=500 --journal runs/finance/b1.jsonl
$ leash run care refund id=A-17 cents=200 --journal runs/care/r1.jsonl
$ leash locks care --runs runs/care
```

```text
finance::account("A-17")
    held by run finance/1a29f836448-41ba-0 (bill) since 2026-12-22T20:48:37Z
    waited for by run care/1a29f836a2d-41bd-0 (refund) since 2026-12-22T20:48:39Z
```

Such a lock is held where the programs meet:

- **On one machine**, in the folder that holds their runs folders: here `runs`,
  with `runs/finance` and `runs/care` in it, which is how `leash serve` lays
  out a workspace.
- **On several**, on the [NATS server](ch16-02-nats.md) that carries their
  signals: `--transport nats://host:4222`, or `LEASH_TRANSPORT`.

Where there is neither, the run is refused, for it would hold a lock nobody
else sees:

```text
this program holds `finance::account`, a lock of the workspace `shop`, and nothing says where its members look for it, so none would see it held. Give them a transport (`--transport nats://host:4222`, or LEASH_TRANSPORT), or, on one machine, keep the runs of each member in a folder of its name, side by side (this one's in `runs/care`)
```

### When the network is cut

Two machines that cannot reach each other cannot agree on who goes first. Leash
then lets **nobody in**:

- A run that asks for the lock waits, as it would for one that is taken, up to
  its `within`. Its journal says that nobody could be asked.
- A run already inside its block goes on. Nobody else can come in, so its work
  is safe to finish.
- If it cannot say that it is done, it goes on all the same, and its journal
  notes it. Its server says it once the network is back, and the next run is
  let in.

So a cut may make runs wait, and never puts two of them inside. For work that
is better done twice than late, do not use a lock.

### In which order

A lock of the workspace is taken **around** the program's own, never inside
one and never in the same `hold`. Several of the workspace are taken in one
order, the same for every member: by the name of the member that declares
them, then as it declares them. `leash check` refuses any other, with the order
to write, so that two programs written by two people cannot end up waiting for
each other.

## A name nobody else has: `uuid()`

`let ref = uuid()` makes an id no other run makes, on any machine:
`01a29a7a-bb33-7f07-9a23-86b5f5f9be68`. It is a `Text`. It begins with the time
it was made, to the millisecond, so ids sort in the order of those times.
Where nobody is to read the time in it, or a service asks for version 4, `let
ref = uuid(4)` makes one of chance alone.

Look at the journal of the run that was killed: the id it had before is the id
it returned after. `uuid()` is a **step**. The id is written on the journal
when it is made, and read back when the run is played again. A bank that was
sent `ref` before the crash is sent the same `ref` after it, and can tell that
it is the same payment.

That is also why it stands alone, in a `let`:

*Listing 12-25: an id made inside a function (main.leash)*

```leash,fails
use roles { owner }

fn order_name(store: Text) -> Text { "{store}-{uuid()}" }

workflow order(store: Text) -> Text {
  return order_name(store)
}
```

```text
main.leash:3:48: `uuid(...)` is a step of its own, and what it gives is kept with the run: `let id = uuid()`; what is made of it is on the next line
```

A function always gives the same answer for the same values, which an id that
is new each time cannot. Make it in the workflow, and hand it to the function.

Where two runs should come to the *same* name (the report of Tuesday, whoever
makes it), do not use an id: name the thing by what it is, `"{store}-{day}"`.

### A number drawn: `random(a, b)`, and the run's own name: `run_id()`

Two more steps are made this way, once, and read back when the run is played
again. `let n = random(1, 6)` draws a whole number between two, both included:
a sample, a few seconds that keep a hundred runs from asking at once.
`let q = random(questions)` draws one of a list. `let me = run_id()` is the name of the run itself, the one
`leash status` and the server know it by. It is what you give an outside
system that is to speak of this run later. (`run_version()`, made the same way, is the version of the program that the run is of, and
`this_run()` gives both, with [what the program says it is](ch15-03-versions.md#what-a-program-says-it-is).)

*Listing 12-26: a question drawn from a list (main.leash)*

```leash
use roles { owner }

workflow quiz(questions: List<Text>) -> Text {
  let n = random(1, questions.len)
  let me = run_id()
  ask owner -> said: Text {
    label: "Your answer?"
    show: questions.at(n)
  }
  return "{me}: question {n}, {said}"
}

test "the second question" {
  run quiz(questions: ["Why is the sky blue?", "Why is the sea salt?"]) as owner
  given n = 2
  given me = "quiz-7"
  answer said with provide "The rivers bring it"
  expect result == "quiz-7: question 2, The rivers bring it"
}
```

The question is asked on one day and answered on another, and the run is
played again in between: it is still the question that was drawn.

A customer who is to stay in the group they were put in, in every run, wants a draw that is always the same for them. Say what it hangs on with `seed:`

*Listing 12-40: one customer in ten, and always the same ones*

```leash
main(customer: Text) -> Text {
  let n = random(1, 10, seed: "new-offer/{customer}")
  if n == 1 { return "the new offer" }
  return "the old one"
}

test "it hangs on the customer alone" {
  run main(customer: "u-6")
  expect result == "the new offer"
  run main(customer: "u-7")
  expect result == "the old one"
}
```

The seed is a text or a whole number. The same seed with the same two bounds gives the same number, on any machine and in a test. The first word, `new-offer/`, keeps this
draw apart from the next one: without it, the same customers would be the first to try everything. `random(team, seed: id)` draws from a list in the same way.
Whoever knows the seed can work out the draw, so it is not for a winner or a code.

### A setting of the machine: `env("NAME")`

What differs between your laptop and the server is a variable of the machine:
the name of a bucket, a region, a team's channel. `env` reads it, and the
second text stands for it where it is not set:

*Listing 12-27: a name that the machine says (main.leash)*

```leash
workflow kept_at(name: Text) -> Text {
  let bucket = env("CLAIMS_BUCKET", "claims-test")
  let region = env("CLAIMS_REGION")
  return "https://{bucket}.{region}.example.com/{name}"
}

test "where a claim is kept" {
  run kept_at(name: "7.pdf")
  given region = "eu"
  expect result == "https://claims-test.eu.example.com/7.pdf"
}
```

Without a second text, `leash run` asks for the variable before the run
begins. A `.env` file beside the program may hold it. It is read once and kept
on the run's record, so **a key is not read this way**: the compiler refuses a
name that ends in `KEY`, `TOKEN` or `SECRET`. A key is named where it is used,
`key: SHOP_KEY`. An address and a model are named in their places too:
`url: SHOP_URL`, `model: SUPPORT_MODEL`.

### Text that only you can read, or only you wrote

A program that hands a text to somebody else's system, to have it back later,
may want two things: that nobody there reads it, and that nobody changes it.
`seal` and `sign` do that with a key that the machine holds. Here a link in a
mail carries the order it is for:

*Listing 12-38: an order inside a link (main.leash)*

```leash
use roles { owner }

type Order { id: Text  email: Text }

workflow link_for(o: Order) -> Text {
  let ticket = seal(o.to_json, key: TICKET_KEY)
  return "https://shop.example/back/{ticket}"
}

workflow come_back(ticket: Text) -> Text {
  let said = unseal(ticket, key: [NEW_TICKET_KEY, TICKET_KEY])
  match said {
    none => { return "This link is not one of ours." }
    text => { return "Welcome back, {Order.from_json(text).email}." }
  }
}

test "a link somebody changed" {
  run come_back(ticket: "eyJhbGciOiJkaXIi.changed") as owner
  expect result == "This link is not one of ours."
}

test "a link of ours" {
  given said = "\{ \"id\": \"A7\", \"email\": \"ana@shop.example\" \}"
  run come_back(ticket: "as it came") as owner
  expect result == "Welcome back, ana@shop.example."
}
```

`openssl rand -base64 32` makes such a key. Each of the two is a step of its
own, and names the variable; the key is never a value of the program. While
you change one key for another, `unseal` takes both, and opens what either
sealed. A sealed text is a JWE, which other languages have libraries for.

Where the text may be read and must only be *true*, sign it:

*Listing 12-39: a mark beside a text (main.leash)*

```leash
workflow send(text: Text) -> Text {
  let mark = sign(text, key: PARTNER_KEY)
  return "{text}#{mark}"
}

workflow take(text: Text, mark: Text) -> Text {
  let theirs = signed(text, mark, key: PARTNER_KEY)
  if !theirs { fail "not from our partner" }
  return text
}

test "a text nobody signed" {
  run take(text: "send 100", mark: "00ff")
  expect failed "not from our partner"
}
```

The mark is HMAC-SHA256, the one most services put on what they send. If
`PARTNER_KEY` holds a private key instead, the mark is its signature, and your
partner checks it with the public half.

What `unseal` gives is written on the run's record, as every value is. Sealing
protects a text where you send it, not where your runs are kept.

## Testing

`given account("A") held` says that another run holds the lock as the test
begins; `held shared`, that it only reads; `held for 5m`, that it lets go after
that long, which a `later` lets go by:

*Listing 12-28: a run that has to wait (main.leash)*

```leash
use roles { owner }

lock account(id: Text)

workflow credit(id: Text, cents: Int) -> Text {
  hold account(id) within 10m {
    say "{cents} cents to {id}"
  }
  return "credited"
}

test "it waits, and has it" {
  run credit(id: "A", cents: 500) as owner
  given account("A") held for 5m
  later 6m
  expect event lock.waiting
  expect result == "credited"
}

test "it gives up after ten minutes" {
  run credit(id: "A", cents: 500) as owner
  given account("A") held
  later 11m
  expect failed
}
```

Whether a lock is held for long enough is a question for
[`leash test --orders`](ch14-01-tests.md#in-every-order---orders): it plays what is side by side in one run in many orders, and names the line where one came in
between.

In a test, `uuid()`, `random` and `run_id()` give the same every time the test is played, so a
[snapshot](ch14-01-tests.md#snapshots-expect-snapshot) of a result that holds
one does not change. `given n = 2` says what one of them gives.

## Which one to use

If you know these from another language, this is what each is called here:

| Elsewhere | In Leash |
|---|---|
| mutex | `lock account(id: Text)` and `hold account(id) { ... }` |
| a `synchronized` method | `holds account(id)`, above the steps of a workflow |
| data behind a mutex (`Mutex<T>`), a monitor | `lock account(id: Text) guards balances` |
| read-write lock | the same `lock`, held `shared` by those who read |
| semaphore | `lock gpu at most 2` |
| try-lock | `hold deploy within 0s { ... } else { ... }` |
| hash map, dictionary | [`Map<Text, T>`](std/map.md) |
| set | a `List`, with [`.unique`](std/list.md) |
| atomic counter | a note or a figure: `note sent += 1` ([Notes](ch12-03-notes.md)), `post sent += 1` ([Figures](ch11-04-figures.md)) |
| channel | a `signal` to tell others something ([Signals](ch11-01-signals.md)), a `queue` to leave them work ([Carried work](ch12-03-notes.md)) |
| UUID | `let id = uuid()` |
| random number | `let n = random(1, 6)` |
| worker pool, load balancer | [`hold desk(one of team) -> who { ... }`](ch12-05-who.md) |
| round robin | [`let who = in_turn(team)`](ch12-05-who.md#each-in-turn-in_turn) |

Often the lock is not what you need. Additions made with `+=` all count,
without one. A `queue` gives each item to one run. And a tool call that must not
be repeated is a tool marked [`once`](ch08-01-declaring.md). A lock is for
several steps that must be done together, with nobody else in between.

One lock out of several, `hold desk(one of team) -> who`, is on the next page:
[Who does the work](ch12-05-who.md).
