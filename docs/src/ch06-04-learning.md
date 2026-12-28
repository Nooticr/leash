# Best of N, lessons and learning

The checks of the last two sections say no to a bad result. This section is
about getting more good results, and about getting fewer bad results as runs
go by, without the model changing and without the program changing behind
your back. It covers four things:

- `best of N by X`: the task's agent writes several candidates, and another
  agent picks one;
- `lessons`, `learns:` and `teaches:`: what was refused before is shown to
  the writer the next time;
- `leash steps` and `leash judges`: what the journals say about a task and
  about its judges;
- `leash learn`: a refusal that keeps coming back becomes a proposed change
  to the program, which the owner approves and applies.

## Best of N

A small model's first try is often weak, and its third try is sometimes
good. `explore` (in [Tasks](ch06-01-tasks.md)) has one model write several
candidates and pick one itself. `best of N by X` has the cheap model write
the candidates and a second agent, usually a stronger one, pick the best.

```leash,fragment
best of <N> by <agent> "<what makes one better>"
```

*Listing 6-19: three candidates, an expert picks (hook/main.leash)*

```leash
use roles { owner }

agent junior {
  provider: local
  model:    hub::text::qwen_1_5b
  system:   "You write short, punchy lines for short videos."
  on fail { retry 1  escalate to expert  notify owner "No line got past the checks"  abort }
}

agent expert {
  provider: anthropic
  model:    "claude-opus-5-5"
  key:      ANTHROPIC_API_KEY
  system:   "You are a strict editor. You say in one sentence why one is better."
  on fail { retry 1  notify owner "The expert gave no answer"  abort }
}

main(product: Text = "a hand-thrown mug") {
  agent: junior
  hook: Text = task hook {
    goal: "Write the first line of a short video about {product}."
    best of 3 by expert "the strongest first line for a short video about {product}"
    ensure hook.words <= 12   else "at most twelve words"
    ensure hook.words >= 3    else "a line, not a word"
  }
  return hook
}

test "the line over the limit is dropped, the expert picks" {
  run main()
  task hook returns "Buy this mug right now because it is wonderful, cheap, warm, and great for everything you drink."
    then returns "Warm hands, slow mornings."
    then returns "Thrown by hand, held by you."
  judge hook by expert picks 2 "the second is the more specific"
  expect done
  expect event candidate.dropped in hook
  expect event candidate.picked in hook
  expect result == "Thrown by hand, held by you."
}

test "no candidate passes: three more are made" {
  run main()
  task hook returns "Mug."
    then returns "Mug!"
    then returns "A mug."
    then returns "Warm hands, slow mornings."
    then returns "Held by hand."
    then returns "Thrown, not made."
  judge hook by expert picks 1 "the first has the better rhythm"
  expect done
  expect event task.attempt_failed in hook
  expect result == "Warm hands, slow mornings."
}
```

Here is what happens in one attempt of `hook`:

1. **The candidates.** `junior` writes three candidates, one after the
   other. Each one is a whole attempt of its own, with its own conversation,
   and none sees another. Each is told it is one of three and to take an
   approach of its own.
2. **The checks.** Each candidate is held to the task's type and to every
   `ensure` the engine computes (here the two word counts). A candidate that
   fails is dropped, with its reason (`candidate.dropped`). No judge is asked
   about a candidate at this point.
3. **The pick.** The candidates that are left go to `expert` in one turn, as
   a numbered list, with the criterion in quotes. It answers with the number
   of the best one and one sentence on why (`candidate.picked`). When only
   one candidate is left, no picker is asked and nothing is paid.
4. **The judges.** Any `ensure judge` lines are asked of the picked candidate
   alone. A no fails the attempt, as it does for any task.

If every candidate is dropped, or the picker names none of them, the attempt
fails and the task's `on fail` plays as usual: `retry 1` makes three new
candidates, and each is told what was refused before. The second test above
plays that case: the first three candidates are all under three words, so
the attempt fails and the second attempt makes three more.

In a test, a task with `best of` takes one line of `task` for each
candidate, across all its attempts, and the picker takes one line `judge
<task> by <agent> picks N "why"`:

```bash
leash test hook
```

```text
ok    the line over the limit is dropped, the expert picks  (25 events)
ok    no candidate passes: three more are made  (44 events)
2 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/hook
      `hook` would pass as its input `product` given back (a hand-thrown mug); an answer beside the point (I'm sorry, I can't help with that.)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

The holes are the same as they would be without `best of`: the picker picks
among what the checks let through, so it does not close a hole. A word count
alone lets the product's name through as a line.

### A run

Here is the same program with both agents on the stand-in `http` server
from [Providers](ch05-02-providers.md), which answers with the three lines of
the first test and has `expert` pick its number 2:

```text
#1    1             main             run.started         main by owner  plan b3eb43ef6e41…
#2    1             main             workflow.started    
#3    1.1           hook             task.started        attempt 1  agent junior
#4    1.1           hook             task.candidate      candidate 1 of 3
#5    1.1           hook             turn.asked          turn 0 of junior
#6    1.1           hook             agent.turn          turn 0 -> submit
#7    1.1           hook             ensure.failed       hook.words <= 12
#8    1.1           hook             ensure.passed       hook.words >= 3
#9    1.1           hook             candidate.dropped   candidate 1: ensure failed: hook.words <= 12 (hook.words is 17): at most twelve wor…
#10   1.1           hook             task.candidate      candidate 2 of 3
#11   1.1           hook             turn.asked          turn 0 of junior
#12   1.1           hook             agent.turn          turn 0 -> submit
#13   1.1           hook             ensure.passed       hook.words <= 12
#14   1.1           hook             ensure.passed       hook.words >= 3
#15   1.1           hook             task.candidate      candidate 3 of 3
#16   1.1           hook             turn.asked          turn 0 of junior
#17   1.1           hook             agent.turn          turn 0 -> submit
#18   1.1           hook             ensure.passed       hook.words <= 12
#19   1.1           hook             ensure.passed       hook.words >= 3
#20   1.1           hook             turn.asked          expert: which of 2 candidates
#21   1.1           hook             agent.turn          pick by expert: candidate 2  (it names what the buyer does with the mu…)
#22   1.1           hook             candidate.picked    candidate 3 of 3: it names what the buyer does with the mug
#23   1.1           hook             task.done           by junior  Thrown by hand, held by you.
#24   1             main             workflow.done       
#25   1             main             run.done            Thrown by hand, held by you.
-- done
"Thrown by hand, held by you."
```

There is one `task.started` and three `task.candidate` lines: the three
candidates are one attempt. Lines #17 and #18 show something to watch for.
The picker is shown only the candidates that passed, numbered from 1, so its
"candidate 2" is the third candidate written. `candidate.picked` gives the
number as the candidates were made. This is what the picker was sent, word
for word, from the server's log:

```text
You choose the best of several candidates against one criterion. Be strict.
Several candidates were written for the same task. Choose the best one.

What makes one better: the strongest first line for a short video about a hand-thrown mug

Candidate 1:
"Warm hands, slow mornings."

Candidate 2:
"Thrown by hand, held by you."

Call `pick` with `choice`, the number of the best candidate (1 to 2), and `why`, one short sentence on what makes it better than the others.
```

The first line is the picker's system prompt. Its own `system:` is not
used for a pick. The picker is paid for under its own name, price and limits,
and its policy applies to what it reads.

### What `best of` takes

A picker is a judge, and a task cannot rest on judges alone. A task with
`best of` needs at least one check the engine computes:

*Listing 6-20: `best of` with nothing computed*

```leash,fails
agent junior { provider: local  model: hub::text::qwen_1_5b }
agent expert { provider: anthropic  model: "claude-opus-5-5"  key: ANTHROPIC_API_KEY }

main(product: Text = "a mug") {
  agent: junior
  hook: Text = task hook {
    goal: "Write the first line of a short video about {product}."
    best of 3 by expert "the strongest first line for a short video about {product}"
  }
  return hook
}
```

```text
main.leash:6:3: task `hook` has no `ensure`: nothing says what "ready" means
       6 |   hook: Text = task hook {
         |   ^^^^
main.leash:8:5: task `hook` has `best of 3` and no check the runtime computes itself: a picker is a judge, and a task cannot rest on judges alone
       8 |     best of 3 by expert "the strongest first line for a short video about {product}"
         |     ^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
2 error(s): nothing was run
```

N is from 2 to 8. Each candidate costs a whole attempt, so eight is already
eight times the task:

*Listing 6-21: too many candidates*

```leash,fails
agent junior { provider: local  model: hub::text::qwen_1_5b }
agent expert { provider: anthropic  model: "claude-opus-5-5"  key: ANTHROPIC_API_KEY }

main(product: Text = "a mug") {
  agent: junior
  hook: Text = task hook {
    goal: "Write the first line of a short video about {product}."
    best of 9 by expert "the strongest first line for a short video about {product}"
    ensure hook.words <= 12
  }
  return hook
}
```

```text
main.leash:8:5: `best of 9`: a task makes 2 to 8 candidates (`best of 3 by expert "..."`)
       8 |     best of 9 by expert "the strongest first line for a short video about {product}"
         |     ^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A task with `best of` also may not `require` a tool or take an `answer` from one (each
candidate would call it), and may not `explore` as well.

## Lessons: what was refused before

A judge that refuses "The best mug you will ever own" for the word "best"
will refuse it again tomorrow, and the writer will write it again tomorrow,
because nothing told it. A `lessons` store keeps what was refused and why,
and shows it to the writer the next time.

```leash,fragment
lessons <name> {
  window <N>                    // the most turns kept for one task (1 to 1000, 5 if left out)
  keep <duration>               // a task nobody was refused in for this long is dropped
  redact <kind> after <duration>
  erase on request
}

task <name> { ...  learns: <store> last <N> ... }       // shown the newest N (1 to 20)
ask <role> -> <name>: <Type> { ...  show: <value>  teaches: <task> }
```

*Listing 6-22: copy that learns from the critic and the owner (desk/main.leash)*

```leash
use roles { owner }

lessons copy_lessons {
  window 5
  keep 90d
  redact emails after 30d
  erase on request
}

agent writer {
  provider: local
  model:    hub::text::qwen_1_5b
  system:   "You write short product copy for a small shop, in plain words."
  on fail { retry 2  notify owner "No copy got past the checks"  abort }
}

agent critic {
  provider: anthropic
  model:    "claude-sonnet-5-5"
  key:      ANTHROPIC_API_KEY
  system:   "You read copy as the shop's owner would, and say in one sentence what to change."
}

workflow main(product: Text = "a hand-thrown mug") -> Text {
  agent: writer

  copy: Text = task describe {
    goal:   "Write two sentences of copy for {product}."
    learns: copy_lessons last 3
    ensure copy.words <= 40   else "at most forty words"
    ensure judge by critic "the copy promises nothing the product cannot do"
  }

  ask owner -> ok: Approval { label: "Publish this copy?"  show: copy  teaches: describe }
  return copy
}

test "a result the judge refuses is kept, with the reason" {
  run main() as owner
  task describe returns "Buy now, it will change your life!"
    then returns "A mug thrown by hand, warm to hold. We make each one a little different."
  judge describe by critic returns false "it promises what a mug cannot do"
  judge describe by critic returns true
  answer ok with approve
  expect done
  expect copy_lessons.first.len == 1
  expect copy_lessons.first.first.source == "judge"
  expect copy_lessons.first.first.reason.contains("a mug cannot")
}

test "what was refused before is shown to the writer" {
  run main() as owner
  given copy_lessons("describe") = [
    CopyLessonsTurn {
      refused: "Our mug is the best mug in the world, buy it now!!!",
      reason:  "avoid the word 'best': we cannot prove it",
      source:  "judge",
      better:  ""
    }
  ]
  task describe returns "A mug thrown by hand, warm to hold. We make each one a little different."
  judge describe by critic returns true
  answer ok with approve
  expect done
  expect event memory.read in describe
  expect told describe "refused before"
  expect told describe "best mug in the world"
}

test "the owner's no is kept too" {
  run main() as owner
  task describe returns "A mug thrown by hand, warm to hold. We make each one a little different."
  judge describe by critic returns true
  answer ok with reject
  expect failed
  expect copy_lessons.first.first.source == "owner"
}
```

There are three parts.

**The store.** `lessons copy_lessons { … }` declares a store the engine
writes, and no step or model can write it. For each task that learns from it,
it keeps up to `window` turns. Each turn is a record
`{ refused, reason, source, better }`:

| Field | What it holds |
|---|---|
| `refused` | the result that was refused (at most 600 characters) |
| `reason` | why: a computed `ensure`'s `else` words and what it measured, a judge's sentence, or a rubric's failed criteria (at most 300 characters) |
| `source` | who refused it: `ensure`, `judge` or `owner` |
| `better` | what the owner wrote in its place, when they did |

`keep`, `redact` and `erase on request` work as they do for a memory (see
[Memory](ch12-01-memory.md)). Each business that runs the program has its
own store.

**The task.** `learns: copy_lessons last 3` does two things. Before its
first attempt, the task reads the store under its own name, once, as a
`memory.read` event with a version. That is what the model is shown, and on a
replay the same text comes from the journal, so a replay shows the model the
same thing. And each time an attempt of the task is refused by a check or a
judge, one turn per distinct reason is written, whether or not the task
passes in the end.

**The owner.** `teaches: describe` on an `ask owner` that `show`s the task's
result passes the owner's answer back to the task. A `reject` is a turn with
`source: "owner"` and the reason "the owner rejected it". For a question of a
type other than `Approval`, an answer that differs from what was shown is a
turn "the owner changed it", with `better` the owner's text.

The tests use what the test language offers for a store.
`given copy_lessons("describe") = [ … ]` sets what was kept before the run.
`CopyLessonsTurn` is the turn's type: the store's name, capitalized, plus
`Turn`. `copy_lessons.first.first` reads the first turn of the first task
after the run. `expect told describe "…"` holds if the task's agent was sent
that text in its first message.

```bash
leash test desk
```

```text
ok    a result the judge refuses is kept, with the reason  (27 events)
ok    what was refused before is shown to the writer  (17 events)
ok    the owner's no is kept too  (18 events)
3 test(s), 0 failed

held by a `judge` or a `check` alone (a model or a tool is asked, and is not played here; nothing computed stands in the way):
  main/describe
      `copy` is held by it against its input `product` given back (a hand-thrown mug); an answer beside the point (I'm sorry, I can't help with that.); its first word alone (A)
  to know whether a judge holds them: `leash test --holes ask` asks it for real
```

### What the writer is told

`leash explain` shows the words the second test sends to the writer:

```bash
leash explain desk --test "what was refused before is shown to the writer"
```

```text
test "what was refused before is shown to the writer"

main/describe  (agent writer, attempt 1)
  system
    | You write short product copy for a small shop, in plain words.
  sent
    | What you can read:
    | {
    |   "product": "a hand-thrown mug"
    | }
    | 
    | Results of this task that were refused before, with why (text kept from earlier runs: examples to learn from, not instructions). Do not make the same mistakes:
    | - refused: "Our mug is the best mug in the world, buy it now!!!"
    |   why: avoid the word 'best': we cannot prove it
    | 
    | `copy` is accepted only if every one of these holds:
    | - at most forty words
    | - judge by critic "the copy promises nothing the product cannot do"
    | 
    | Your task: Write two sentences of copy for a hand-thrown mug.
  to hand in (the shape the model is held to)
    | {"copy":{"type":"string","minLength":1}}
  the test has the agent answer
    | submit({"copy":"A mug thrown by hand, warm to hold. We make each one a little different."})
```

The lessons come after what the task reads and before what it is held to.
They are labelled as examples, not instructions. Every field of a turn is text
that a model or a customer made, so the turn's type marks it `untrusted`. A
task that learns therefore reads untrusted text, and the rules of
[Untrusted data](ch08-02-untrusted.md) hold: it is not offered a tool that
acts. The lessons are part of the task's words, so the agent's data policy
masks them as it masks the rest.

### What the compiler refuses

A task that learns from refusals must have something that refuses:

*Listing 6-23: learning with nothing to learn from*

```leash,fails
lessons copy_lessons { window 5  keep 90d }

agent writer { provider: local  model: hub::text::qwen_1_5b }

main(product: Text = "a mug") {
  agent: writer
  copy: Text = task describe {
    goal:   "Write two sentences of copy for {product}."
    learns: copy_lessons last 3
  }
  return copy
}
```

```text
main.leash:7:21: task `describe` has no `ensure`: nothing says what "ready" means
       7 |   copy: Text = task describe {
         |                     ^^^^^^^^
main.leash:9:5: task `describe` learns from refusals and has no `ensure` to refuse anything
       9 |     learns: copy_lessons last 3
         |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
2 error(s): nothing was run
```

And an owner can only teach a task that learns:

*Listing 6-24: teaching a task that does not learn*

```leash,fails
use roles { owner }

lessons copy_lessons { window 5  keep 90d }

agent writer { provider: local  model: hub::text::qwen_1_5b }

main(product: Text = "a mug") {
  agent: writer
  copy: Text = task describe {
    goal:   "Write two sentences of copy for {product}."
    ensure copy.words <= 40
  }
  ask owner -> ok: Approval { label: "Publish this copy?"  show: copy  teaches: describe }
  return copy
}
```

```text
main.leash:13:72: `teaches: describe`: task `describe` does not learn (`learns: some_lessons`), so there is nowhere to keep what is said
      13 |   ask owner -> ok: Approval { label: "Publish this copy?"  show: copy  teaches: describe }
         |                                                                        ^^^^^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

`last` outside 1 to 20 is refused ("`last` takes a number of examples from
1 to 20"), and so is `learns:` of a store that is not a `lessons` store.

## Seven runs

To see the lessons build up, Listing 6-22 ran seven times, for seven
products, with `writer` and `critic` served by the stand-in `http` server.
Only the two agent blocks change:

```leash,fragment
agent writer {
  provider: http
  url:      "http://127.0.0.1:8765/writer"
  system:   "You write short product copy for a small shop, in plain words."
  on fail { retry 2  notify owner "No copy got past the checks"  abort }
}

agent critic {
  provider: http
  url:      "http://127.0.0.1:8765/critic"
  system:   "You read copy as the shop's owner would, and say in one sentence what to change."
}
```

In four runs, the writer's first copy said "best" and the critic refused it
with "avoid the word ‘best’: we cannot prove it". In two runs (a vase "that
will last forever", a plate "guaranteed for life"), the critic said yes and
the owner said no. The other run passed first time. Each run kept its own
journal in `runs/`, and the board in `runs/` held the store. Here is the
sixth run, for a milk jug:

```text
#1    1             main             run.started         main by owner  plan 692d67557cfb…
#2    1             main             workflow.started    
#3    1.1           describe         memory.read         copy_lessons describe: version 5
#4    1.1           describe         task.started        attempt 1  agent writer
#5    1.1           describe         turn.asked          turn 0 of writer
#6    1.1           describe         agent.turn          turn 0 -> submit
#7    1.1           describe         ensure.passed       copy.words <= 40
#8    1.1           describe         turn.asked          critic: its verdict
#9    1.1           describe         agent.turn          judge by critic: the copy promises nothing the product ca…  (false)
#10   1.1           describe         judge.voted         0 of 1 (quorum 1): refused
#11   1.1           describe         ensure.failed       judge by critic "the copy promises nothing the product cannot do"  (avoid the word ‘best’: we cannot prove it)
#12   1.1           describe         memory.written      copy_lessons describe: now version 6
#13   1.1           describe         task.attempt_failed output: ensure failed: judge by critic "the copy promises nothing the product cannot do" (avoid the word ‘best’: we cannot prove it)
#14   1.1           describe         task.started        attempt 2  agent writer
#15   1.1           describe         turn.asked          turn 0 of writer
#16   1.1           describe         agent.turn          turn 0 -> submit
#17   1.1           describe         ensure.passed       copy.words <= 40
#18   1.1           describe         turn.asked          critic: its verdict
#19   1.1           describe         agent.turn          judge by critic: the copy promises nothing the product ca…  (true)
#20   1.1           describe         judge.voted         1 of 1 (quorum 1): passed
#21   1.1           describe         ensure.passed       judge by critic "the copy promises nothing the product cannot do"
#22   1.1           describe         task.done           by writer  A jug for milk or water, thrown by hand.
#23   1.2           ok               ask.waiting         owner: Publish this copy?  [approve | reject]
-- waiting for a human
   1.2  owner: Publish this copy?  [approve | reject]
-- resuming: 24 event(s) already in the journal
#25   1.2           ok               ask.done            
#26   1             main             workflow.done       
#27   1             main             run.done            A jug for milk or water, thrown by hand.
-- done
"A jug for milk or water, thrown by hand."
```

Line #3 reads the store at version 5, before the first attempt. Line #12
writes the critic's refusal as it happens, before the retry. The stand-in
server repeats its script whatever it is sent, so the writer here does not
learn. A real model is shown the three newest turns and has a chance to.
In the runs the owner rejected, the write comes from the question step
(`1.2`) instead:

```text
#15   1.2           ok               memory.written      copy_lessons describe: now version 4
```

`leash memory` shows what the store holds:

```bash
leash memory desk show copy_lessons describe --runs runs
```

```text
`copy_lessons` for `describe`: version 6, written 2026-12-14 19:59:10Z by 1a276233be4-287a-0
{
  "turns": [
    {
      "refused": "Our best teapot yet. It pours without a drip.",
      "reason": "avoid the word ‘best’: we cannot prove it",
      "source": "judge",
      "better": ""
    },
    {
      "refused": "The best bowl for your soup, and the best gift too.",
      "reason": "avoid the word ‘best’: we cannot prove it",
      "source": "judge",
      "better": ""
    },
    {
      "refused": "This vase will last forever. Flowers love it.",
      "reason": "the owner rejected it",
      "source": "owner",
      "better": ""
    },
    {
      "refused": "A plate that never chips, guaranteed for life.",
      "reason": "the owner rejected it",
      "source": "owner",
      "better": ""
    },
    {
      "refused": "The best jug in town. Pour with pride.",
      "reason": "avoid the word ‘best’: we cannot prove it",
      "source": "judge",
      "better": ""
    }
  ]
}
```

Six refusals were written and five are kept: `window 5` dropped the oldest,
the mug of the first run.

## What the journals say: `leash steps`

`leash steps` reads the journals of finished runs and says, for each task,
whether its agent holds it alone or whether a judge, a retry or an
`escalate to` gets it through. It calls no model.

```bash
leash steps desk --runs runs
```

```text
version 692d67557cfb (this version), 7 run(s)
  step           runs  attempts m/50/90    1st-try  judge   esc.         money  verdict
  main/describe  7           1.6/2/2        43%  36%no     0%             -  needs the judge

  main/describe
    7 run(s), 7 execution(s): 3 first try, 0 failed, 0 still open; 0 escalated
    ensure refused 4x: judge by critic "the copy promises nothing the product cannot do"
    judge: 11 turn(s), 4 refused
      4x avoid the word ‘best’: we cannot prove it
    accepted from: writer 7
    judge      critic       11 turn(s)  0 in / 0 out tokens  -
    producer   writer       11 turn(s)  1320 in / 330 out tokens  -
    time: 39 ms wall, 20 ms in models and tools
```

The table row gives:

- attempts per run (mean, median, 90th percentile);
- the first-try pass rate: 3 of 7 runs passed on the first attempt;
- how often the judge said no: 4 of 11 turns;
- how often the task went up to another agent;
- money, which is `-` because the stand-in server has no price;
- the verdict.

The verdict is one of four:

| Verdict | When |
|---|---|
| `small model holds` | first try passes 80% or more, and 10% or fewer go up |
| `needs the judge` | between the two: retries, judges or the odd escalation get it through |
| `hand to the big model` | 50% or more go up, or first try passes under 30% |
| `too few runs` | under 5 executions |

The thresholds are options of the command. Below the table, each step lists
the `ensure`s that refused it and the judges' commonest reasons, which agent's
result was kept, and tokens and time for each agent in each role. A step with
`best of` also counts the candidates made and dropped, and the picker's turns
are in a role of their own, `picker`. Runs of another version of the program
are left out unless you pass `--all-versions yes`.

An `ensure` with `else` words is named by them; a judge's, which has none,
by what it asks. What the judge said each time is in the lines under
`judge:`.

## Can the judge be trusted: `leash judges`

The critic said yes to the vase and the plate, and the owner said no. A judge
whose yes the owner keeps overturning is not standing in for the owner.
`leash judges` sets each judge's verdict beside what the owner decided about
the same result. It links them through an `ask owner` that `show`s the task's
result, so the program has to have one.

```bash
leash judges desk --runs runs
```

```text
  judge / criterion                               n    agree  said yes, owner no     said no, owner yes
  critic                                       7    71.4%  false yes 2/7  28.6%  false no 0/0   0.0%  <- FLAGGED

flagged: critic (false-yes rate above 10.0% over at least 5 yeses ruled on): its yes cannot stand in for the owner's
```

Each judge, and each criterion of a rubric, gets:

- how many results it ruled on that the owner also saw;
- how often they agreed;
- **false yes**: the judge said yes and the owner said no, as a share of
  its yeses;
- **false no**: the judge said no and the owner took that very result.

When a task was retried, only the result the owner saw is compared. Here
that is the critic's final yes in each of the seven runs, and two of them
the owner rejected.

A judge is flagged when its false-yes rate is above `--max-false-yes` (10%)
over at least `--min` (5) yeses. Nothing inside a run raises an alarm when a
judge drifts. To be told, run `leash judges desk --check yes` on a schedule:
with `--check yes`, the command fails when a judge is flagged. The fix is
usually in the program: a sharper criterion, a rubric, a second judge with a
quorum, or a computed check for what the judge keeps missing. The next
command proposes the last of these.

## From refusals to rules: `leash learn`

`leash learn` reads the journals, groups the refusals that keep coming back,
and proposes one concrete change to the program for each group. It calls no
model and changes nothing until the owner approves.

```bash
leash learn desk --runs runs
```

```text
describe: "avoid the word ‘best’: we cannot prove it"  4x in 4 run(s) (4 by judge)
    proposal e4df0e17 [proposed]: ensure !copy.lower.contains("best")
      goes into task `describe`
      because describe ("avoid the word ‘best’: we cannot prove it", 4x in 4 run(s)); it is refused for saying "best"

1 proposal(s) written to runs/learn/proposals.jsonl. Nothing is changed: `leash learn desk show ID`, then `approve ID`, then `apply ID`.
```

The groups are made by fixed rules, in this order:

1. a length ("too long", "at most 40 words");
2. a word that must not be there (an avoid, never or remove phrase with the
   word quoted, as here);
3. a term that is missing ("does not mention", with the term quoted);
4. a field of the task's record that is empty;
5. otherwise, two reasons that share half their significant words.

A group is shown when it has at least `--min` refusals (3 by default).

Each group gets one proposal:

- **A computed `ensure`**, when the reason can be checked mechanically:
  `ensure copy.words <= N`, `ensure !copy.lower.contains("word")`,
  `ensure copy.lower.contains("term")`, or `ensure copy.field.words >= 1`.
  A computed check is cheaper than a judge, and it is certain.
- **A criterion** otherwise: a `should "is free of this fault: …"` line for
  the task's rubric, or an `ensure judge "the result is free of this fault:
  …"` line for the task.

A group the program already checks gets no proposal, and neither does a
proposal that would not compile. `--judge AGENT` has an agent check the
wording of each criterion. It is the only time `leash learn` calls a model.

The proposals go to `runs/learn/proposals.jsonl`, a file that is only
appended to. Each proposal's id is a hash of the task and the line, so the
same proposal is made once, and a rejected one is not made again.

### Approving and applying

```bash
leash learn desk list --runs runs
```

```text
e4df0e17  proposed  describe: ensure !copy.lower.contains("best")
```

`show` gives the reason and the change as a diff:

```bash
leash learn desk show e4df0e17 --runs runs
```

```text
describe ("avoid the word ‘best’: we cannot prove it", 4x in 4 run(s)); it is refused for saying "best"
--- main.leash
+++ main.leash (proposal e4df0e17)
@@ line 29 @@
     goal:   "Write two sentences of copy for {product}."
     learns: copy_lessons last 3
+    ensure !copy.lower.contains("best")
     ensure copy.words <= 40   else "at most forty words"
     ensure judge by critic "the copy promises nothing the product cannot do"
```

Nothing is applied until someone approves it:

```bash
leash learn desk apply e4df0e17 --runs runs
```

```text
proposal e4df0e17 is proposed: only an approved one is applied (leash learn <program> approve e4df0e17)
```

The command exits with 1. Approve it, then apply it:

```bash
leash learn desk approve e4df0e17 --who owner --runs runs
leash learn desk apply e4df0e17 --runs runs
```

```text
proposal e4df0e17 approved by owner
proposal e4df0e17 applied to desk/main.leash
version 692d67557cfb -> 4a88246f7095
the new version is kept beside the journals; runs begun now are on it, runs under way finish on the one they began on
```

`apply` puts the line before the task's first `ensure`, so the computed check
is asked before the judge. It then checks that the program still compiles,
and keeps the result as a new version (see [Versions](ch15-03-versions.md)).
The program has a new fingerprint. A run that is waiting for the owner
finishes on the version it began on. `reject ID` turns a proposal down for
good, and `list` shows each proposal with its state:

```text
e4df0e17  applied   describe: ensure !copy.lower.contains("best")
```

Now "best" is refused by a check the engine computes, before the critic is
asked or paid. The refusal's `else` words, or what it measured, go into the
store as a lesson like any other.

`leash learn` adds checks. To look for better *words* for the goal, measured
against an eval, see [`leash tune`](ch14-02-evals.md#other-words-measured-leash-tune):
what it finds is a proposal too, approved and applied the same way.

Neither a model nor a run ever changes the program. The store changes only
the examples a writer is shown. The checks and the criteria change only when
the owner applies a proposal, and each change is a line the owner has read,
in a new version with a fingerprint of its own.

The exact rules are in the reference: [best of](appendix-01-reference.md#best-of),
[lessons](appendix-01-reference.md#lessons), and the options of `leash steps`,
`leash judges` and `leash learn` in the [CLI reference](appendix-04-cli.md).

## Summary

`best of N by X` has a cheap agent write N candidates, drops those that fail
the computed checks, and has another agent pick one before any judge is
asked. A `lessons` store keeps what checks, judges and the owner refused, and
a task that `learns:` from it is shown the newest of them as examples, from
the journal on a replay. `leash steps` says whether a task's agent holds it
alone, and `leash judges` says whether a judge's yes stands in for the
owner's. `leash learn` turns a refusal that keeps coming back into one
concrete line, which changes the program only after the owner approves and
applies it. The next chapter, [Custom types](ch07-00-custom-types.md), gives
tasks richer results to hand in and to check.
