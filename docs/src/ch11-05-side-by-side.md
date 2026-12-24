# Side by side, and whichever comes first

Work that does not depend on other work need not wait for it. Two reports
can be written at once; a person can be asked while a clock runs; the same
question can go to two models. What differs is what the run does next. It
may need **all** of them, **the first**, or **enough** of them:

| You need | You write |
|---|---|
| all of several steps | `parallel { … }` |
| all of several branches, each with steps in order | `parallel { … } and { … }` |
| the first to end | `race { … } or { … }` |
| the first two of a list | `for … parallel 5 first 2 { … }` |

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
main.leash:5:11: `bill` is read before anything produces it
       5 |     say "{bill} is written"
         |           ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

When a branch fails, the workflow has failed, so the others are stopped: a wait or a
question ends there, a model that is writing is cut off, a call under way is let finish, and nothing
after it is begun, nor paid for. A branch that must not take the
others with it is a loop's item, with `isolated`
([Control flow](ch03-05-control-flow.md)), or a `call` that ends with
[`skip`](ch10-01-on-fail.md#a-call-that-fails).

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
ok    the second model is faster  (19 events)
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
| a call that acts, already sent | it is waited for, and its answer is written on the journal: what was done outside is known |
| a question to a person | it is withdrawn, and a late answer is refused |
| a wait, or a wait for a signal | it ends |
| a [lock](ch12-04-locks.md) | the way ends what it was doing under it and lets go |
| a workflow begun with `run` | its `on cancel` is played: this is where what was half done is put right |

A race does not undo what a way has done. If two ways both charge a card, both
may have charged it by the time one of them comes in: put the act that must
happen once after the race.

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
ok    told to the end  (15 events)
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
ok    two are enough  (17 events)
ok    one is not  (20 events)
2 test(s), 0 failed
```

What counts is an item that **yields**. The `if` has no name here, so what it
yields goes to the loop around it, and an item whose reader says no yields
nothing and is not counted. If the list ends before there are enough, the loop
gives what it has, and the program says what that means: here, `yes.len >= 2`.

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

## Summary

`parallel` begins several steps at once and waits for all of them; with
`and`, each branch has steps of its own that follow one another. `race` goes
on with the first way to end, and stops the others cleanly: questions are
withdrawn, locks let go of, `on cancel` played, and a tool call already made
is waited for. `first N` stops a loop once enough items have yielded. A signal
that a way took before it lost is given back, for the next wait. All of
it is on the journal, so a run that dies in the middle of a race picks up the
same race, and one that was won stays won.

[Workflow patterns](appendix-07-patterns.md) lists forty-three known ways
to split, join, choose and stop work, and how each is written. The next
section, [A run that lives for years](ch11-06-long-lives.md), is about work that has
no end.
