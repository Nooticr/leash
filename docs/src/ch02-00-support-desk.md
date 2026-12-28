# Tutorial: a support desk

Let's build a real program together. This chapter writes a small support
desk, one step at a time, the way *The Rust Programming Language* builds its
guessing game: each listing changes the one before it a little, and the text
says what changed and why. Along the way you will meet most of what makes
Leash different: an agent, a task whose result is one of a few words, a
branch, a question to a person, a failure that someone hears about, tests
that play it all with no model, and a journal that proves afterwards what
happened.

Each new idea gets a sentence or two here and a link to the chapter that
explains it fully. Do not worry about understanding every detail; the rest
of the book is there for that.

Here is what the desk does. A customer sends a message. The desk asks a
model whether the message is a request for a refund or a question. A
question gets a short, friendly answer written by the model. A refund is
money, so before the desk promises one, the shop's owner must say yes. If
the model cannot write an acceptable answer after three tries, the owner is
told, rather than the message being dropped.

## Setting up a new program

Make a new program called `desk`:

```bash
leash new desk
```

```text
created desk/main.leash
  leash test desk                plays its test: no model, no key, no network
  leash run desk                 runs it
  leash run desk name=Ana        with an input
  leash new <dir> --agent anthropic|local   a program that asks a model
```

`leash new` wrote the hello-world program of
[Chapter 1](ch01-02-hello-world.md). Replace the contents of
`desk/main.leash` with this:

*Listing 2-1: a desk that receives a message and says so (desk/main.leash)*

```leash
// A support desk: it reads one message from a customer.

main(message: Text = "Where is my parcel?") {
  say "New message: {message}"
  return "received"
}
```

`main` takes one input, `message`, a `Text` with a default so that the
program runs with no input at all. It says what it received and hands back
the text `"received"`. Run it with a message:

```bash
leash run desk message="Please refund order 7." --view lines
```

```text
#1    1             main             run.started         main  plan cdf2ff537132…
#2    1             main             workflow.started    
#3    1.1           say              said                New message: Please refund order 7.
#4    1             main             workflow.done       
#5    1             main             run.done            received
-- done
"received"
```

Each line is an event of the run: the step's address, its name, what
happened. (`--view lines` prints the run this way in a terminal too, in
place of the live tree.) The desk receives messages. Now let's have it
read them.

## Asking a model to sort the message

Sorting a message is work for a model. In Leash, work for a model is a
**task**, and the model that does it is an **agent**. Here is the desk with
both:

*Listing 2-2: an agent sorts the message into one of two kinds (desk/main.leash)*

```leash
// A support desk: it sorts each message a customer sends.

agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk
  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }
  say "This message is a {kind}."
  return kind
}
```

Three things are new.

```leash,fragment
agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}
```

The `agent` block declares who does the work: a small model from the
engine's catalogue, run on this machine (`provider: local`), so the program
needs no key. You met this in [Hello, agent!](ch01-03-hello-agent.md);
agents are [Chapter 5](ch05-00-agents.md).

```leash,fragment
type Kind = "refund" | "question"
```

This declares a **choice type**: a `Kind` is a text that is exactly
`"refund"` or exactly `"question"`, and nothing else. It is the most useful
type in Leash for work done by a model, because it turns an answer in free
words into one of a few values the program can branch on. Choice types are
covered in [Types](ch03-02-types.md#choice-types).

```leash,fragment
  agent: desk
  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }
```

`agent: desk` says that the tasks of `main` are done by `desk`. Then comes
the task. `kind: Kind = task sort { ... }` declares a task named `sort`,
whose result is called `kind` and has the type `Kind`. Its `goal` is what
the model is asked, with the message written into it.

The type does a lot of work here. The model is shown the two words it may
hand in, and the engine refuses anything else: `"Refund"`, `"a refund
request"`, or a sentence about refunds are all of the wrong type, and the
model is asked again. So once the task is done, `kind` is certainly one of
the two words.

`unchecked: ok` needs a word of explanation. A task normally says what
"done" means with `ensure` lines, as the `greet` task of Chapter 1 did. Here
there is nothing to add: a result that is one of two words is already
checked by its type. Leash still asks you to say so, in so many words, so
that a task held to nothing but its type is never an accident. Leave the line
out and the compiler refuses the task:

*Listing 2-3: the sorting task with nothing that says when it is done (desk/main.leash)*

```leash,fails
agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk
  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
  }
  return kind
}
```

```text
main.leash:10:21: task `sort` has no `ensure`: nothing says what "ready" means (its result is choices alone: `unchecked: ok` takes it as it comes)
      10 |   kind: Kind = task sort {
         |                     ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The message says what is wrong and, since the result is a choice, which
line makes it right. Tasks and their settings are
[Chapter 6](ch06-00-tasks.md).

With `unchecked: ok` back in place, look at the plan of Listing 2-2:

```bash
leash plan desk
```

```text
plan 21181c0e4407
1               main                       workflow  
1.1               sort                     task      tools=[] ensure x0
1.2               say                      say       
```

The task `sort` is step `1.1`, with no tools and no `ensure`; the `say` is
`1.2`. You could run this program now, and the first run would fetch the
model. We will not run it yet: a test can play it with no model at all, and
we will write the tests once the desk is whole.

## Answering questions

A question gets an answer; a refund, for now, gets a holding line. That is a
branch:

*Listing 2-4: questions are answered by the model, refunds wait (desk/main.leash)*

```leash
// A support desk: it sorts each message, and answers the questions.

agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk

  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }

  reply = if kind == "refund" {
    yield "A person will look at your refund."
  } else {
    let answer = task "A short, friendly answer to: {message}" {
      ensure answer.words >= 5    else "a sentence, not a word"
      ensure answer.words <= 60   else "at most sixty words"
    }
    yield answer
  }

  return reply
}
```

```leash,fragment
  reply = if kind == "refund" {
    yield "A person will look at your refund."
  } else {
    ...
    yield answer
  }
```

`if` chooses between two branches by a condition, here whether `kind` is
`"refund"`. Each branch ends with `yield`, which hands a value out of the
branch, and `reply = if ...` gives that value a name. So `reply` is the
holding line or the answer, whichever branch was played. In Leash an `if`
gives a value, as it does in Rust; [Control flow](ch03-05-control-flow.md)
explains `if`, `match` and loops, and how a branch that holds steps differs
from one that only computes.

The compiler knows the two words of `Kind`. Had you written `kind ==
"refnud"`, it would refuse the comparison, since `"refnud"` is not a `Kind`.

```leash,fragment
    let answer = task "A short, friendly answer to: {message}" {
      ensure answer.words >= 5    else "a sentence, not a word"
      ensure answer.words <= 60   else "at most sixty words"
    }
```

This is a second task, written in the **short form**: `let answer = task
"..."` is a task named after its result, `answer`, whose goal is the text
after `task`, and whose result is a `Text`. The braces after it hold its
checks. `answer.words` is the number of words in the answer, so the two
`ensure` lines say: at least five words, at most sixty. An answer of one
word, or of two hundred, is refused, and the model is told which line it
failed, in the words after `else`.

The plan now has both branches:

```bash
leash plan desk
```

```text
plan 6349cb459f48
1               main                       workflow  
1.1               sort                     task      tools=[] ensure x0
1                 if kind == "refund"        
1                 else                       
1.2                 answer                 task      tools=[] ensure x2
```

Both branches are on the plan before anything runs. Which one a run plays is
decided by `kind`, and written in the journal when it is.

## Asking the owner before a refund

A refund costs the shop money, so the desk must not promise one on a model's
word. The owner decides. In Leash a question to a person is an `ask`:

*Listing 2-5: the owner approves each refund (desk/main.leash)*

```leash
// A support desk: it sorts each message, answers the questions,
// and asks the owner before it promises a refund.

agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

use roles { owner }

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk

  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }

  reply = if kind == "refund" {
    ask owner -> ok: Approval {
      label: "Refund this customer?"
      show:  message
    }
    yield "Your refund is on its way."
  } else {
    let answer = task "A short, friendly answer to: {message}" {
      ensure answer.words >= 5    else "a sentence, not a word"
      ensure answer.words <= 60   else "at most sixty words"
    }
    yield answer
  }

  return reply
}
```

```leash,fragment
use roles { owner }
```

`use roles` declares the kinds of people the program deals with. A program
names roles, never people: who is the owner is decided when the program
runs.

```leash,fragment
    ask owner -> ok: Approval {
      label: "Refund this customer?"
      show:  message
    }
```

`ask owner` puts a question to someone with the role `owner`. The answer is
named `ok` and has the type `Approval`: a yes or a no. `label` is the
question, and `show` is what the person is shown with it, here the
customer's message.

When the run reaches the `ask`, it **waits**. It does not hold a process
open: the run is parked on its journal, for a minute or a week, and goes on
when the owner answers (from the command line, the HTTP server, or the live
view of `leash run`). If the owner says yes, the step is done and the branch
goes on to its `yield`. If the owner says no, the step fails, and the reply
is never promised.

The `label` is fixed text. What changes from run to run goes in `show`, so
that the question itself is the same for every customer and can be counted,
listed and given rules. The compiler holds you to that:

*Listing 2-6: a question whose label holds a value (desk/main.leash)*

```leash,fails
agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

use roles { owner }

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk
  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }
  reply = if kind == "refund" {
    ask owner -> ok: Approval {
      label: "Refund {message}?"
    }
    yield "Your refund is on its way."
  } else {
    yield "We will answer soon."
  }
  return reply
}
```

```text
main.leash:18:7: a label is plain text, the same in every run: it cannot hold `{...}`. What differs goes in `show:` (or in the `goal` of a task)
      18 |       label: "Refund {message}?"
         |       ^^^^^^^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The `ask` is a step of the plan like any other:

```text
plan 2395a850618c
1               main                       workflow  
1.1               sort                     task      tools=[] ensure x0
1                 if kind == "refund"        
1.2                 ok                     ask       owner decides
1                 else                       
1.3                 answer                 task      tools=[] ensure x2
```

Questions, approvals and the people behind roles are
[Chapter 9](ch09-00-people.md).

## When the model keeps failing

What if the model cannot write an answer that passes its checks? With
nothing said, the engine tries a task three times, then fails the run and
tells whoever started it. A desk should say more than that: someone should
hear that a customer went unanswered. That is an `on fail` block:

*Listing 2-7: the owner is told when a message cannot be answered (the start of main, desk/main.leash)*

```leash,fragment
main(message: Text = "Where is my parcel?") {
  agent: desk
  on fail {
    retry 2
    notify owner "A message could not be answered"
    abort
  }
  ...
```

Written in `main`, the `on fail` applies to every task of `main`. Its
actions are played in order when a task fails:

- `retry 2`: try the task twice more, so three attempts in all. Each new
  attempt is told why the ones before it were refused.
- `notify owner "..."`: when the retries are used up, send this message to
  the owner.
- `abort`: then stop the run, failed, with the reason.

The compiler refuses an `on fail` that tells nobody. A program may give up
on a task, but it may not give up silently:

*Listing 2-8: an `on fail` that tells nobody (desk/main.leash)*

```leash,fails
agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

use roles { owner }

main(message: Text = "Where is my parcel?") {
  agent: desk
  on fail {
    retry 2
    abort
  }
  let answer = task "A short, friendly answer to: {message}" {
    ensure answer.words >= 5    else "a sentence, not a word"
  }
  return answer
}
```

```text
main.leash:10:3: `on fail` must `notify` or `ask` someone: no failure is silent
      10 |   on fail {
         |   ^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

`on fail` can also hand a task to a stronger agent, or ask a person what to
do; [Chapter 10](ch10-00-failures.md) has every action.

## Testing the desk

The desk is complete. Before running it with a model, let's make sure it
does what we meant, with **tests**. A test plays a whole run on the real
engine, and scripts what each agent hands in and what each person answers.
Here is the whole program, with four tests at the end:

*Listing 2-9: the support desk, with its tests (desk/main.leash)*

```leash
// A support desk: it sorts each message, answers the questions,
// and asks the owner before it promises a refund.

agent desk {
  provider: local
  model:    hub::text::qwen_0_5b
}

use roles { owner }

type Kind = "refund" | "question"

main(message: Text = "Where is my parcel?") {
  agent: desk
  on fail {
    retry 2
    notify owner "A message could not be answered"
    abort
  }

  kind: Kind = task sort {
    goal: "Is this message a refund request or a question? {message}"
    unchecked: ok
  }

  reply = if kind == "refund" {
    ask owner -> ok: Approval {
      label: "Refund this customer?"
      show:  message
    }
    yield "Your refund is on its way."
  } else {
    let answer = task "A short, friendly answer to: {message}" {
      ensure answer.words >= 5    else "a sentence, not a word"
      ensure answer.words <= 60   else "at most sixty words"
    }
    yield answer
  }

  return reply
}

test "a question gets an answer" {
  run main(message: "Where is my parcel?") as owner
  task sort returns "question"
  task answer returns "Your parcel left this morning and arrives tomorrow."
  expect done
  expect result == "Your parcel left this morning and arrives tomorrow."
}

test "a refund waits for the owner" {
  run main(message: "Please refund order 7.") as owner
  task sort returns "refund"
  expect waiting
}

test "a refund the owner approves is promised" {
  run main(message: "Please refund order 7.") as owner
  task sort returns "refund"
  answer ok with approve
  expect done
  expect result == "Your refund is on its way."
}

test "an answer of one word is refused, and the owner is told" {
  run main(message: "Where is my parcel?") as owner
  task sort returns "question"
  task answer returns "Soon."
  expect failed
  expect event ensure.failed in answer
  expect event notify.sent
}
```

Each test starts with `run`, the workflow to play and its inputs, and `as
owner`, the role that starts it. Then come the scripted lines:

- `task sort returns "question"` is what the agent hands in for the task
  `sort`. The scripted answer goes through the same checks as a real one: a
  test that scripted `"complaint"` would see the engine refuse it, since it
  is not a `Kind`.
- `answer ok with approve` is what the owner answers to the question named
  `ok`.
- `expect` lines say how the run must end (`done`, `failed`, `waiting`),
  what it must hand back (`result`), and which events its journal must hold
  (`ensure.failed in answer`, `notify.sent`).

The second test scripts no answer from the owner, and expects the run to be
`waiting`: that is what a run does while a question is open. The last test
scripts an answer of one word; the engine refuses it at every attempt, the
`on fail` gives up after three, tells the owner, and the run fails.

Run them:

```bash
leash test desk
```

```text
ok    a question gets an answer  (15 events)
ok    a refund waits for the owner  (8 events)
ok    a refund the owner approves is promised  (12 events)
ok    an answer of one word is refused, and the owner is told  (29 events)
4 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/answer
      `answer` would pass as an answer beside the point (I'm sorry, I can't help with that.)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

All four pass. The paragraph after them is `leash test` doing one more
thing: it makes up wrong results from the answers the tests handed in, and
plays them through each task's checks. Here it found that the checks of
`answer` would let through "I'm sorry, I can't help with that.", which is
between five and sixty words and answers nothing. That is true: our checks
bound the length of the answer and nothing else. A desk in production would
hold the answer to more (that it speaks of the customer's order, or that a
second model judges it relevant); [`ensure`: what done means](ch06-02-ensure.md)
shows how. For this tutorial, the report has done its job: you know exactly
what the checks do not cover.

A test that fails says where. Change the expected result of the first test
to `"Your parcel arrives today."`:

```text
FAIL  a question gets an answer
        desk/main.leash:48: expected result == "Your parcel arrives today.": result is "Your parcel left this morning and arrives tomorrow."
ok    a refund waits for the owner  (8 events)
ok    a refund the owner approves is promised  (12 events)
ok    an answer of one word is refused, and the owner is told  (29 events)
4 test(s), 1 failed
```

(The report on the checks follows, as before.) `leash test` exits with
status 1, so a program whose tests fail cannot slip into a build. Put the
expected result back. Tests are [Chapter 14](ch14-01-tests.md).

### What the model will be sent

The tests also tell `leash explain` what to show. Ask it what the model is
sent for the sorting task, in the test of a refund:

```bash
leash explain desk --test "a refund waits for the owner"
```

The end of its output:

```text
main/sort  (agent desk, attempt 1)
  sent
    | What you can read:
    | {
    |   "message": "Please refund order 7."
    | }
    | 
    | Your task: Is this message a refund request or a question? Please refund order 7.
  to hand in (the shape the model is held to)
    | {"kind":{"type":"string","enum":["refund","question"]}}
  the test has the agent answer
    | submit({"kind":"refund"})
```

The model reads the message, the goal, and the shape it must hand in: a
`kind` that is one of the two words. Before that, `leash explain` says what
the program leaves to the engine; for this desk:

```text
  workflow main
    sort
        `unchecked: ok`: a text no check reads is taken as it comes, and the run does not say so
        when it fails, its workflow's `on fail`: 3 attempts in all, then `owner` is told, then the run fails
    answer
        when it fails, its workflow's `on fail`: 3 attempts in all, then `owner` is told, then the run fails
```

## Running the desk

Now a real run. With the program as it is, `leash run desk` fetches the
model the first time (see [Installation](ch01-01-installation.md#a-local-model-is-fetched-the-first-time)),
then plays the plan. A model's words differ from run to run, so to print a
run in this book the agent was pointed at a model server on this machine
that gives fixed answers (`provider: openai` with a `url:`, as
[Chapter 5](ch05-02-providers.md) explains). Everything else is the program
of Listing 2-9, which is why the plan's fingerprint below is not the one
`leash plan` prints for it: the agent is part of the plan.

A question first:

```bash
leash run desk message="Where is my parcel?" --view lines
```

```text
#1    1             main             run.started         main by owner  plan 962e1ea308fb…
#2    1             main             workflow.started    
#3    1.1           sort             task.started        attempt 1  agent desk
#4    1.1           sort             turn.asked          turn 0 of desk (qwen_0_5b)
#5    1.1           sort             agent.turn          turn 0 -> submit
#6    1.1           sort             task.done           by desk  question
#7    1             main             branch.taken        kind == "refund"  (else branch)
#8    1.3           answer           task.started        attempt 1  agent desk
#9    1.3           answer           turn.asked          turn 0 of desk (qwen_0_5b)
#10   1.3           answer           agent.turn          turn 0 -> submit
#11   1.3           answer           ensure.passed       answer.words >= 5
#12   1.3           answer           ensure.passed       answer.words <= 60
#13   1.3           answer           task.done           by desk  Your parcel left our shop this morning and should reach you …
#14   1             main             workflow.done       
#15   1             main             run.done            Your parcel left our shop this morning and should reach you tomorrow.
-- done
"Your parcel left our shop this morning and should reach you tomorrow."
```

Follow it down. The task `sort` started, the model was asked (`turn.asked`)
and answered by calling `submit`, and the task was done with `question`. The
`if` took its `else` branch, and the journal says which and why. The task
`answer` started; the model handed in its answer; both checks passed, each on
a line of its own; the task was done; the run handed back the answer. Nobody
started this run with a role, so it was started as the first role that may
start it, `owner`.

### A run that waits for a person

Now a refund. This time keep the run in a journal, since it is going to
stop halfway:

```bash
leash run desk message="Please refund order 7." --journal runs/refund.jsonl --view lines
```

```text
#1    1             main             run.started         main by owner  plan 962e1ea308fb…
#2    1             main             workflow.started    
#3    1.1           sort             task.started        attempt 1  agent desk
#4    1.1           sort             turn.asked          turn 0 of desk (qwen_0_5b)
#5    1.1           sort             agent.turn          turn 0 -> submit
#6    1.1           sort             task.done           by desk  refund
#7    1             main             branch.taken        kind == "refund"  (then branch)
#8    1.2           ok               ask.waiting         owner: Refund this customer?  [approve | reject]
-- waiting for a human
   1.2  owner: Refund this customer?  [approve | reject]
```

The model sorted the message as a refund, the `if` took its `then` branch,
and the `ask` at address `1.2` is waiting for the owner. `leash run` exits
with status 2, *waiting*, and nothing is left running: the whole state of
the run is in `runs/refund.jsonl`.

The owner answers with `leash answer`, naming the journal, the question's
address, the answer, the role they answer as, and (if they like) their
name:

```bash
leash answer runs/refund.jsonl 1.2 approve --as owner --who Tiphaine
```

```text
recorded: Tiphaine as owner answered `approve` to 1.2. Run again with the same journal to continue.
```

The answer is now in the journal. Running the same command again picks the
run up where it stopped:

```bash
leash run desk message="Please refund order 7." --journal runs/refund.jsonl --view lines
```

```text
-- resuming: 9 event(s) already in the journal
#10   1.2           ok               ask.done            
#11   1             main             workflow.done       
#12   1             main             run.done            Your refund is on its way.
-- done
"Your refund is on its way."
```

The engine walked the plan again, found the first nine events already in
the journal (including the answer), skipped the steps they cover, called no
model, and played what was left. Had the machine restarted in the meantime,
or the owner taken a week to answer, the result would be the same.
[Runs and journals](ch15-01-runs.md) covers resuming, and
[Serving](ch15-02-serving.md) the HTTP server that does all this for an
application.

### Reading the journal

The journal holds every event of the run, one JSON object a line. Here is
line 9, the owner's answer:

```text
{"ts":1798458907319,"plan":"962e1ea308fbcb1685ce80e3ac61e3418dafc5ee4b76edef44fd89d793e80270","addr":"1.2","path":"main/ok","kind":"ask.answered","k":"1.2|ask.answered|4279044388|0","data":{"id":"1.2","answer":"approve","value":null,"by":"owner","who":"Tiphaine"},"prev":"e29501576bcb9caaf7cada9a1dc8e38cc8c2c6297fe4a2945a3d477b81b5330e","h":"89b8ba3c2d7cf0a397dc1e0e16e9c71f458d8f38577e28272d3e107e0cff259b"}
```

The question at `1.2` was answered `approve`, by the role `owner`, by
Tiphaine, at the time in `ts`. A month from now, when someone asks who
approved the refund for order 7, this is the answer. And line 7 records
which branch was taken, and on what condition:

```text
{"ts":1798458907300,"plan":"962e1ea308fbcb1685ce80e3ac61e3418dafc5ee4b76edef44fd89d793e80270","addr":"1","path":"main","kind":"branch.taken","k":"1|branch.taken|1|0","data":{"seq":1,"def":3308599423,"taken":"then","condition":"kind == \"refund\""},"prev":"56a0c1807695d884b73e57cada3ea2a1ebfa894b6447fa0b9f56cabc3f309bcb","h":"2cde7c14586ceec8cbb055a9f42af82d0cdbeac653e8ee6f9d3f6d5c0f04c288"}
```

`leash audit` reads the whole journal against the plan:

```bash
leash audit desk runs/refund.jsonl
```

```text
3 of 3 planned step(s) played
no call to a tool that acts
chain: intact, 12 line(s) chained; head 42033208f1e89cbf614c2cdf0bd081fe6d4dda83c41ad35423b799b1bae12d55
head: the head the engine kept beside it (42033208f1e8) is its last line
```

Three steps were planned on the path the run took (the sort, the question,
the workflow around them), and three were played. Nothing was skipped. And
because each line carries the hash of the one before it, the journal cannot
be changed quietly. Copy it, change the name in line 9 from Tiphaine to
someone else, and audit the copy with `--verify`:

```bash
leash audit desk runs/edited.jsonl --verify
```

```text
3 of 3 planned step(s) played
no call to a tool that acts
chain: BROKEN at line 9 (event 9, ask.answered 1.2): its hash does not match what it says: the line was edited
  the 8 event(s) before it hold; nothing from it on can be trusted
head: none kept beside it (`.heads/`) and none given (`--head`): a journal cut short at its end cannot be told from one that ended there
```

The edited line is found and named, and `leash audit` exits with status 1.

## Summary

In a few dozen lines you have written a program that does what the
[Introduction](ch00-00-introduction.md) said Leash is for: a model does the
work inside each step, the program decides the order, the engine checks each
result against its type and its `ensure` lines, a person decides what costs
money, a failure ends with someone told, and the journal proves afterwards
what happened. You used:

- an `agent`, and a `task` whose result is a choice type
  ([Chapters 5](ch05-00-agents.md) and [6](ch06-00-tasks.md));
- an `if` that gives a value through `yield` ([Control flow](ch03-05-control-flow.md));
- a task in the short form, held by `ensure` ([`ensure`](ch06-02-ensure.md));
- an `ask` for an `Approval` ([Chapter 9](ch09-00-people.md));
- `on fail` with `retry`, `notify` and `abort` ([Chapter 10](ch10-00-failures.md));
- tests with scripted answers ([Chapter 14](ch14-00-testing.md));
- a journal, `leash answer`, and `leash audit` ([Chapter 15](ch15-00-running.md)).

The next chapter starts the language from its foundations:
[the concepts Leash shares with every programming language](ch03-00-common-concepts.md).
