# Side by side, and whichever comes first

Work that does not depend on other work need not wait for it. Two reports
can be written at once; a person can be asked while a clock runs; the same
question can go to two models. What differs is what the run does next. It
may need **all** of them, **the first**, or **enough** of them:

| You need | You write |
|---|---|
| all of several steps | `parallel { … }` |
| all of several branches, each with steps in order | `parallel { … } and { … }` |
| branches that begin once others have ended | `parallel news { … } and report after news { … }` |
| to go on after two of three, and finish the third | `and best after 2 of a, b, c { … }` |
| the first to end | `race { … } or { … }` |
| the first two of a list | `for … parallel 5 first 2 { … }` |
| to go on after the first two of a list, and finish the rest | `for … parallel 5 { … } once 2 { … }` |
| items that come while the others are under way | `for … and each signal claim parallel 5 { … }` |
| to be done with the whole workflow | `return` |

This section goes through them in that order, then says what becomes of the
work that lost, and how a test plays it.

## All of them: `parallel`

A `parallel` block begins each of its steps at once, and ends when the last
of them has ended:

```leash,fragment
parallel {
  task summary -> s: Text { goal: "One sentence that sums up: {text}"  ensure s.words <= 25 }
  call find_customer(id: customer) -> known: Customer
  run enrich(company) -> extra
}
```

After the block, `s`, `known` and `extra` are all there. Inside it, none of
the steps reads what another makes, since none of them has ended yet.

Often one side of the work is itself a few steps, each going by the one
before. Then give it a block of its own, and join the blocks with `and`:

*Listing 11-31: two branches at once (order/main.leash)*

```leash
main(order: Text = "A-17") {
  parallel {
    wait 1s
    say "{order} is packed"
    let left = now()
  } and {
    wait 1s
    let bill = "bill for {order}"
    say "{bill} is written"
  }
  return "{order} left with its {bill}"
}
```

```bash
leash run order --view lines
```

```text
#1    1             main             run.started         main  plan af019adae502…
#2    1             main             workflow.started    
#3    1.1           wait             wait.started        for 1s
#4    1.4           wait             wait.started        for 1s
#5    1.1           wait             wait.done           
#6    1.4           wait             wait.done           
#7    1.2           say              said                A-17 is packed
#8    1.5           say              said                bill for A-17 is written
#9    1.3           left             now.read            2026-12-22T22:11:18Z
#10   1             main             workflow.done       
#11   1             main             run.done            A-17 left with its bill for A-17
-- done
"A-17 left with its bill for A-17"
```

Both waits begin before either ends, so the run takes one second and not two.
What a branch names (`left`, `bill`) is read after the block, by that name;
two branches may not give the same name.

Two `call`s may, in the two ways of a `race` or of an `if`, where only one of them is read. A task, a question to a person and
a workflow written in place may not, wherever they stand: a test, the live view and whoever answers find them by their
names, so each has one of its own in the whole workflow.

A step that goes by the one before it does not belong among steps that begin
at once, and the compiler says so:

*Listing 11-32: a step that would follow another (main.leash)*

```leash,fails
main(order: Text = "A-17") {
  parallel {
    let bill = "bill for {order}"
    say "{bill} is written"
  }
  return "ok"
}
```

```text
main.leash:3:5: each step of a `parallel` block begins at once, so a `let` there follows nothing: steps that follow one another are a branch, `parallel { ... } and { ... }`
       3 |     let bill = "bill for {order}"
         |     ^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Nor does one branch read what another is still making:

*Listing 11-33: a branch that reads the other's (main.leash)*

```leash,fails
main(order: Text = "A-17") {
  parallel {
    let bill = "bill for {order}"
  } and {
    say "{bill} is written"
  }
  return "ok"
}
```

```text
main.leash:5:11: `bill` is read before anything produces it: another branch of this `parallel` makes `bill`, and goes on beside this one. A branch that reads it begins after that one: `parallel first { ... } and then_this after first { ... }`
       5 |     say "{bill} is written"
         |           ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

When a branch fails, the workflow has failed, so the others are stopped: a wait or a
question ends there, a model that is writing is cut off, a call under way is let finish, and nothing
after it is begun, nor paid for. A workflow that waits in one of them is cancelled: it plays its
[`undo`](ch10-03-undo.md) and its `on cancel`. A branch that must not take the
others with it is a loop's item, with `isolated`
([Control flow](ch03-05-control-flow.md)), or a `call` that ends with
[`skip`](ch10-01-on-fail.md#a-call-that-fails).

### A branch that begins after others

What the message above proposes is a branch with a name, and another that says what it
comes `after`. A branch may wait for several, and may say `if` it is to be played at all:

*Listing 11-33a: a report on a company (report/main.leash)*

```leash
use roles { owner }

api desk {
  url: "https://desk.example/api"
  tool news(of: Text) -> Text get "/news/{of}" "What was written of a company this week."
  tool figures(of: Text) -> Int get "/figures/{of}" "How many people work there."
}

main(company: Text = "Nord", long: Bool = false) {
  parallel news {
    call news(of: company) -> found: Text
  } and size {
    call figures(of: company) -> people: Int
  } and report after news, size {
    let text = "{company}, {people} people: {found}"
  } and contacts after size if long {
    ask owner -> who: Text { label: "Whom do we know there?"  show: "{company}, {people} people" }
  }
  return "{text}\nAsk for: {who ?? "nobody"}"
}

test "the short one asks nobody" {
  run main() as owner
  tool news returns "a new mill"
  tool figures returns 40
  expect result == "Nord, 40 people: a new mill\nAsk for: nobody"
}

test "somebody is asked while the news is on its way" {
  run main(company: "Nord", long: true) as owner
  tool news takes 10m returns "a new mill"
  tool figures returns 40
  answer who with provide "Ida"
  later 10m
  expect result == "Nord, 40 people: a new mill\nAsk for: Ida"
}
```

`report` reads what `news` and `size` made, because it begins once they have ended.
`contacts` waits for `size` alone, so a slow `news` does not hold it back. `after` names
branches written above, never one below, so that no two can wait for each other.

A branch whose `if` does not hold is **left out**. What it would have made is `none`, and
its type says so: `who` is a `Text?` after the block, and the compiler refuses to
read it as if it were always there. A branch that comes after one that was left out is played all the same.

### Some of them: `after 2 of`

Three suppliers are asked for a price, and two prices are enough to order. The third is
on its way, though, and is wanted for the record:

*Listing 11-33b: two prices are enough (prices/main.leash)*

```leash
use roles { owner }

api market {
  url: "https://market.example/api"
  tool price(from: Text) -> Int get "/price/{from}" "What it costs there, in cents."
  tool order(cents: Int) -> Text once post "/orders" "Orders at this price."
}

main() {
  parallel ana { call price(from: "Ana") -> a: Int }
  and bo { call price(from: "Bo") -> b: Int }
  and cy { call price(from: "Cy") -> c: Int }
  and deal after 2 of ana, bo, cy {
    let best = [a ?? 9999, b ?? 9999, c ?? 9999].min ?? 9999
    call order(cents: best) -> number: Text
  }
  return "{number}, of {a}, {b} and {c}"
}

test "Ana is slow, and nobody waits for her to order" {
  run main() as owner
  tool price when from == "Ana" takes 10m returns 700
  tool price when from == "Bo" returns 900
  tool price when from == "Cy" returns 800
  tool order when cents == 800 returns "order 5"
  expect called order
  expect waiting
  later 10m
  expect result == "order 5, of 700, 900 and 800"
}
```

`deal` begins the moment two have ended, with what there is then: the one still under way
is `none` in it, and stays `none` in it whenever it ends. After the block all three are there. To
stop the third instead of finishing it, use a `race`, or `first 2` below.

If too few are left for it, because an `if` left some of them out, `deal` is left out too: `number` is then none.

Which two it was is written on the journal as `deal` begins. A run picked up after a crash
goes on with the same two, even if all three have ended by then.

### Stopping some of them: `stop`, and `while`

A claim is worked on from three sides: the garage is asked for a price, the other driver for
what they saw, and the policy is read. Half way, the customer calls: there was no
accident after all. Two of the three have nothing left to do. The third goes on, because the policy
has to be looked at either way:

*Listing 11-33c: a claim that is taken back (claim/main.leash)*

```leash
use roles { owner, clerk }

type Claim { id: Text }
signal taken_back: Claim

api office {
  url: "https://office.example/api"
  tool policy(claim: Text) -> Text get "/policies/{claim}" "What the policy says."
  tool book_expert(claim: Text) -> Text once post "/experts" "Books an expert to look at the car."
  tool send_home(visit: Text) -> Text once post "/experts/off" "Calls the expert off."
}

workflow estimate(claim: Text) -> Int {
  on cancel { notify clerk "claim {claim} was taken back" }
  call book_expert(claim: claim) -> visit: Text
    undo { call send_home(visit: visit) }
  ask clerk -> price: Int { label: "What does the expert say?"  show: claim }
  return price
}

main(claim: Text = "C-7") {
  parallel price {
    run estimate(claim: claim) -> cents
  } and witness {
    ask owner -> saw: Text { label: "What did you see?"  show: claim }
  } and policy {
    call policy(claim: claim) -> covered: Text
  } and watch while price, witness {
    wait for signal taken_back where t.id == claim -> t
    stop price, witness
  }
  return "{covered}: {cents ?? 0} cents"
}

test "taken back while the expert is on the way" {
  run main() as owner
  tool policy takes 2h returns "covered"
  tool book_expert returns "visit 3"
  tool send_home returns "called off"
  later 1h
  signal taken_back(Claim { id: "C-7" })
  expect called send_home
  expect notified clerk "claim C-7 was taken back"
  later 1h
  expect result == "covered: 0 cents"
}

test "nobody takes it back, and nobody waits for that" {
  run main() as owner
  tool policy returns "covered"
  tool book_expert returns "visit 3"
  answer price with provide 80000
  answer saw with provide "a red van"
  expect called send_home 0 times
  expect result == "covered: 80000 cents"
}
```

**`stop price, witness`** ends the branches of those names, and the rest of the block goes on. A branch that is
stopped is wound up as a run that is [cancelled](ch15-01-runs.md#stopping-a-run-leash-cancel) is, and is part of the run no longer:

- It begins nothing new. A question it had put to a person is withdrawn, a wait ends, a model that is
  writing is cut off, and a lock it holds is let go of.
- A workflow under way in it plays its `undo` and its `on cancel`: the expert is called off.
- A call that does something and has been sent is waited for: what it did, it did.
- What the branch would have made is `none`, all of it, and the compiler knows: `cents` is an `Int?`. A
  branch that comes `after` it is played all the same. Where the one it waited for had not begun yet, it begins when that one would have: once what that one
  waited for is over. `after 2 of` does not count a stopped branch.

A loop is stopped with all its items in the same way: `parallel asked { for … parallel 10 { … } } and { … stop asked }`.
The step may stand anywhere inside another branch, in an `if`, a loop or a `parallel` of its own. A branch that had ended
by then stands as it is, with what it made.

Two branches may each stop the other: `parallel ana { … stop bo … } and bo { … stop ana … }`. The first to say it goes on,
and the other does nothing more, also where both come to their `stop` at the same moment.

**`and watch while price, witness`** is a branch that goes on for as long as those others do, which are written above it. Once they
have all ended it is stopped, and nobody waits for a customer who has no reason to call. It needs no `timeout`
for the same reason: something else ends it. If it has stopped one of them itself, it is let
come to its own end, so it may still say so, or put something right, in the steps after its `stop`.

What ends when is on the journal: `stop.said`, `branch.ended`, `branch.stopped`, and `branch.settled` once a stopped branch is wound up. To end the
whole block with the first that is done, use `race`; to end the whole workflow, `return`.

### Stopping a step in the middle of another branch

Sometimes only a piece of another branch has nothing left to do. `stop` takes the name of what a step
gives, wherever the step stands in there: in the middle of a sequence, in an `if`, in a loop. Here a claim
that is taken back needs no exam, no blood test and nobody to look at the car, and the file is closed as always:

*Listing 11-33d: a step out of the middle (file/main.leash)*

```leash
use roles { owner, doctor, clerk }

type Claim { id: Text }
signal taken_back: Claim

tools lab {
  url: "https://lab.example"
  tool order_blood(claim: Text) -> Text once "Orders a blood test."
  tool file(claim: Text, exam: Text) -> Text once "Files what the doctor found."
}

main(claim: Text = "C-7") {
  parallel {
    ask doctor -> exam: Text { show: "The exam of {claim}" }
    call order_blood(claim: claim) -> blood: Text
    call file(claim: claim, exam: exam ?? "not examined") -> filed: Text
  } and {
    for part in ["door", "hood"] {
      ask clerk -> looked: Text { show: "Look at the {part}" }
      say "{part}: {looked ?? "not looked at"}"
    }
  } and {
    wait for signal taken_back where t.id == claim timeout 2d -> t
    if t != none { stop exam, blood, looked }
  }
  return "{filed}, {blood ?? "no blood test"}"
}

test "taken back while the doctor is waited for" {
  run main() as owner
  tool file returns "filed"
  signal taken_back(Claim { id: "C-7" })
  expect called file(exam: "not examined")
  expect called order_blood 0 times
  expect result == "filed, no blood test"
}

test "nobody takes it back" {
  run main() as owner
  tool order_blood returns "ordered"
  tool file returns "filed"
  answer exam with provide "a sprain"
  answer looked with provide "scratched"
  answer looked with provide "bent"
  later 2d
  expect result == "filed, ordered"
}
```

A stopped step gives `none`, and the steps after it in its branch go on. That is why the compiler has you say
what they do without it: `exam ?? "not examined"`. In the first test the doctor's question is withdrawn, the blood test, which had not
begun, never is, and the file says so.

- **It stays stopped** until the `parallel` (or the loop, or the `race`) has ended. `looked` is not asked for the door, nor for the hood.
- A step that had ended stands, with what it gave.
- An `undo` right after a step goes with the step: it is played where the step was done, and not where it never began.
  One written *ahead* of a call belongs to what is around them, so it is not played when the call alone is stopped, and what the call booked stands.
  Give the two a name and stop that: `parallel booking { undo { … } call … }`, `stop booking`. `leash analyze` shows you where (`late-undo`).
- A task is stopped by its own name, `stop write`, and not by the name of what it gives. What its agent had done with its tools by then stands, for the task was
  not done: an `undo` ahead of it, the two in a branch with a name, takes that back.
- A block that has a name is stopped whole, with what it had begun inside: a loop with what its `once` begins, a `try`, a `race`, and an `if` too, `e = if big { … yield … } else { … }`.
- A branch of a `parallel` inside another branch is stopped by its name in the same way.
- A name is looked for among the branches around the `stop` first, and then inside the others.
- A workflow that is stopped in the middle of its last step has not ended: its `undo`s and its `on cancel` are played.

**Several steps, or one with no name**, are given one with a `parallel` of a single branch:

```leash,fragment
parallel {
  parallel pause { wait 3d }
  call remind(id: id)
  parallel visit {
    call book_expert(id: id) -> booked: Text
    undo { call send_home(visit: booked) }
    ask clerk -> seen: Text { label: "What did the expert see?" }
  }
} and {
  ask owner -> hurry: Bool { label: "Go there today? A no calls the visit off" }
  if hurry { stop pause } else { stop visit }
}
```

`stop pause` ends the wait, and the customer is reminded at once. `stop visit` ends the visit wherever it stands, and sends the expert home if one was
booked. A `parallel` of one branch is for this only, and is refused where no `stop` names it.

**In a loop with `parallel`**, `stop price` ends the step `price` of all the *other* items. Here every dealer is asked for a door, and the first
price that will do lets the others off. Each of them still gets a word:

*Listing 11-33e: one offer that will do (offers/main.leash)*

```leash
use roles { owner, dealer }

tools post {
  url: "https://post.example"
  tool thank(who: Text, words: Text) -> Text once "Writes to a dealer."
}

main(dealers: List<Text> = ["north", "south", "east"], enough: Int = 40000) -> Text {
  offers = for who in dealers parallel 10 {
    ask dealer -> price: Int { show: "The door of claim C-7, {who}: your price, in cents" }
    if price != none && price < enough { stop price }
    let words = if price == none { "The door is found, thank you." } else { "Your price: {price} cents." }
    call thank(who: who, words: words)
    yield if price == none { "{who}: let off" } else { "{who}: {price}" }
  }
  return offers.join(", ")
}

test "the second price will do" {
  run main() as owner
  tool thank returns "sent"
  answer price with provide 52000
  answer price with provide 38000
  expect result == "north: 52000, south: 38000, east: let off"
  expect called thank(who: "east", words: "The door is found, thank you.")
}

test "none will" {
  run main() as owner
  tool thank returns "sent"
  answer price with provide 52000
  answer price with provide 47000
  answer price with provide 61000
  expect result == "north: 52000, south: 47000, east: 61000"
}
```

```text
ok    the second price will do  (29 events)
ok    none will  (29 events)
2 test(s), 0 failed
```

The question to the east is withdrawn, its `price` is `none`, and it goes on to its thanks. An item that begins later never puts the question.
Use `first 1` instead where nothing is left to do for the others: that stops them whole. An item is not told apart by its number,
and a loop that counts failures, with `trip`, has no such `stop`.

**In a `race`** a step in another way is ended in the same way, and that way goes on without it. It may still come in first.

A `stop` does not reach everything. Not a step inside a workflow that is `run`: stop the `run` itself. And what comes later in its own line of work is
left out with an `if`.

### As many as an input says

`for … parallel 4` plays four items of a list at once. The number may be a value of the
run, so that whoever starts it says how hard it may work:

*Listing 11-34: at most so many at once (main.leash)*

```leash
use roles { owner }

api shop {
  url: "https://shop.example/api"
  tool price(item: Text) -> Int get "/price/{item}" "What it costs, in cents."
}

main(items: List<Text> = ["lamp", "desk", "sofa", "rug"], at_once: Int = 2) {
  prices = for item in items parallel at_once {
    call price(item: item) -> cents: Int
    yield cents
  }
  return "{prices.sum} cents in all"
}

test "all of them, two at a time" {
  run main() as owner
  tool price returns 1000
  expect called price 4 times
  expect result == "4000 cents in all"
}
```

```text
ok    all of them, two at a time  (17 events)
1 test(s), 0 failed
```

```bash
leash run . at_once=8
```

It is read as the loop begins, and has to be between 1 and 1 000. The results come in
the order of the list, whichever item ends first.

### What time it is: `now()`

The run in Listing 11-31 reads the time with `let left = now()`. It is a step:
the moment is written on the journal (`now.read`) and a run played again after
a crash reads the same one. `started` is the moment the run began, and does
not move; `now()` is the moment the step is reached. Both are texts such as
`"2026-12-22T22:11:18Z"`, and `from.minutes_until(to)` says how far apart two
are ([Time and durations](std/time.md)).

## The first of them: `race`

A `race` runs its ways side by side and goes on with the first to end. The
others are stopped. This one waits for a person, and for no longer than it
should:

*Listing 11-35: an answer, or a time (late/main.leash)*

```leash
use roles { owner }

main(order: Text = "A-17") {
  answer = race {
    ask owner -> ok: Approval { label: "Send it before it is paid?"  show: order }
    yield "sent: the owner said so"
  } or {
    wait 2s
    yield "kept back: nobody answered in time"
  }
  return "{order} {answer}"
}
```

```bash
leash run late --view lines
```

```text
#1    1             main             run.started         main by owner  plan c08b58e993aa…
#2    1             main             workflow.started    
#3    1.2[1]        wait[1]          wait.started        for 2s
#4    1.1[0]        ok[0]            ask.waiting         owner: Send it before it is paid?  [approve | reject]
#5    1.2[1]        wait[1]          wait.done           
#6    1             main             race.won            way 2 of 2 came in first
#7    1             main             race.settled        the others have ended
#8    1             main             workflow.done       
#9    1             main             run.done            A-17 kept back: nobody answered in time
-- done
"A-17 kept back: nobody answered in time"
```

The question was withdrawn: an answer given now is refused, with the reason.
With `wait 2d` in place of `wait 2s`, the run would be parked and take no
process while it waits, as any [wait](ch11-02-waiting.md) does.

A `race` that has a name gives what the way that came in yields, so each way
yields, since any of them may be the first:

*Listing 11-36: a way that gives nothing (main.leash)*

```leash,fails
main(order: Text = "A-17") {
  answer = race {
    wait 1s
    yield "packed"
  } or {
    wait 2s
  }
  return "{order} {answer}"
}
```

```text
main.leash:5:3: `answer = race ...` needs a `yield` in each of its ways: any of them may come in first
       5 |   } or {
         |   ^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A way holds any steps: a signal to wait for, a workflow to `run`, a loop.
`race { run packing(order) -> sent  yield sent } or { wait for signal
order_withdrawn … }` stops a whole piece of work when a customer changes
their mind.

### When a way fails

Usually, a way that fails fails the race, as any step fails its workflow. When
the ways are different means to one end, one of them failing is no reason to
give up. `isolated as lost` sets it aside, and the race fails only once every
way has; `lost` then lists, for each, its position and the reason:

*Listing 11-37: the same question to two models, and a minute at most (quote/main.leash)*

```leash
use roles { owner }

agent quick   { provider: anthropic  model: "claude-haiku-5-5" }
agent careful { provider: openai     model: "gpt-5-mini" }

main(question: Text = "Does the teapot keep tea warm?") {
  answer = race isolated as lost {
    task here -> a: Text { by: quick  goal: question  ensure a.words <= 40 }
    yield a
  } or {
    task there -> b: Text { by: careful  goal: question  ensure b.words <= 40 }
    yield b
  } or {
    wait 60s
    yield "We will write to you."
  }
  return answer
}

test "the second model is faster" {
  run main() as owner
  task here takes 50s returns "Yes, for an hour."
  task there takes 3s returns "It does, for about an hour."
  later 4s
  expect done
  expect result == "It does, for about an hour."
}

test "both are too slow" {
  run main() as owner
  task here takes 5m returns "Yes, for an hour."
  task there takes 5m returns "It does, for about an hour."
  later 61s
  expect result == "We will write to you."
}
```

```text
ok    the second model is faster  (20 events)
ok    both are too slow  (16 events)
2 test(s), 0 failed
```

In a test, nothing takes any time unless the test says so. `task here takes
50s returns …` says when this answer comes, and `later 4s` lets that much
time go by. Without `takes`, the first way written is the first to end.

### What becomes of the others

They are stopped as a run is when [somebody cancels
it](ch15-01-runs.md), and only then does the workflow go on past the race's
end (`race.settled`):

| What was under way | What happens |
|---|---|
| a model writing its answer | the run stops listening and closes the connection. The provider may still charge for what was written |
| a call that only reads (a `get`, or a tool marked `reads`) | its answer is not waited for |
| a call that acts, or that has an `undo`, already sent | it is waited for, and its answer is written on the journal: what was done outside is known |
| a question to a person | it is withdrawn, and a late answer is refused |
| a wait, or a wait for a signal | it ends |
| a signal it had taken, and done nothing with yet | it is the run's again: [the next wait finds it](#a-signal-that-was-heard-for-nothing) |
| [items of a queue](ch12-03-notes.md#taken-not-shared) it had taken, and not dealt with | they are ready again |
| a [lock](ch12-04-locks.md) | the way ends what it was doing under it and lets go |
| a workflow begun with `run` | its `on cancel` is played: this is where what was half done is put right |

A race does not undo what a way has done, unless the way says how: an [`undo`](ch10-03-undo.md#undoing-what-came-too-late) next to the
step. If two ways both charge a card, both may have charged it by the time one of them comes in: give each
charge its `undo`, or, better, put the act that must happen once after the race.

### What the one that was stopped had written

A person who presses Esc has read the beginning of the answer, and the
conversation goes on from there. `work(tell).so_far` is how far the task `tell` had got:

*Listing 11-38: a story somebody stops (main.leash)*

```leash
use roles { owner }

agent teller { provider: local  model: hub::text::qwen3_4b }

signal esc: Text

main(asks: Text = "Tell me a story.") -> Text {
  agent: teller
  race {
    task tell -> story: Text { goal: "{asks}"  ensure story.words <= 900 }
  } or {
    wait for signal esc -> pressed
  }
  return work(tell).so_far
}

test "stopped in the middle" {
  run main() as owner
  task tell takes 30s so_far "Once upon a time there was" returns "never seen"
  signal esc("enough")
  expect result == "Once upon a time there was"
}

test "told to the end" {
  run main() as owner
  task tell takes 30s returns "Once upon a time there was a fox. The end."
  later 30s
  expect result.ends_with("The end.")
}
```

```text
ok    stopped in the middle  (12 events)
ok    told to the end  (16 events)
2 test(s), 0 failed
```

When the task ends in time, `so_far` is its whole answer. When it is stopped, or its
model fails in the middle, it is what had come by then, and it is on the journal. A task that never
began gives an empty text. In a test, `takes 30s so_far "…"` says what the model has written
while it is waited for. The other fields of `work(…)` are in [What the one before
did](ch05-03-variants.md#what-the-one-before-did-worktask).

## Enough of them: `first N`

A `for` may be content with some of its items. `parallel 3 first 2` begins
three and stops once two have yielded something:

*Listing 11-39: two votes of three (votes/main.leash)*

```leash
use roles { owner }

agent reader {
  provider: anthropic
  model:    "claude-haiku-5-5"
  on fail { retry 1  notify owner "A review could not be read"  abort }
}

main(review: Text = "Best teapot ever!!!") {
  agent: reader
  yes = for angle in ["the words", "what is said of the product", "how sure it sounds"] parallel 3 first 2 {
    task judge_it -> invented: Bool {
      goal: "Look at {angle}. Was this written by somebody who never had the product? {review}"
      ensure invented.exists
    }
    if invented { yield angle }
  }
  return if yes.len >= 2 { "hidden, because of {yes.join(" and ")}" } else { "shown" }
}

test "two are enough" {
  run main() as owner
  task judge_it returns true
  expect result == "hidden, because of the words and what is said of the product"
}

test "one is not" {
  run main() as owner
  task judge_it when angle == "the words" returns true
  task judge_it returns false
  expect result == "shown"
}
```

```text
ok    two are enough  (19 events)
ok    one is not  (23 events)
2 test(s), 0 failed
```

What counts is an item that **yields**. The `if` has no name here, so what it
yields goes to the loop around it, and an item whose reader says no yields
nothing and is not counted. If the list ends before there are enough, the loop
gives what it has, and the program says what that means: here, `yes.len >= 2`.

### Go on with the first, and finish the rest: `once`

`first 2` stops the items that are left. With `once 2` after the loop, they are finished, and
something else goes on in the meantime:

*Listing 11-39a: publish after two reviews, read them all (publish/main.leash)*

```leash
use roles { owner, reviewer }

main(reviewers: List<Text> = ["Ana", "Bo", "Cy"]) {
  notes = for who in reviewers parallel 10 {
    ask reviewer -> note: Text { label: "What do you say of it?"  show: who }
    yield "{who}: {note}"
  } once 2 as early {
    notify owner "Two have answered: {early.join(", ")}"
  }
  return notes.join("\n")
}

test "the owner hears of it after two" {
  run main() as owner
  answer note when who == "Cy" with provide "fine"
  answer note when who == "Ana" with provide "good"
  expect waiting
  expect notified owner "Two have answered: Cy: fine, Ana: good"
  answer note when who == "Bo" with provide "late, but good"
  expect result == "Ana: good\nBo: late, but good\nCy: fine"
}
```

`early` holds what the first two yielded, in the order they came, and the block is the only
one that reads it. The loop's own result is in the order of the list, as ever. If fewer than two come in,
the block is not played.

How many are enough may depend on what they say. A condition that reads `early` is asked again each
time an item comes in, and the block is played as soon as it holds:

```leash,fragment
votes = for who in board parallel 20 {
  ask member -> yes: Bool { label: "Do we buy it?"  show: who }
  yield yes
} once early.count(y => y) * 2 > board.len as early {
  notify owner "It is settled: more than half have said yes"
}
```

### Items that come while it goes on

A claim is opened for an accident, and more claims for the same accident come in while the
first is being settled. The list cannot hold them, for nobody knows how many there will be:

*Listing 11-39b: every claim of one accident (claims/main.leash)*

```leash
use roles { owner, clerk }

type Claim { accident: Text, what: Text }
signal claim: Claim

main(accident: Text, claims: List<Claim>) {
  settled = for c in claims and each signal claim where c.accident == accident parallel 5 {
    ask clerk -> cents: Int { label: "How much for this?"  show: c.what }
    yield cents
  }
  return "{settled.len} claims, {settled.sum} cents"
}

test "one more while the first is under way" {
  run main(accident: "A7", claims: [{ accident: "A7", what: "a door" }]) as owner
  signal claim({ accident: "A7", what: "a lamp" })
  signal claim({ accident: "B1", what: "another accident" })
  answer cents when c.what == "a door" with provide 40000
  expect waiting
  answer cents when c.what == "a lamp" with provide 9000
  expect result == "2 claims, 49000 cents"
}
```

Each signal that fits is one more item, played beside the others, up to five at once. The
loop ends when none is under way: a claim that comes after that is not one of its items, and is there for
whichever step waits for it next.

`until` says when the loop takes no more, however many are still under way. `until once` goes with the
`once` that follows the loop: when it has what it asks for, the items are those there are.

```leash,fragment
moved = for s in first and each signal more where s.rig == id until once parallel 50 {
  ask clerk -> there: Text { label: "Ship it"  show: s.what }
  yield s.what
} once early.len >= enough as early {
  notify owner "invoice {early.join("+")}"
}
```

`until yard.closed` goes by a condition instead. It is asked before each signal is taken, of the
[notes](ch12-03-notes.md) as they stand then, so any item of the loop, a step beside it or another run can close it.
(A `where` says which signals are meant. A note it reads is the one the loop began with.)

### A deadline for each item

The same rule makes a `race` with no name useful inside a loop. One of its
ways may yield and the other not:

*Listing 11-40: a week for each guest (remind/main.leash)*

```leash
use roles { owner }

main(guests: List<Text> = ["Ana", "Bo", "Cy"]) {
  coming = for guest in guests parallel 10 {
    race {
      ask owner -> said: Text { label: "Is this guest coming?"  show: guest }
      if said == "yes" { yield guest }
    } or {
      wait 7d
    }
  }
  return "coming: {coming.join(", ")}"
}

test "one never answers, and the others are not held up for ever" {
  run main() as owner
  answer said when guest == "Ana" with provide "yes"
  answer said when guest == "Cy" with provide "no"
  later 8d
  expect done
  expect result == "coming: Ana"
}
```

```text
ok    one never answers, and the others are not held up for ever  (24 events)
1 test(s), 0 failed
```

`answer said when guest == "Ana" …` picks one question of the three the loop
asks, as `when` does on a `task` line ([Tests](ch14-01-tests.md)). Nobody
answers for Bo, and eight days later the loop ends without them.

## To be done with all of it: `return`

A `return` ends the workflow from wherever it stands: a branch, a way of a `race`, an
item of a loop, a round of a `repeat`. The others are stopped as they are when a race is won:

*Listing 11-40a: an order somebody may withdraw (withdraw/main.leash)*

```leash
use roles { owner, customer }

type Word { order: Text }
signal withdraw: Word

main(order: Text = "A-17") {
  parallel {
    ask owner -> ok: Approval { label: "Is the stock there?"  show: order }
    wait 2d
    let sent = "{order} is sent"
  } and {
    wait for signal withdraw where w.order == order timeout 2d -> w
    if w != none { return "{order} is withdrawn" }
  }
  return sent
}

test "withdrawn while the stock is looked at" {
  run main() as owner
  later 1h
  signal withdraw({ order: "A-17" })
  expect result == "A-17 is withdrawn"
}

test "not withdrawn" {
  run main() as owner
  answer ok with approve
  later 2d
  expect result == "A-17 is sent"
}
```

The owner's question is withdrawn with the order: nobody is left with a question about
something that will not be sent. `return` ends the workflow it is written in. One that was `run` by another
hands it that result, and the other goes on.

In a loop of items side by side, the first item to `return` ends the workflow. To leave the
loop only, and go on after it, an item yields and the loop is told `first 1`.

## A signal that was heard for nothing

A way of a race takes the signal `claim_changed`, asks a clerk what to make of it, and loses. Nobody has done anything
with that signal, so it is not lost: it is the run's again, and the next `wait for signal claim_changed` has it at once. So it is wherever
work is given up: by a `stop`, by the end of a `try within`, by a `return`, or because one beside it failed.

It counts as used once a step after the wait has done something: called a tool (one that only reads, too), begun a task, written a note, said
or sent something. These are no use of it:

- a question put to a person, answered or not, and what the program works out by itself;
- what another branch did beside it;
- what an `on cancel` or an `undo` did as the work was given up.

Work that failed *by itself*, or came to its end, has had its turn with the signals it took. So a `try` that begins again does not hear the
same signal twice (what it had taken [from a queue](ch12-03-notes.md#taken-not-shared) it does find again). Take it before:

```leash,fragment
wait for signal claim_changed timeout 9d -> changed
done = try { … changed … yield … } on fail { retry 2  skip }
```

## Summary

`parallel` begins several steps at once and waits for all of them; with
`and`, each branch has steps of its own that follow one another. A branch with a name can be waited
for by another, `after` it, or after some of several. `race` goes
on with the first way to end, and stops the others cleanly: questions are
withdrawn, locks let go of, `on cancel` played, and a tool call already made
is waited for. `first N` stops a loop once enough items have yielded; `once N` goes on
beside it. `return` stops everything the workflow has under way, and ends it. A signal
that was taken by work that is given up, and not used, is there for the next wait. All of
it is on the journal, so a run that dies in the middle of a race picks up the
same race, and one that was won stays won.

[Workflow patterns](appendix-07-patterns.md) lists forty-three known ways
to split, join, choose and stop work, and how each is written. The next
section, [A run that lives for years](ch11-06-long-lives.md), is about work that has
no end.
