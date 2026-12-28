# Tests

A test says that a workflow does what it is written to do: which steps it
plays, in which order, what it asks of people, which tools it calls with
which values, and how it ends. It does this without a model. Wherever the
real run would ask a model or a person, the test says what they answer, and
the engine plays everything else for real.

This section writes the tests of a small support desk, one at a time, and
reads what `leash test` says about each.

## The desk and its first test

The desk takes an order number and a customer's message. A model sorts the
message (a refund, a question, something else), the engine looks the order
up in the shop's API, the owner approves any refund before it is made, and a
model writes the answer to the customer.

*Listing 14-1: the support desk and its first test (desk/main.leash)*

```leash
use roles { owner, support }

agent clerk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

type Kind = "refund" | "question" | "other"
type Order { id: Text, cents: Int, delivered: Bool }

api shop {
  url: "https://shop.example/api"
  key: SHOP_TOKEN
  tool find_order(id: Text) -> Order            get  "/orders/{id}"        "One order, by its number."
  tool refund(id: Text, cents: Int) -> Text once post "/orders/{id}/refund" "Refund an order."
}

workflow main(order: Text, message: Text) -> Text {
  agent: clerk
  access { run: [support, owner]  decide: [owner] }

  kind: Kind = task sort {
    goal:      "What does this customer want? {message}"
    unchecked: ok
  }

  call find_order(id: order) -> o: Order

  if kind == "refund" {
    ask owner -> ok: Approval { label: "Refund this order?"  show: o }
    call refund(id: o.id, cents: o.cents) -> receipt: Text
  }

  reply: Text = task answer {
    goal: "Answer the customer about order {order}: {message}"
    ensure reply.contains(order)  else "it names the order"
    ensure reply.words <= 60      else "at most sixty words"
  }
  return reply
}

test "a refund is approved, then the customer is answered" {
  run main(order: "A-17", message: "The lamp came broken, I want my money back.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  answer ok with approve
  tool refund returns "refunded 4500"
  task answer returns "Your order A-17 is refunded: 45.00 will be back on your card within a week."
  expect done
  expect result.starts_with("Your order A-17")
}
```

Everything above the `test` block is the program, as earlier chapters built
programs: an agent, two types, an `api` with two tools, and one workflow.
The test is the last nine lines. It plays this run:

1. `main` is begun with these inputs, as the role `support`.
2. Task `sort` asks the model what the message is. The test answers for the
   model: `"refund"`.
3. `call find_order` goes to the shop's API. The test answers for the API:
   an `Order` of 4500 cents, delivered.
4. The `if` takes its first branch, since `kind` is `"refund"`, and the run
   asks the owner. The test answers for the owner: approve.
5. `call refund` is answered by the test, then task `answer` is, with a
   reply of sixteen words.
6. The run ends. The test expects it ended `done`, and that its result
   begins as it should.

Run it with `leash test`, from the program's folder:

```bash
leash test .
```

```text
ok    a refund is approved, then the customer is answered  (24 events)
1 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/answer
      `reply` would pass as its input `order` given back (A-17)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

The first line is the verdict: the test passed, and the run it played wrote
24 events to its journal. The block after the count is about the program,
not the test; it is explained in [What the checks would let
through](#what-the-checks-would-let-through) below, and we will fix what it
found.

Notice what did not happen. `ANTHROPIC_API_KEY` and `SHOP_TOKEN` are not
set, and `shop.example` does not exist: a test needs neither. The plan, the
branch, the type checks on the order, the `ensure` checks on the reply and
the question to the owner were all played by the engine that plays real
runs.

## The form of a test

```leash,fragment
test "<what it shows>" {
  run <workflow>(<input>: <value>, ...) [as <role>]
  <what the agents, tools and people answer>
  expect <outcome or condition>
  ...
}
```

- **`test "..."`** names the test. The name is what `leash test` prints, so
  write it as a sentence that says what the test shows.
- **`run`** begins the run: the workflow, its inputs by name, and the role
  it is begun as. The role is held to the workflow's `access` as for a real
  run. A test has one `run`, or [several](#several-runs-in-one-test).
- **The scripted lines** say what each outside party answers when the run
  reaches it: `task` for a model doing a task, `tool` for a tool, `answer`
  for a person, `judge` for a model judging, and a few more below.
- **`expect`** lines say what must hold once the run has gone as far as it
  can. A test needs at least one.

What a test says is held to the types by `leash check`, as the program is:
`expect result.lenn == 2` is refused before the test is played, where it would
otherwise fail as if the program were wrong.

### Scripted answers

`task sort returns "refund"` says what the agent of task `sort` hands in.
The value is held to the task's type exactly as a model's would be: a
`Kind` must be one of its three words, an `Order` must have its three
fields. A value of the wrong type fails the test where a model's wrong
answer would fail an attempt.

`tool find_order returns Order { ... }` says what a tool answers when the
run calls it, whether the engine calls it (`call`) or a model does from
inside a task. No request leaves the machine.

`answer ok with approve` answers the question named `ok`, the name after
`->` in the `ask`. An `Approval` takes `approve`, `reject`, `retry` or
`abort`; a question of another type takes `provide` and a value
(`answer address with provide "12 rue Haute"`).

Write the lines in the order the plan reaches them, as Listing 14-1 does:
the test then reads as the story of the run. The engine does not need that
order across names (a `task` line is found by its task, a `tool` line by its
tool), so moving the `tool refund` line above `task sort` changes nothing.
Order matters among lines of the same name: two `answer ok` lines answer
the first and the second question named `ok`, in the order of the plan.

## A test cannot pass by accident

A test that passes because it checked nothing is worse than no test. Leash
refuses or fails a test in each of the ways it could pass by accident.

A test that names something the program does not have is refused before
anything runs. Here the test speaks of a task `reply`, but the task is
called `answer` (`reply` is the name of its result):

*Listing 14-2: a test that names a task the program does not have*

```leash,fails
use roles { support }

agent clerk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

workflow main(order: Text, message: Text) -> Text {
  agent: clerk
  access { run: [support] }
  reply: Text = task answer {
    goal: "Answer the customer about order {order}: {message}"
    ensure reply.contains(order)  else "it names the order"
  }
  return reply
}

test "a question is answered" {
  run main(order: "A-17", message: "When does my lamp arrive?") as support
  task reply returns "Order A-17 leaves our workshop tomorrow."
  expect done
}
```

```text
main.leash:21:3: test "a question is answered": `task reply`: no task `reply`
      21 |   task reply returns "Order A-17 leaves our workshop tomorrow."
         |   ^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The same holds for a tool, an input, a role, a question, a step and an
event name: `expect event ensure.failled` is refused with
`` `ensure.failled` is not an event a run writes ``. Rename `task reply` to
`task answer` and the test compiles.

The same holds for every name a value of the test reads. `run main(order: A17, ...)`,
with the quotes forgotten, is refused under the word itself: ``test "a
question is answered": `A17` is not defined here: a text is written in
quotes, `"A17"`, and nothing of the run is read here``. What `run`, `given`,
`signal`, `answer ... provide` and a tool's `returns` are given is written
out; the `when` of a tool reads the call's arguments; a `task` line reads
what the task can read.

Four more mistakes compile and then fail. Each is shown here on the desk of
Listing 14-1, with one test changed.

**A step the test says nothing about.** A test for a question, that forgets
to say what task `answer` hands in:

```leash,fragment
test "a question is answered" {
  run main(order: "A-17", message: "When does my lamp arrive?") as support
  task sort returns "question"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: false }
  expect done
}
```

```text
FAIL  a question is answered
        ./main.leash: task `answer` ran, but the test does not say what it does
        ./main.leash:47: expected done, the run is failed (main/answer: agent `clerk`: this test does not say what task `answer` does)
1 test(s), 1 failed
```

The engine does not invent an answer for a model. A task that runs with no
line for it fails, and the test says so.

**A tool the test does not answer.** A refund that is approved, with no `tool refund` line:

```leash,fragment
test "a refund" {
  run main(order: "A-17", message: "Broken. Money back please.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  answer ok with approve
  task answer returns "Your order A-17 is refunded."
  expect done
}
```

```text
FAIL  a refund
        ./main.leash: tool `refund` was called, but the test does not say what it answers: add `tool refund returns ...`, or `tool refund fails "..."`
        ./main.leash: the 1st `task answer` line never answered: task `answer` never ran
        ./main.leash:49: expected done, the run is failed (`call refund`: this test does not say what tool `refund` returns)
1 test(s), 1 failed
```

It fails wherever the call was made: an agent whose tool fails may go on and
hand in all the same, and a test that says nothing of the tool would not show it.

**An answer nobody asked for.** The same test with an `answer ok with
approve` line, and a `task answer` line:

```leash,fragment
test "a question is answered" {
  run main(order: "A-17", message: "When does my lamp arrive?") as support
  task sort returns "question"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: false }
  answer ok with approve
  task answer returns "Order A-17 leaves our workshop tomorrow."
  expect done
}
```

```text
FAIL  a question is answered
        ./main.leash: `answer ok with approve` was never asked for
1 test(s), 1 failed
```

The run ended `done`, as expected, but a question is never asked for a
question message: the `if` took no branch. A line that was never used means
the test's author believed the run went somewhere it did not, so the test
fails. The same holds of a `task` line that never answered, because the task
never ran or other lines always answered first (``the 1st `task answer` line
never answered: task `answer` never ran``), and of a `tool` line the other
lines for that tool always answered first. A `tool` line for a call that was
never made is allowed: a test that shows a gate, a no or a limit keeps a call
from being made may say what that call would have answered. So is a `task`
line for a task the run reached but stopped before its model was asked, such
as an item of a `parallel` loop that a sibling's failure cut short.

**A question left open.** A refund with no `answer` line:

```leash,fragment
test "a refund" {
  run main(order: "A-17", message: "Broken. Money back please.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  tool refund returns "refunded 4500"
  task answer returns "Your order A-17 is refunded."
  expect done
}
```

```text
FAIL  a refund
        ./main.leash:49: expected done, the run is waiting (waiting on `ok`: Refund this order?)
1 test(s), 1 failed
```

With nobody to answer, the run parks at the question, as a real run would,
and ends the test `waiting`. Each failure names what was expected, what
happened, and where.

## Several attempts: `then returns`

A task's `ensure` checks are the heart of a program, and a test should see
them refuse something. `task t returns A then returns B` scripts two
attempts: the first hands in `A`; if `A` is refused, the second attempt
hands in `B`. With more `then returns`, each answers the next attempt, and
the last answers every attempt after. An attempt that waits on a person,
for an approval of one of its calls, is one attempt before and after the
answer: no `then` is spent on the wait (see
[Approvals](ch09-02-approvals.md#a-person-says-yes-to-each-call-approve)).

An attempt may have several turns: the agent calls a tool, reads the answer, and calls
another. They are written with `then` as well: `task look calls search(q: "wool")
then calls open(id: "7") then returns "Wool is in stock."` is one attempt of three turns. A part
that says what is called, and not how the attempt ends, goes on to the next part.

The desk's `answer` task has two checks, and `leash test` told us above that
they let a bad reply through: the order number alone, `"A-17"`, names the
order and is under sixty words. Listing 14-3 adds the check that closes that
hole, `ensure reply.words >= 8`, and a test whose model hands in exactly that
bad reply first. It also gives the owner's question a timeout, and adds four
tests for the other ways a run can end.

*Listing 14-3: the desk with a closed hole, a reminder, and five tests (desk/main.leash)*

```leash
use roles { owner, support }

agent clerk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

type Kind = "refund" | "question" | "other"
type Order { id: Text, cents: Int, delivered: Bool }

api shop {
  url: "https://shop.example/api"
  key: SHOP_TOKEN
  tool find_order(id: Text) -> Order            get  "/orders/{id}"        "One order, by its number."
  tool refund(id: Text, cents: Int) -> Text once post "/orders/{id}/refund" "Refund an order."
}

workflow main(order: Text, message: Text) -> Text {
  agent: clerk
  access { run: [support, owner]  decide: [owner] }

  kind: Kind = task sort {
    goal:      "What does this customer want? {message}"
    unchecked: ok
  }

  call find_order(id: order) -> o: Order

  if kind == "refund" {
    ask owner -> ok: Approval {
      label: "Refund this order?"
      show:  o
      timeout 48h then notify owner "A refund has waited two days for you"
    }
    call refund(id: o.id, cents: o.cents) -> receipt: Text
  }

  reply: Text = task answer {
    goal: "Answer the customer about order {order}: {message}"
    ensure reply.contains(order)  else "it names the order"
    ensure reply.words >= 8       else "a sentence, not a number"
    ensure reply.words <= 60      else "at most sixty words"
  }
  return reply
}

test "a refund is approved, then the customer is answered" {
  run main(order: "A-17", message: "The lamp came broken, I want my money back.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  answer ok with approve
  tool refund returns "refunded 4500"
  task answer
    returns "A-17"
    then returns "Your order A-17 is refunded: 45.00 will be back on your card within a week."
  expect done
  expect result.starts_with("Your order A-17")
  expect event ensure.failed in answer
  expect event tool.called
}

test "a question needs no one's yes" {
  run main(order: "A-17", message: "When does my lamp arrive?") as support
  task sort returns "question"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: false }
  task answer returns "Your order A-17 leaves our workshop tomorrow and reaches you on Friday."
  expect done
}

test "a refund the owner turns down fails the run" {
  run main(order: "A-17", message: "I want my money back.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  answer ok with reject
  expect failed
}

test "two days without an answer: the owner is reminded" {
  run main(order: "A-17", message: "Money back, please.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  later 49h
  expect waiting
  expect event notify.sent
}

test "the customer gives up before the owner answers" {
  run main(order: "A-17", message: "Money back, now.") as support
  task sort returns "refund"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: true }
  cancel as support "the customer withdrew"
  expect cancelled
}
```

```bash
leash test .
```

```text
ok    a refund is approved, then the customer is answered  (32 events)
ok    a question needs no one's yes  (19 events)
ok    a refund the owner turns down fails the run  (15 events)
ok    two days without an answer: the owner is reminded  (13 events)
ok    the customer gives up before the owner answers  (13 events)
5 test(s), 0 failed
```

The block about checks is gone: with the new `ensure`, every wrong result
`leash test` tried is refused. In the first test, `"A-17"` is handed in,
refused by `reply.words >= 8`, and the second attempt passes; `expect event
ensure.failed in answer` holds because the refusal is in the journal. The
run has 32 events now, against 24 before: the refused attempt is on record.

`returns … then returns …` counts attempts of one execution of the task.
Inside a `for` loop, each item begins the count again, so a line that is
refused once is refused once for each item; inside a `repeat`, each round
does. An answer that was never asked for fails the test, as a line that was never used does: the
second `returns` says that the first one is refused, and it was taken.

For a tool, the turns are counted for each set of inputs: `tool stock returns 3 then returns 2` answers
`stock(id: 1)` with 3, then `stock(id: 2)` with 3 too, and `stock(id: 1)` again with 2.

A model can also not answer at all, and a tool can fail. `fails`, in the
place of `returns`, says so, with the words of the failure:

```leash,fragment
task answer fails "529 overloaded" then returns "Order A-17 is on its way, Ana."
tool refund_order fails "503 service unavailable" then returns "refunded"
tool job_state returns "queued" then returns "running" then returns "done"
```

Leash reads the kind of the failure from the words, as it does from a real
one ([Kinds of failure](ch10-02-kinds.md)): the first line plays the `on fail
transient` of the task, if it has one, then its second attempt. The last line
shows that a tool's answers go on in turn as well, which is how a loop that
asks until a job is done is tested. A tool's answers are counted for each set
of arguments by itself: ten jobs asked about side by side are each queued,
then running, then done. A number at the head of the words is read as the
service's status: `fails "503 busy"` is a service that answered 503.

### An answer that takes its time: `takes`

Where the program goes on with whichever comes first, a test has to say what is
slow:

*Listing 14-4: a writer who may be too slow (main.leash)*

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") -> Text {
  agent: writer
  letter = race {
    note: Text = task draft {
      goal: "A welcome note for {name}"
      ensure note.contains(name) else "it names the person"
      ensure note.words <= 60    else "at most sixty words"
    }
    yield note
  } or {
    wait 10m
    yield "Welcome, {name}!"
  }
  return letter
}

test "a writer that is too slow is not waited for" {
  run main() as owner
  task draft takes 20m returns "Welcome aboard, Ana."
  later 10m
  expect result == "Welcome, Ana!"
}

test "one that is in time writes the letter" {
  run main() as owner
  task draft takes 2m returns "Welcome aboard, Ana."
  later 2m
  expect result == "Welcome aboard, Ana."
}
```

```text
ok    a writer that is too slow is not waited for  (12 events)
ok    one that is in time writes the letter  (17 events)
2 test(s), 0 failed
```

`takes 20m` says that the answer comes after twenty minutes of the test's
clock, which a `later` line moves. No test waits for real. `tool fetch takes 5s
returns ...` says it of a tool, called by the program or by an agent. `task draft takes 20m so_far "Welcome ab"
returns ...` says what the model has written while it is waited for, for a program that [reads
it](ch11-05-side-by-side.md#what-the-one-that-was-stopped-had-written).

A `wait` of an hour or less needs no `later`: the run would sleep through it, so the test's clock
goes on by as much and the run with it, also where two ways of a `race` only wait. So does the pause between two tries
(`retry 5 backoff 30s`): what a run reads of the time (`now()`), and the other way of its `race`, see it go by. A longer
`wait`, an answer that `takes` its time, a question, a signal and a [lock](ch12-04-locks.md) held by another are waited for: say
`later 3d`, `answer` or `signal`. What comes after them, a `wait 2s` once the lock was had, passes within that `later`.

Nothing else moves the test's clock, however slow the machine is that plays it. A test whose run still waits at its end says for what:

```text
FAIL  one that is in time writes the letter
        main.leash:31: expected result == "Welcome aboard, Ana.", the run is waiting (the answer of `draft` takes 2m: a `later 2m` in the test lets that go by; in a `wait` of 10m)
```

Where a [`try`](ch10-01-on-fail.md#several-steps-that-are-one-piece-of-work-try) begins again, a line goes on where it was: `task draft fails "busy" then returns "Welcome, Ana."` fails the first
try, and answers the second.

A wait until an hour of the day (`wait until begun.next_at("18:00", "Europe/Paris")`) lasts as long as it is from now to then. Without a `clock` line, a
test begins at the moment you play it, so the same test sleeps through that wait at half past five and stands still in the
morning. Give such a test its `clock`.

A signal is kept for [seven days](ch11-02-waiting.md#exactly-once), or for as long as it says (`kept 30d`), for a run that has not come to its wait, and then let go of. So
it is in a test: a `signal` line, `later 8d`, and a run that asks for it only then does not have it.

## How a run can end

`expect done` is one of five outcomes, the same five a real run has:

| Outcome | The run |
|---|---|
| `expect done` | returned its result |
| `expect failed` | stopped on a failure: a task out of attempts, a no to an `Approval`, an `abort` |
| `expect waiting` | is parked: a question nobody in the test answers, a `wait` that has not come. Above a `later`, an `answer` or a `signal`, it says that the run was waiting for that line |
| `expect cancelled` | was told to stop (`cancel as`) |
| `expect refused` | was never begun: the role, the inputs or the context were not allowed |

The four new tests of Listing 14-3 each end one way:

- **`answer ok with reject`**: a no to an `Approval` fails the step, and the
  run with it. The refund is never called, and `expect failed` holds. `reject "too
  early"` gives the reason, for a program or an agent that reads it.
- **`later 49h`**: time goes by in the test as it would on the server, stopping at each
  moment something waits for on the way (two `wait 1h` in a row both end within a
  `later 3h`), 200 of them at most. The
  question's `timeout 48h then notify owner ...` fires once the 48 hours
  are past; the question stays open, so the run is still `waiting`, and the
  journal holds a `notify.sent`. `later` also lets a `wait 3d` come, or a
  `wait for signal ... timeout` run out.
- **`cancel as support "the customer withdrew"`**: the run is told to stop
  where it waits, as `leash cancel` would tell it
  ([Runs and journals](ch15-01-runs.md)). A role that may not stop the
  workflow is refused at compile time. `cancel as` is played when the run
  waits on a person and the test has no answer left to give. To stop it while it waits for time, let some
  go by first: `later 10s`, then `cancel as support`. A call that was out at that moment (`tool ship takes 1m
  returns "ok"`) had left: it is counted, as it is made in a run, and the run stops at the step after.
- With no `answer` line at all, a refund ends `waiting`, as in the
  failure we saw earlier; `expect waiting` makes that the point of a test.

`clock "2026-03-02T10:00:00Z"` sets the run's clock where it begins, for a
workflow that reads the time: `started` is that moment, and `today` its
day, in the run and in the test's `expect` lines alike.

## What an `expect` can say

Every `expect` is judged once, on the whole run, wherever it stands among the lines (`expect waiting`
above a line that moves the run on is the one that says how it stood there).

An outcome is one kind of expectation. The others read what the run left:

| Line | Holds when |
|---|---|
| `expect result.starts_with("Your order")` | the condition holds; `result` is what the run returned |
| `expect handled == 1` | a note, a figure or a queue the run wrote is so |
| `expect called refund(cents: 4500)` | the call went out, to a tool or to a handler (a function of the application), with these inputs |
| `expect called refund then notify_owner` | both did, the second after the first |
| `expect called refund 2 times`, `expect !called refund` | so many did, or none. A call that was sent again because it had failed counts once, and one whose answer is still to come (`takes 10s`) has been made |
| `expect said "sent to Ana"`, `expect !said "sorry"` | a `say` had these words, or none did |
| `expect failed "too many"` | the run failed, for a reason that has these words |
| `expect refused "not 9"` | it was not begun, for a reason that has these words: those of a [`require`](ch04-01-declaring.md#what-the-inputs-must-meet-require), for one |
| `expect event ensure.failed in answer` | the journal has that event, in that step if `in` is given |
| `expect told answer "A-17"`, `expect !told answer "4111"` | the agent of task `answer` was sent that text in its first message, or was not |
| `expect begun celebrate` | a `spawn` or a signal began that workflow (put on record; [`run begun celebrate`](#a-whole-process-the-runs-that-a-run-begins) plays it); `expect begun celebrate(who: "Ana")`, with this |
| `expect emitted order_paid` | the run said that signal; `expect emitted order_paid(id: "A-17")`, with this in it (`expect emitted closed("till 3")`, for one that is a text) |
| `expect notified owner "not charged"` | a `notify` to that role had these words (any, without them) |
| `expect emitted order_paid 2 times`, `expect !event run.failed` | so many of them, or none: of an `event`, of what was `begun`, `emitted` or `notified` |
| `expect asked claude in answer`, `expect !asked gpt` | that agent was given the task (each attempt counts), or was asked nothing. For a program that chooses its agent, or hands a task to another when one fails |
| `expect loaded refunds` | the run loaded that skill |
| `expect read refunds "references/windows.md"` | the run read that file of the skill |
| `expect snapshot`, `expect snapshot "name" of result.summary` | the value is the one kept in `snapshots/` ([below](#snapshots-expect-snapshot)) |

A call that the policy blocked, or a person refused, did not go out, and `expect called`
does not find it. When a condition does not hold, the test says what the values were:

```text
        ./main.leash:28: expected result == ["refund", "question"]: result is ["question","question"]
```

The events are the journal's names: `task.done`, `task.attempt_failed`,
`task.failed`, `ensure.failed`, `ensure.passed`, `judge.voted`,
`tool.called`, `tool.denied`, `gate.blocked`, `notify.sent`,
`branch.taken`, `memory.read`, `memory.written`, and the others listed in
the [reference](appendix-01-reference.md#test).

## A task in a loop: `when`

A `task` line answers every execution of its task. When a task runs once
for each item of a loop, the items usually need different answers. A line
with `when` answers only where its condition holds; the line without one
answers the rest.

*Listing 14-5: one line for each kind of message (inbox/main.leash)*

```leash
use roles { owner, support }

agent clerk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

type Kind = "refund" | "question" | "other"

workflow inbox(messages: List<Text>) -> List<Text> {
  agent: clerk
  kinds = for m in messages {
    kind: Kind = task sort {
      goal:      "What does this customer want? {m}"
      unchecked: ok
    }
    yield kind
  }
  return kinds
}

test "each message is sorted on its own" {
  run inbox(messages: ["Money back, please.", "When does it ship?"]) as support
  task sort when m.contains("Money") returns "refund"
  task sort returns "question"
  expect done
  expect result == ["refund", "question"]
}
```

```text
ok    each message is sorted on its own  (13 events)
1 test(s), 0 failed
```

An `answer` line takes a `when` too, for a question asked in a loop: `answer
said when guest == "Ana" with provide "yes"`. Such a line answers every question
its condition holds for. A line without one answers one question, the next that
no `when` answers: two guests left take two lines, and a run whose questions
outnumber the lines is `waiting`.

The condition reads what stands where the task runs: here `m`, the loop's
item; elsewhere `round` and `previous(...)` in a `repeat`, and the values
earlier steps made. On a `tool` line, `when` reads the call's arguments by
name: `tool find_order when id == "B-2" returns ...`. The first line whose
condition holds answers. A `when` line that never answered fails the test,
since it was written for a case the run never reached. Write the condition
as `m.contains("money")`, lower case, and the first message, which says
"Money", no longer matches:

```text
FAIL  each message is sorted on its own
        ./main.leash: the 1st `task sort` line never answered: its `when` held nowhere the task ran
        ./main.leash:28: expected result == ["refund", "question"]: result is ["question","question"]
1 test(s), 1 failed
```

## Judges

A task checked by `ensure judge "..."` asks a model whether the result
holds. In a test, that model's verdicts are scripted too, with `judge`
lines. Add a judge to the desk's `answer` task:

```leash,fragment
  reply: Text = task answer {
    goal: "Answer the customer about order {order}: {message}"
    ensure reply.contains(order)  else "it names the order"
    ensure reply.words >= 8       else "a sentence, not a number"
    ensure reply.words <= 60      else "at most sixty words"
    ensure judge "The reply is polite and promises nothing the shop has not done"
  }
```

and the test says what the judge answers to each attempt:

```leash,fragment
test "the judge turns down a curt reply" {
  run main(order: "A-17", message: "When does it ship?") as support
  task sort returns "question"
  tool find_order returns Order { id: "A-17", cents: 4500, delivered: false }
  task answer
    returns "A-17 ships when it ships, stop writing to us."
    then returns "Your order A-17 leaves our workshop tomorrow; you will get the tracking link by email."
  judge answer returns false "it is rude"
  judge answer returns true
  expect done
  expect event ensure.failed in answer
}
```

```text
ok    the judge turns down a curt reply  (32 events)
1 test(s), 0 failed
```

Several `judge` lines for one task are its answers in turn, the last one
for every question after; a line whose turn never comes fails the test, unless the task has several judges, where one is not asked
once the others have decided. `judge t returns false "why"` gives the reason a
real judge would give with its no. A task with a judge and no `judge` line
fails the test ("no judge answered"), as a task with no `task` line does.
Where a task names several judges (`ensure judge by critic ...`), `judge t
by critic returns ...` answers for that one. The forms for cascades, `best
of` pickers and sampled judges (`unsure`, `picks 2`, `trusted t since 3`)
are in the [reference](appendix-01-reference.md#test); judges themselves are
in [Judges](ch06-03-judges.md).

## What the run is given: `given`, `signal`, `tenant`

Some runs read more than their inputs:

```leash,fragment
test "a note that is too long goes up to the owner" {
  run outreach(segment: Segment { name: "SMEs" }, n: 1) as owner
  given quota = { week: 120 }                 // a context value, a figure or a note, as the run begins
  signal customer_replied(Reply { thread: "t-1", text: "Thanks!" })   // arrives while the run waits
  ...
}
```

- `given name = value` sets a value of the run's context (`use context`),
  one of the team's figures, or a note, as it stands when the run begins.
- `given id = "t-1"` says what `let id = uuid()` gives, so that the test can name it
  (`expect called charge(key: "t-1")`). A list, `["a", "b"]`, is for the ones made one after the other,
  as in a loop. With no such line the id is the engine's, the same each time. It is the same for
  `random(1, 6)` (`given n = 4`, a number it could draw), for `random(team)`, `in_turn(team)`, `least_busy(team)` and `hold desk(one of team) -> who` (`given who = "ana"`, one of the list), for `run_id()`, `run_version()` and `env("NAME")`, and for what `unseal`, `signed`, `seal` and `sign` give (`given ours = false`). An id, a number or a run's id that
  no step made fails the test: it speaks of another way through the program than the one that was played.
- What a run does side by side (the items of a `for … parallel`, the branches of a `parallel`) a test plays one after the other, in the
  order written, so that it comes out the same each time. [`--orders`](#in-every-order---orders) plays it in other orders too.
- `given account("A") held` says that another run holds a [lock](ch12-04-locks.md#testing)
  as the run begins (`held shared`, `held for 5m`);
- `given refund("A-17") = "refunded"` says that a tool done `once by` an
  input was done for that value before the run, with that answer: the run
  is given it and sends nothing (`expect event once.found`;
  [Done once](ch08-01-declaring.md#done-once-across-attempts-and-across-runs)).
- `given db books holds tables` gives the test a database of its own, on which the
  program's own queries are played; `expect db books "select ..." == [...]` looks into it once the run is over
  ([Its queries, tried in a test](ch08-08-databases.md#its-queries-tried-in-a-test)).
- `signal s(value)` delivers a signal while the run waits for it
  ([Waiting](ch11-02-waiting.md)). Several are sent one at a time, in the order written,
  each once the run waits again. What the run emits itself, it hears without a line.
- `webhook "/stripe" { type: "invoice.paid", ... }` is a call of another service that
  comes while the run waits, and `run greet from webhook "/github" "issues" { ... }` is a run that
  one begins ([in a test](ch15-02-serving.md#in-a-test-the-service-calls-too)).
- `rule refunds set auto [as owner] [when cents <= 10000]` plays the run
  with one of the [rules the owner can adjust](ch09-03-autonomy.md) set as
  the owner would have set it.
- `tenant acme` plays the run for a tenant, its profile read from
  `tenants/acme.json`; `tenant acme = Shop { ... }` writes the profile in
  the test ([Tenants](ch15-04-tenants.md)).

## Several runs in one test

A conversation is not one run. Each message begins its own, and what matters is what the
second one finds. A second `run` line plays a second run on what the first one left: its
notes, memories, sessions, queues and locks.

*Listing 14-5a: a second message that needs the first (main.leash)*

```leash
use roles { owner }

agent care { provider: anthropic, model: "claude-haiku-5-5" }

session chat by ticket { window 10 turns  keep 30d }

workflow answer(ticket: Text, text: Text untrusted) -> Text {
  agent: care
  notes { handled: Int = 0 }
  on fail { notify owner "no answer"  abort }
  task reply -> r: Text {
    goal:      "Answer {text}. Until now: {chat}"
    reads:     [chat(ticket)]
    remembers: chat(ticket) { user: text, assistant: r }
    ensure r.words <= 100
  }
  note handled += 1
  return r
}

test "the second message is read after the first" {
  run answer(ticket: "t-1", text: "Where is my parcel?") as owner
  task reply returns "It left on Monday."
  expect handled == 1

  later 2d
  run answer(ticket: "t-1", text: "And my refund?") as owner
  task reply when chat.len == 1 && chat.first?.assistant == "It left on Monday." returns "Within five days."
  expect result == "Within five days."
  expect handled == 2
  expect chat.first.len == 2
}
```

```text
ok    the second message is read after the first  (24 events)
1 test(s), 0 failed
```

The runs are played in the order written, and the lines under a `run` are about that run.
`expect handled == 1` reads the note as it stood after the first message, and `== 2` after
the second. Written wrong, the first one stops the test there, and says so:

```text
FAIL  the second message is read after the first
        main.leash:24: expected handled == 2: handled is 1
1 test(s), 1 failed
```

- A `task`, `tool` or `judge` line answers the run it stands under, and any other run that
  has no line of its own for that name. What is the same for all of them is written once.
- There is one clock. `later 2d` between two runs lets two days go by; a `clock` line sets it
  for the run it stands under, and may not go back.
- `given` between two runs says what changed in the meantime, and the second run finds it.
  One followed by an `expect` before the next `run` belongs to the run above it.
- A run left waiting on somebody goes on beside the next one, as below.

It is also how to test work that is put off ([Notes and carried
work](ch12-03-notes.md#the-last-word-replacing)): one run puts it in the queue, `later`
brings its time, and the next run does it.

### Two workflows that speak to each other

An account waits for commands; a client sends one, and waits for the answer. Begin both. The
first is left waiting, and hears what the second one says:

*Listing 14-5b: an account and its client (main.leash)*

```leash
use roles { owner }

type Command { account: Text, id: Text, cents: Int }
type Answer { id: Text, balance: Int }

signal command: Command
signal answered: Answer

workflow account(name: Text, balance: Int = 0) -> Int {
  total = repeat until left || round == 500 {
    let before = previous(now) ?? balance
    wait for signal command where asked.account == name timeout 1d -> asked
    let left = asked == none
    let now = before + (asked?.cents ?? 0)
    if asked != none { emit answered(Answer { id: asked.id, balance: now }) }
    yield now
  }
  return total
}

workflow client(name: Text, cents: Int) -> Int {
  let id = uuid()
  emit command(Command { account: name, id: id, cents: cents })
  wait for signal answered where got.id == id timeout 1h -> got
  return got?.balance ?? -1
}

test "each client is answered by its own account" {
  run account(name: "ana") as owner
  run account(name: "bo", balance: 500) as owner
  run client(name: "ana", cents: 30) as owner
  expect result == 30
  run client(name: "bo", cents: 12) as owner
  expect result == 512
  expect emitted answered(balance: 512)
}

test "a client whose account is not there gives up" {
  run client(name: "ana", cents: 30) as owner
  later 1h
  expect result == -1
}
```

```text
ok    each client is answered by its own account  (22 events)
ok    a client whose account is not there gives up  (8 events)
2 test(s), 0 failed
```

- A run hears what is said from when it began, so the one that listens comes first.
- `later` in a later run is time for the earlier ones too: their `timeout`s run out. One under the last run is
  also theirs once it has ended: they go on, and what they do is found by the lines below.
- What an earlier run does meanwhile is found by `expect event`, `emitted`, `begun`, `notified`
  and `told` under the run being played.
- If an earlier run fails, the one that waits for it says so: `the run is waiting (the run of
  `account` before it failed: ...)`. Where the last run went well and an earlier one failed, the test fails too, unless a
  line says that something did (`expect event workflow.failed`), or handed it that very failure (`tool perform fails "422 card refused"`).

### A whole process: the runs that a run begins

A `spawn`, a signal, a `when`, an `on change` and a `begin again` begin a run of their own. A test
puts it on record, for `expect begun`, and goes no further, unless it says so: `run begun pack(...)`
plays it, and `run above order` goes back to the run that waited for it.

*Listing 14-5c: from the cart to the parcel (main.leash)*

```leash
use roles { clerk, packer }

type Parcel { order: Text, code: Text }
signal shipped: Parcel

agent planner { provider: anthropic, model: "claude-haiku-5-5" }

workflow order(id: Text, items: Text) -> Text {
  spawn pack(id: id, items: items)
  wait for signal shipped where parcel.order == id timeout 2d -> parcel
  if parcel == none { return "{id} is late" }
  return "{id} left: {parcel.code}"
}

workflow pack(id: Text, items: Text) -> Text {
  on fail { notify packer "not packed"  abort }
  task plan -> box: Text {
    by:   planner
    goal: "Which of our boxes, S, M or L, holds {items}?"
    ensure ["S", "M", "L"].contains(box)
  }
  ask packer -> code: Text { label: "Packed? Its code"  show: box  timeout 1d then abort }
  emit shipped(Parcel { order: id, code: code })
  return code
}

test "from the cart to the parcel" {
  run order(id: "A-17", items: "two mugs") as clerk
  expect waiting

  run begun pack(id: "A-17")
  task plan returns "S"
  answer code with provide "DHL-1"
  expect result == "DHL-1"

  run above order
  expect result == "A-17 left: DHL-1"
}

test "nobody packs it" {
  run order(id: "A-17", items: "two mugs") as clerk
  run begun pack
  task plan returns "S"
  later 1d
  expect failed "no answer"

  run above order
  later 1d
  expect result == "A-17 is late"
}
```

```text
ok    from the cart to the parcel  (17 events)
ok    nobody packs it  (20 events)
2 test(s), 0 failed
```

- **`run begun <workflow>`** plays the first run of it that was begun above and that the test has not played
  yet. It is the very run that was asked for: with the inputs it was given, as its role, in its place of a
  `one per`, told of every signal said since it was begun, by whichever run. So it takes no `as`.
- **`run above <workflow>`** goes on with a run that a line above began and that was left waiting. The
  `answer`s, the `later`s and the `expect`s below it are about that run again. Its own `task` and `tool` lines may stand
  there too. One that had ended before the last `run` line is refused: what became of it is said where it was played.
- **A run that was cancelled** before the test plays it does nothing: `run begun pack` and then `expect cancelled`.
- **A wait of an hour or less goes on at once**, so what a run began cannot be played during it. For that, say how the other goes: `given pack(...) done after 5m`.
- **Say which, where there are several**, by what they were given: `run begun one(n: 2)`, `run above order(id: "A-17")`. As many inputs
  as it takes. `run above` with two that fit is refused; `run begun` takes the one begun first.
- A run that begins another may itself be one that was begun: a test follows a process as far as it goes.
- [`--crash`](#killed-at-every-line---crash) ends such a test at each line of each of its runs.

A `task` line for a step of a run that was only begun is told so: ``task `plan` never ran: a run of `pack` was begun, and is
a run of its own: `run begun pack` plays it``.

### Going back in a run

`leash fork` [goes back in a run](ch15-01-runs.md#going-back-history-fork-and-trace) and plays it on from there. A
test does the same with a `fork` line, in the run above it:

*Listing 14-5d: the same draft, with another plan (main.leash)*

```leash
use roles { owner }

agent writer { provider: anthropic, model: "claude-haiku-5-5" }

workflow draft(topic: Text) -> Text {
  agent: writer
  on fail { notify owner "no draft"  abort }
  task plan -> outline: Text { goal: "Plan a text on {topic}"  ensure outline.words <= 50 }
  task write -> text: Text { goal: "Write it: {outline}"  ensure text.words <= 300 }
  return text
}

test "another plan gives another text" {
  run draft(topic: "tea") as owner
  task plan returns "leaves"
  task write returns "On leaves."
  expect result == "On leaves."

  fork before write with plan = "water"
  task write when outline == "water" returns "On water."
  expect result == "On water."
}
```

```text
ok    another plan gives another text  (31 events)
1 test(s), 0 failed
```

`plan` is not asked again: the fork has it on record, with the value given here. `with` takes
the steps, the inputs and the `let`s `leash fork --set` takes, and `before` a step's name, or its
path in quotes. Leave `before` out and the run goes on from what was changed.

`fork failed` is `leash fork --failed`: [the run above goes on from what
failed](ch15-01-runs.md#going-on-from-what-failed---failed), and what ended is kept.

*Listing 14-5e: one text of two is refused (main.leash)*

```leash
use roles { owner }

agent writer { provider: anthropic, model: "claude-haiku-5-5" }

api press {
  url: PRESS_URL
  tool send(text: Text) -> Text once post "/send" "Sends a text to print."
}

workflow issue(topics: List<Text>) -> Text {
  agent: writer
  on fail { notify owner "the issue is late"  abort }
  texts = for topic in topics parallel 3 {
    task write -> text: Text { goal: "Write on {topic}"  ensure text.words >= 3 && text.words <= 300 }
    yield text
  }
  call send(text: texts.join("\n")) -> printed: Text
  return printed
}

test "one text is refused twice: the others are not written again" {
  run issue(topics: ["tea", "salt"]) as owner
  task write when topic == "salt" returns "Salt."
  task write returns "Tea is a leaf."
  tool send returns "printed"
  expect failed

  fork failed
  task write when topic == "salt" returns "Salt is a stone."
  expect result == "printed"
  expect event task.done in write 2 times
  expect event tool.called 1 times
}
```

```text
ok    one text is refused twice: the others are not written again  (41 events)
1 test(s), 0 failed
```

Under the `fork`, the task's line answers its first attempt again, whatever the attempts before
it took. The text on tea is not written again, and what is sent to print has both.

## What the checks would let through

A passing test shows that the right result is accepted. It does not show
that a wrong one is refused. After the tests, `leash test` takes each
text a test handed in, makes wrong results from it, and plays them against
the task's checks, with no model:

| Wrong result | What is put in place of the text |
|---|---|
| an input given back | each text the task read, one after the other |
| an answer beside the point | "I'm sorry, I can't help with that." |
| its first word alone | when the right text has four words or more |
| the same said over and over | the right text, repeated to a thousand words |

What gets through is said once for each task, as at the start of this
section: `` `reply` would pass as its input `order` given back (A-17) ``.
The desk's reply had to name the order and stay under sixty words, and
`"A-17"` does both. The listing's last line says the four ways to close
such a hole: say what the text must contain, bound its length, compare it
with what the task read, or have a model read it. We bounded its length.

Three flags change what `leash test` does with holes:

| | |
|---|---|
| `leash test` | says them; the exit status is the tests' |
| `leash test --holes fail` | also fails (exit 1) when a hole is open that no `judge` or `check` stands behind: for CI |
| `leash test --holes off` | says nothing of them |
| `leash test --holes ask` | asks each judge, for real, whether it says no to the wrong results; needs the judge's model |

On Listing 14-1, `leash test . --holes fail` prints the same report and
exits with 1; on Listing 14-3 it exits with 0.

This search sees the task's type, its `ensure` checks that are
computations, and the engine's own refusals (an empty text, the goal handed
back). It does not see a workflow's own `ensure`, a `check` (whose tool is
not called) or a way of being wrong that is none of the four. A task held
only by a `judge` or a `check` is reported apart, as "held by a `judge` or a
`check` alone".

## Seeing what a model would be sent

The scripted answers stand in for a model, but the engine still builds each
message it would have sent. `leash explain` plays the tests and prints them:
the system text, the message word for word, the shape the model must hand
in, and what a second attempt is told after a refusal.

```bash
leash explain . --test "a refund is approved, then the customer is answered" --task answer
```

```text
test "a refund is approved, then the customer is answered"

main/answer  (agent clerk, attempt 1)
  system
    | `reply` is accepted only if every one of these holds:
    | - reply.contains(order): it names the order
    | - reply.words >= 8: a sentence, not a number
    | - reply.words <= 60: at most sixty words
  sent
    | Answer the customer about order A-17: The lamp came broken, I want my money back.
    | 
    | What you can read:
    | {
    |   "order": "A-17",
    |   "message": "The lamp came broken, I want my money back."
    | }
    | 
    | Hand in `reply` when it is ready, and nothing else.
  to hand in (the shape the model is held to)
    | {"reply":{"type":"string","minLength":1}}
  tools it may call: calc
  the test has the agent answer
    | submit({"reply":"A-17"})

main/answer  (agent clerk, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: reply.words >= 8 (reply.words is 1): a sentence, not a number
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"reply":"Your order A-17 is refunded: 45.00 will be back on your card within a week."})
```

The model is told its checks before its first answer, and a second attempt
is told why the first was refused. That is the way to read the prompts of a program without spending a token.
`leash explain . --unsaid yes` lists what the program leaves to the engine
(who does a task when no agent is named, what happens when no `on fail`
says), and needs no test.

## Which tests, and what they played

`--filter TEXT` plays only the tests whose name holds the text, as `cargo
test NAME` does; repeated, or written `a,b`, any of them. The last line says
how many were left out: `2 test(s), 0 failed, 3 filtered out`.

`--coverage yes` then says what of the plan the tests played, workflow by
workflow. It is coverage of the plan, not of lines: a step is a task, a
question, a call, a `run`, a `say`, an `emit`, a `wait`, an `ensure` of the
workflow; a branch is a way the run can go: an `if` true and an `if` false
(its `else`), each arm of a `match`, a loop that had an item, a `break` or a
`continue` hit, an `on fail` played (an attempt refused or failed), an `on
error` or `on cancel` played, an approval answered no, a timeout. Each step
and branch no test reached is said at its file and line:

```text
$ leash test examples/welcome --coverage yes
ok    a note that is too long is refused, then accepted  (22 events)
1 test(s), 0 failed

coverage of the plan (steps played and branches taken by at least one test):
  welcome  steps 3/3  branches 1/2  80.0%  (examples/welcome/main.leash:14)
      examples/welcome/main.leash:28  branch ask `ok`: never answered no
total: steps 3/3, branches 1/2, 80.0% of the plan
```

`--coverage json` writes the same as JSON, alone on the standard output
(the tests are said on the error output); `--coverage-out FILE` writes it to
a file. `--coverage-min 90` makes the command exit 1 when the total is under
90 percent, for a pipeline that wants every way a run can go tested.

## Snapshots: `expect snapshot`

An `expect` that compares with a value written out by hand is right for a
short one. For a long text, a record of many fields or a list, `expect
snapshot` keeps the value in a file and compares the next runs with it, as
Rust's `insta` and Jest's `toMatchSnapshot` do:

```leash,fragment
test "a small refund goes out by itself" {
  run main(subject: "Charged twice", body: "Two charges for May", urgent: true) as support
  task sort returns { kind: "billing", verdict: Refund(20, order: "A-17") }
  expect done
  expect snapshot                                  // the run's result
  expect snapshot "words" of result.words         // any value an `expect` can read, by a name
}
```

`expect snapshot` is the run's `result`; `expect snapshot of EXPR` any value
an `expect` line reads (a field of the result, a note, a figure, a queue),
and the compiler reads the expression as it reads theirs. A test's snapshots
are kept in the program's `snapshots/` folder, beside its `main.leash`
(`snapshots/<file name>/` for a program that is a single other file): the
first in `<test name>.snap`, the next ones in `<test name>-2.snap`, a named
one in `<test name>-<name>.snap`, the names lowercased and their spaces and
signs made dashes. Two snapshots that would be kept in one file are refused
at compile time.

The first time, there is nothing to compare with: the test fails, and what
the run gave is written beside, in a `.snap.new` file, to be read.

```text
$ leash test examples/triage --holes off
ok    a question is answered  (11 events)
FAIL  a small refund goes out by itself
        examples/triage/main.leash:112: new snapshot, not yet accepted: snapshots/a-small-refund-goes-out-by-itself.snap.new written (`leash test --snapshots accept` keeps it)
ok    a large refund waits for the owner  (15 events)
ok    a shape the desk does not have is refused, and asked for again  (17 events)
snapshots: 1 checked, 1 new
4 test(s), 1 failed
```

`--snapshots accept` keeps it: each snapshot of a test that passes
otherwise is written, and its `.snap.new` removed. A snapshot is not
accepted from a test that fails on another line.

```text
$ leash test examples/triage --snapshots accept --holes off
ok    a question is answered  (11 events)
ok    a small refund goes out by itself  (13 events)
ok    a large refund waits for the owner  (15 events)
ok    a shape the desk does not have is refused, and asked for again  (17 events)
snapshots: 1 checked, 1 accepted
4 test(s), 0 failed
```

The file says which test keeps it, of what, and the plan's fingerprint when
it was accepted; below the `---` line, the value as pretty JSON, the fields
of each record in alphabetical order. Only what follows `---` is compared.
It is committed with the program:

```text
test: a small refund goes out by itself
of: result
plan: 33a1526bc699e7410d0e595d3c82e9a83052bdaba2b72e207239d36579a8daad
---
"billing, within 2h: refund of 20 EUR sent to the customer (refund of 20 EUR on order A-17)"
```

A run that gives something else fails, with what changed line by line, and
writes the new value in the `.snap.new` again:

```text
$ leash test examples/triage --holes off --filter small
FAIL  a small refund goes out by itself
        examples/triage/main.leash:111: expected result == "billing, within 2h: refund of 20 EUR sent to the customer (refund of 20 EUR on order A-17)": result is "billing, within 2h: refund of 25 EUR sent to the customer (refund of 25 EUR on order A-17)"
        examples/triage/main.leash:112: snapshot snapshots/a-small-refund-goes-out-by-itself.snap changed (`leash test --snapshots accept` keeps the new one):
          --- snapshots/a-small-refund-goes-out-by-itself.snap (accepted)
          +++ this run
          @@ -1 +1 @@
          -"billing, within 2h: refund of 20 EUR sent to the customer (refund of 20 EUR on order A-17)"
          +"billing, within 2h: refund of 25 EUR sent to the customer (refund of 25 EUR on order A-17)"
snapshots: 1 checked, 1 changed
1 test(s), 1 failed, 3 filtered out
```

If the change is the one meant, `--snapshots accept` keeps the new value;
if not, the program is what to fix. A `.snap.new` left over is removed once
the value is the same again. A file of `snapshots/` that no test keeps a
snapshot in any more (a test renamed, a line removed) is said as a warning,
`warning: snapshots/old-name.snap is kept by no test`, and `--snapshots
accept` removes it. The last lines say how many snapshots were checked, and
how many were new, changed, accepted or unused.

## A run that happened, as a test

The best test of a program is often a run that already happened: the one a
customer complained about, or the one where a service was down. Its journal
says what each agent, each tool, each judge and each person answered, so
Leash can write the test:

```bash
leash test examples/welcome --from runs/r-1.jsonl --name "too long the first time"
```

```text
test "too long the first time" {
  run welcome(name: "Nora Field", company: "Loire Bikes") as owner
  clock "2026-12-22T23:38:55Z"
  task draft
    returns "Hi Nora Field, and a very warm welcome to everybody at Loire Bikes. We are all so happy, so proud and so excited to have you with us at last, and we truly hope that you will enjoy each and every day that you spend here with the team, in the workshop and on the road."
    then returns "Welcome to Loire Bikes, Nora Field. Your bench is by the window, and Paul will show you round at nine."
  answer ok with approve
  expect done
  expect result == "Welcome to Loire Bikes, Nora Field. Your bench is by the window, and Paul will show you round at nine."
  expect event ensure.failed in draft
}
played with the program: it passes. It holds what the run read (names, messages, amounts): read it before you share it
```

The first note was too long and was refused; the second passed, and the owner
said yes. `--into main.leash` adds the test at the end of that file of the
program instead of printing it.

It is made in two steps. The run is played once more from its recorded
answers, with no model and no tool, which tells what each task could read
where it stood; that is how a task that ran for three orders gets a line for
each, `task sort when o.id == "A-2" returns "lost"`. Then the test is played as
it is written. One that does not pass is never added to a file: the command
prints it with the reasons, and exits with 1.

To pin a bug, write the test, change its `expect` lines to what should have
happened, see it fail, then mend the program.

What to know before relying on it:

- The test holds what the run read. Read it before you share it, and change
  the names if they are a customer's. What the program masks
  ([What a program says of its data](ch08-03-data.md)) is masked in the journal, and so in the test.
- It does not hold what came of the order in which steps side by side happened to end. In the test they end in the order
  they are written. A call or an event that is no longer the same then is left out, and the command says which.
- It says what cannot be the same twice, an id made for the run for example:
  a note names what the test does not hold.
- A run that had not ended gives a test that ends where the run waited.
- The calls of a `queued` rule are runs of their own, with journals of their
  own: they are named in a note, and answered by hand (`answer queued`).
- If the program has changed since the run, the test plays it as it is now,
  and says so.

## Killed at every line: `--crash`

A machine restarts, a deployment replaces the server, the memory runs out: the process ends in the middle of a run, and the next one goes on from
the record. Whether your program comes out the same is a question a test can answer.

*Listing 14-7c: a charge, and what it leaves behind (shop/main.leash)*

```leash
use roles { owner }

api shop {
  url: "https://shop.example"
  tool stock(id: Text) -> Int reads get "/stock/{id}" "How many are left."
  tool charge(id: Text) -> Text acts post "/charge" "Charges it."
}

notes till { sold: Int = 0 }

workflow buy(id: Text) -> Text {
  access { run: [owner] }
  call stock(id: id) -> left: Int
  if left == 0 { return "none left" }
  call charge(id: id) -> receipt: Text
  note till.sold += 1
  notify owner "{id} is sold"
  return "{receipt}, {till.sold} sold"
}

test "one mug is sold once" {
  tool stock returns 3
  tool charge returns "charged"
  run buy(id: "mug") as owner
  expect result == "charged, 1 sold"
  expect called charge 1 times
  expect notified owner "mug is sold" 1 times
}
```

```text
$ leash test shop --crash
ok    one mug is sold once  (26 crashes)
sent again, under the same key, after a crash before the answer: shop.charge
1 test(s), 0 failed
```

The test is played once as it is. Then it is played again for each line its run writes on record, twice: with the process killed just before the line, when
what it tells of is done and nothing says so, and just after. Each time a new process takes the run up from what is there, and all the `expect`s are
looked at. The mug is sold once, the note goes up by one and the owner is told once, wherever the end came.

- **What is sent a second time is answered as the first was.** A service that refuses the second request is not something a test can say here.
- **`sent again`** names the tools that act and were asked a second time: the request had left, and the process ended before the answer came. Nobody can know
  whether it was done. Leash sends it again under the same `Idempotency-Key`, so a service that reads the key does the work once.
  Go through the list, and ask of each service whether it does. For one that does not, there is what to do in [Done once, across attempts and across runs](ch08-01-declaring.md#done-once-across-attempts-and-across-runs).
- **A test that a crash breaks** fails, with the place and what no longer holds. Of another program:

  ```text
  FAIL  paid, and never found paid  (3 of 16 crashes)
          killed before line 5, tool.returned in settle/r:
            main.leash:12: `once.found` happened once
  ```

  This one said `expect !event once.found`: it counted on a process that never ends. If your test counts on no such thing, the fault is Leash's: tell us.
- **A long test** is killed at 200 of its lines at the most: the first of each kind in each place, then some from the first to the last. The line says so.
- `--filter` chooses among the tests, and a workspace is played member by member. `--holes`, `--coverage` and `--snapshots` are for a run of their own.

## In every order: `--orders`

Two agents work side by side, and either may be faster today. A test plays them one after the other, in the order written, so it cannot see what goes
wrong when one comes in between two steps of the other. Here is a hotel with one room left:

*Listing 14-7d: two guests, one room (hotel/main.leash)*

```leash
use roles { owner }

notes hotel { rooms: Int = 1 }

lock desk guards hotel

workflow book(who: Text) -> Text {
  free = hold desk { yield hotel.rooms }
  if free == 0 { return "no room for {who}" }
  hold desk { note hotel.rooms -= 1 }
  return "{who} has a room"
}

main() -> List<Text> {
  all = for who in ["ana", "bo"] parallel 2 {
    run book(who) -> r
    yield r
  }
  return all
}

test "one room, two guests" {
  run main() as owner
  expect result.filter(r => r.contains("has a room")).len == 1
  expect hotel.rooms == 0
}
```

There is a lock, and `leash test` says `ok`. `leash run` gives the room to both of them. `--orders` says why:

```text
$ leash test hotel --orders
FAIL  one room, two guests  (3 of 11 orders)
        after `lock.taken in main/book[0]/desk` came `notes.read in main/book[1]` (and 2 more the same):
          hotel/main.leash:24: expected result.filter(r => r.contains("has a room")).len == 1, it is false
          hotel/main.leash:25: expected hotel.rooms == 0: hotel.rooms is -1
1 test(s), 1 failed
```

Ana, item `[0]`, has looked at how many rooms are free. Before she takes one, Bo comes in and looks too, and sees the same room. The lock is let go
between looking and taking, so it does not help. It has to be held for both:

```leash,fragment
workflow book(who: Text) -> Text {
  hold desk {
    if hotel.rooms == 0 { return "no room for {who}" }
    note hotel.rooms -= 1
  }
  return "{who} has a room"
}
```

```text
$ leash test hotel --orders
ok    one room, two guests  (29 orders)
1 test(s), 0 failed
```

The test is played as it is first. Then it is played again and again, and each time one of those side by side is interrupted at another line of the
record, and the other goes on from there. If all of that holds, it is played twenty times more with several switches: the last one first, each a line in
turn, and eighteen drawn orders, the same every time you play the test.

What to know:

- **`ok` means that none of these orders breaks the test.** What goes wrong with one switch is found. What takes several of them, at the right places, may
  not be.
- **"Played as written"** stands beside a test where who comes first decides something: the ways of a `race`, a loop with `first`, a
  `parallel` with a `stop`, a `once` or a `return` in it. Those are played in the order written and in no other.
- **Say what must hold, not who was first.** `expect result.at(2) == "no room for bo"` holds in the order written and in no other. Say how many have a room.
  If it must be Ana who has it, let the program see to that, one after the other.
- **An answer nobody asks for** in one of the orders is no mistake there. The first item that fails stops the others, and some of them had not begun.
- **A long test** is played in 200 of the orders with one switch at the most, from its first line to its last. The line says so:
  `(221 orders, 200 of the 288 with one switch)`.
- **What it does not turn around:** the ways of a `race`, the items of a loop that takes the `first n`, the tool calls of one turn of a model, and two runs
  beside each other. Nor the branches of a `parallel` where who is first decides something: one of them has a `stop`, a `once` or a `return`, or begins `after 2 of`
  the others. They are played as `leash test` plays them.
- `--filter` chooses among the tests, and a workspace is played member by member. `--crash`, `--holes`, `--coverage` and `--snapshots` are for a run of
  their own.

## Tests in a build

`leash test` exits with 0 when every test passed and with 1 otherwise, so it
is a step of any CI pipeline. The image `leash docker` writes plays `leash
check` and `leash test` while it is built, and is not built when one fails
([Containers and `deploy.toml`](ch16-01-deploy.md)). From Rust,
`leash::build_check("flows")` in a `build.rs` makes `cargo build` fail on a
refused program or a failed test.

The full list of test lines is in the [reference](appendix-01-reference.md#test).
The next section, [Evals](ch14-02-evals.md), plays the same desk with real
models.
