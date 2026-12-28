# `on fail`

`on fail` is a task's failure policy: what happens once its attempts are
refused, or once its model or one of its tools fails. It is written as a list
of actions, in the order they are played, and it always ends with a person
hearing about it.

In this section we build one small workflow, a welcome note, and give it a
failure policy one action at a time. So that every attempt fails and we can
watch the policy at work without a model, the agent points at an address on
this machine where nothing listens. Every run shown below is a real run of
that program.

## What happens with no policy

Here is the workflow, with no `on fail` at all.

*Listing 10-1: a task with no failure policy (main.leash)*

```leash
use roles { owner }

agent clerk {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

main(name: Text = "Ana") {
  agent: clerk
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  return note
}
```

`leash run --view lines` prints one line per event of the run's journal. The
lines below are cut at the right edge; nothing else is changed.

```bash
$ leash run . --view lines
```

```text
#1    1             main             run.started         main by owner  plan 0b7c718484f0…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/cha
#6    1.1           draft            task.started        attempt 2  agent clerk
#7    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#8    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/cha
#9    1.1           draft            task.started        attempt 3  agent clerk
#10   1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#11   1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/cha
#12   1.1           draft            task.failed         unavailable: agent `clerk`: http://127.0.0.1:9/v1/cha
#13   1             main             workflow.failed     main/draft: agent `clerk`: http://127.0.0.1:9/v1/chat
#14   1             main             notify.sent         -> owner: `main` failed: main/draft: agent `clerk`: h
#15   1             main             run.failed          main/draft: agent `clerk`: http://127.0.0.1:9/v1/chat
```

This is the engine's own policy. The task had three attempts: the first, then
two retries. When the last was refused, the task failed, the workflow failed
with it, and the engine sent a message to the owner, who started the run
(`notify.sent` at line 14). Even a program that says nothing about failure
does not fail in silence.

The engine's policy is a sensible floor, not a plan. It does not know who
should hear about this particular note, what they should be told, or whether
a person could still save the run. That is what `on fail` is for.

## The form

*Listing 10-2: the form of `on fail`*

```leash,fragment
on fail {
  retry <N>
  escalate to <agent>
  notify <role> "<message>"
  ask <role> "<message>" { retry | provide | abort }
  abort
}
```

Each line is an action, and every action but one is optional:

- `retry <N>` gives the task `N` more attempts after the first. `retry` with
  no number is one more. `retry <N> in place` has them in the
  [same conversation](#retry-in-the-same-conversation-in-place).
- `escalate to <agent>` hands the task to another, usually larger, agent once
  these attempts are spent. Several may follow each other, each the next one
  up.
- `notify <role> "<message>"` tells the people of a role. There may be
  several.
- `ask <role> "<message>" { … }` puts the failure to a person, who chooses
  what happens: `retry` (one more attempt), `provide` (they write the result
  themselves) or `abort`.
- `abort` ends the task, failed.

The policy ends with one `ask` or one `abort`, never both. The actions are
played in the order shown, and must be written in that order: `retry`, then
any `escalate to`, then the `notify`s, then the `ask` or `abort`. The word
`then` may stand between two actions, for reading aloud; it changes nothing.
The two lines below are the same policy:

```leash,fragment
on fail { retry 2  notify owner "No note"  abort }
on fail { retry 2 then notify owner "No note" then abort }
```

## Retry, then tell someone

The first policy most tasks want is: try a couple more times, then tell the
person in charge, in words that make sense to them.

*Listing 10-3: retry twice, then tell the owner (main.leash)*

```leash
use roles { owner }

agent clerk {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

main(name: Text = "Ana") {
  agent: clerk
  on fail { retry 2  notify owner "The note for {name} failed"  abort }
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  return note
}
```

The `on fail` line is written in the workflow, before the task. A failure
policy written in a workflow holds for every task inside it. Run it:

```text
#1    1             main             run.started         main by owner  plan 1e5274bccc00…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conn
#6    1.1           draft            task.started        attempt 2  agent clerk
#7    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#8    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conn
#9    1.1           draft            task.started        attempt 3  agent clerk
#10   1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#11   1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conn
#12   1.1           draft            notify.sent         -> owner: The note for Ana failed
#13   1.1           draft            task.failed         unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conn
#14   1             main             workflow.failed     main/draft: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conne
#15   1             main             run.failed          main/draft: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conne
```

Three attempts again, but now the message is ours, sent at the task
(`1.1`), with the name filled in: `The note for Ana failed`. And because the
policy told someone, the engine does not send its own message on top.

A message reads like any text in Leash: `{name}` is the workflow's input.
A hook's message may name anything the workflow reads or produces: its
inputs, the context, any step's result. A name nothing bears is refused, with
the closest one:

*Listing 10-4: a message that names nothing (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail { retry 1 notify owner "The note for {nam} failed" abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:21: `notify owner`: its message reads `nam`, and nothing by that name exists here (did you mean `name`?): a hook of `main` reads its inputs and what its steps produce
```

A name that exists but has no value yet at the moment of the failure (the
result of a later step) is shown as `{?}`.

## Retry in the same conversation: `in place`

An attempt after a refusal is a new conversation. The agent is given the task and told what
was refused, but not what its tools answered: an agent that read six files to write a page
reads them again to correct one line of it. With `in place`, it goes on where it was:

*Listing 10-4b: a refused answer, mended where it was handed in (main.leash)*

```leash
use roles { owner }

agent clerk { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }

api house {
  url: "https://house.example"
  tool look(thing: Text) -> Text  reads get "/things/{thing}"  "Says where a thing of the house is."
}

main(thing: Text = "lamp") -> Text {
  agent: clerk
  on fail { retry 2 in place  notify owner "Nobody finds the {thing}"  abort }
  task find -> said: Text {
    goal:  "Tell a guest where the {thing} is"
    tools: [look]
    ensure said.words >= 4 else "a whole sentence"
  }
  return said
}

test "a word is refused, and mended where it was handed in" {
  run main() as owner
  tool look returns "attic"
  task find calls look(thing: "lamp") then returns "attic"
            then returns "The lamp is in the attic."
  expect result == "The lamp is in the attic."
  expect called look 1 time
}
```

`leash explain .` shows what the agent is sent. After its first answer:

```text
main/find  (agent clerk, attempt 2, turn 3)
  then, of what it handed in
    | `said` was refused: ensure failed: said.words >= 4 (said.words is 1): a whole sentence
    | Mend what you handed in: keep what is right in it, and put this right. What your tools answered still stands: call one again only for what you do not know yet. Then hand it in again, whole, with `submit`.
```

It is an attempt like another: it counts, it is on the journal, and it has its turns anew. What
changes is what the agent has in front of it. Which to take:

- **`in place`** when its tools are slow or cost money, or when the answer is long and little is wrong with it.
- **A new conversation** (`retry 2`, as before) when a first answer goes wrong from the start: a model
  that has its own bad answer in front of it tends to hold on to it. It is also the shorter one to read again.

The two go together: `retry 2 in place  escalate to senior` has the small model mend its work twice, and then gives
the larger one a clean start. `in place` is for an answer that was refused. A service that is down is not mended by
the agent, and `on fail transient { retry 3 in place }` is refused.

## No failure is silent

What if we only want retries?

*Listing 10-5: a policy that tells nobody (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail { retry 2 }
  return task "A note for {name}"
}
```

```text
main.leash:5:3: `on fail` must `notify` or `ask` someone: no failure is silent
```

This is the rule the chapter opened with. A plain `on fail` must contain a
`notify` or an `ask`. Retrying is not a plan for the case where retrying did
not work, and the person responsible should not learn about the failure from
a customer.

The order is checked as well. Writing the `notify` first reads naturally in
English ("tell the owner, then retry"), but it is not what happens, so it is
refused:

*Listing 10-6: actions out of order (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail { notify owner "x" retry 2 abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:3: `on fail` is played in this order: `retry`, then `escalate to`, then `notify`, then one `ask`, `skip` or `abort`: `retry` is out of place
```

## Asking a person

A notification reports a failure; an `ask` lets someone rescue the run.
Replace `notify` and `abort` with an `ask`:

*Listing 10-7: the owner decides (main.leash)*

```leash
use roles { owner }

agent clerk {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

main(name: Text = "Ana") {
  agent: clerk
  on fail {
    retry 1
    ask owner "The note for {name} is not getting there" { retry | provide | abort }
  }
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  return note
}
```

Between the braces after the message are the answers the person may give.
`retry` gives the task one more attempt, `provide` lets them write the
result, and `abort` fails the task. Run it, keeping the journal so that the
run can be answered and resumed:

```bash
$ leash run . --view lines --journal run.jsonl
```

```text
#1    1             main             run.started         main by owner  plan 36ccdb212dde…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conn
#6    1.1           draft            task.started        attempt 2  agent clerk
#7    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#8    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conn
#9    1.1           draft            ask.waiting         owner: The note for Ana is not getting there  [retry | provide | abort]
-- waiting for a human
   1.1  owner: The note for Ana is not getting there  [retry | provide | abort]
```

The run does not fail: it waits. Nothing is held in memory; the journal is
the run. `leash status` shows where it stands:

```bash
$ leash status run.jsonl .
```

```text
plan 36ccdb212dde   run: waiting   9 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 2 attempt(s) refused (2 unavailable), 0.0s busy
1              ● main  running
1.1              ⏸ draft  waiting
   1.1  owner: The note for Ana is not getting there  [retry | provide | abort]
```

The owner writes the note themselves, with `provide`, and the run is played
on from its journal:

```bash
$ leash answer run.jsonl 1.1 provide --as owner --value '"Welcome to the team, Ana."' --program .
recorded: owner answered `provide` to 1.1. Run again with the same journal to continue.
$ leash run . --view lines --journal run.jsonl
```

```text
-- resuming: 10 event(s) already in the journal
#11   1.1           draft            ensure.passed       note.contains(name)
#12   1.1           draft            task.done           by owner  Welcome to the team, Ana.
#13   1             main             workflow.done       
#14   1             main             run.done            Welcome to the team, Ana.
-- done
"Welcome to the team, Ana."
```

Look at line 11: what the person provided is held to the same `ensure` as a
model's answer. A person who provides a note that does not name Ana is
refused exactly as the model would be. Had the owner answered `abort` instead,
the run would have ended so:

```text
-- resuming: 10 event(s) already in the journal
#11   1.1           draft            task.failed         aborted by a human
#12   1             main             workflow.failed     main/draft: aborted by a human
#13   1             main             run.failed          main/draft: aborted by a human
-- failed: main/draft: aborted by a human
   at main.leash:15, in main/draft
```

The question waits as long as the person takes. [Roles and
`ask`](ch09-01-ask.md) explains how people answer questions, on the command
line, from the server, and with a timeout.

## Escalating to a larger agent

A small, cheap model handles most notes. When it cannot, a larger one may.
`escalate to` says so, and keeps the checks the same for both:

*Listing 10-8: a larger agent takes over (main.leash)*

```leash
use roles { owner }

agent clerk  { provider: local  model: hub::text::qwen_0_5b }
agent senior { provider: local  model: hub::text::qwen3_4b }

main(text: Text = "Leash runs agents and holds them to checks.") {
  agent: clerk
  on fail {
    retry 1
    escalate to senior
    notify owner "Neither model could summarise the text"
    abort
  }
  summary: Text = task sum {
    goal: "One sentence of at most twelve words that sums up: {text}"
    ensure summary.words <= 12 else "at most twelve words"
  }
  return summary
}

test "the larger model takes what the small one could not do" {
  run main() as owner
  task sum returns "Leash is a language in which agents are run, and every answer they give is held to checks before it counts."
    then returns "Leash is a language in which agents are run, and every answer they give is held to checks before it counts."
    then returns "Leash runs agents and checks their work."
  expect done
  expect result == "Leash runs agents and checks their work."
}
```

The policy is played in order. `clerk` has its two attempts (the first and
one retry). When both are refused, the task goes to `senior`, together with
everything that was refused so far, so the larger model knows what did not
work. `senior` has as many attempts as `clerk` had. Only when it has failed
too is the owner told. The test scripts the answers by attempt: two answers
that are too long, then a short one, which is the third attempt, the first
of `senior`.

```bash
$ leash test . --holes off
```

```text
ok    the larger model takes what the small one could not do  (20 events)
1 test(s), 0 failed
```

`escalate to` may give the agent its inputs, when it takes some
(`escalate to senior(company, "high")`), as [Agents and
models](ch05-01-declaring.md) shows. It names a declared agent:

*Listing 10-9: escalating to an agent that does not exist (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail { retry 1 escalate to senior notify owner "x" abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:21: `escalate to senior`: no agent of that name (there is: writer)
```

Two things never go up. A person's no to a call, and a gate that is shut,
end the task at once: another agent would not get past them either.

## Where a policy is written, and which one plays

`on fail` may be written in three places:

- in a **workflow**, as above: it holds for every task inside it, including
  the tasks of workflows it runs;
- in a **task**, between its braces: it holds for that task alone;
- in an **agent**: it holds for every task that agent does.

A task plays the nearest: its own `on fail`, else its agent's, else that of
the workflow around it, then the workflow around that one.

These three are for tasks. A `call` step, where the program calls a tool with
no agent, does not play them: it has a policy of its own, or none ([below](#a-call-that-fails)).
Nor does an `ask` that is rejected, or that nobody can answer: [`on error`](#hooks) hears of it.

*Listing 10-10: an agent's policy and a task's own (main.leash)*

```leash
use roles { owner }

agent clerk {
  provider: local
  model:    hub::text::qwen_0_5b
  on fail { retry 2  notify owner "The clerk could not finish a task"  abort }
}

main(name: Text = "Ana") {
  agent: clerk
  on fail { retry 1  notify owner "The welcome for {name} failed"  abort }

  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
    on fail { retry 3  ask owner "No note for {name} yet" { retry | provide | abort } }
  }
  subject: Text = task title {
    goal: "A subject line of at most six words for: {note}"
    ensure subject.words <= 6 else "six words at most"
  }
  return "{subject}: {note}"
}
```

`draft` has a policy of its own: four attempts, then the owner decides.
`title` has none, so it plays its agent's: three attempts, then the owner
hears that the clerk could not finish. The workflow's policy is not reached
by either task, since both find a nearer one; it would hold for a task done
by an agent with no `on fail`.

An agent cannot escalate to itself, and agents cannot hand a task round in a
ring, since the task would never end:

*Listing 10-11: an agent that escalates to itself (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b  on fail { retry 1 escalate to writer notify owner "x" abort } }
main(name: Text = "Ana") {
  agent: writer
  return task "A note for {name}"
}
```

```text
main.leash:2:7: agent `writer` escalates to itself: name the agent that takes what it could not do
```

## A `call` that fails

Without a policy, a `call` whose tool fails ends the workflow, once the engine's
own patience with a passing failure is spent: its `on error` plays, and whoever
began the run is told. To do better, write what happens after the call, between
braces:

*Listing 10-12: two calls, each with its own policy (main.leash)*

```leash
use roles { owner }

api shop {
  url: "https://shop.example/api"
  tool stock(item: Text) -> Int get "/stock/{item}" "How many are left."
  tool parcel(order: Text) -> Text post "/parcels" "Orders a parcel, and gives its number."
}

main(order: Text = "A-17", item: Text = "lamp") {
  call stock(item: item) -> left: Int? {
    on fail { retry 2  skip }
  }
  call parcel(order: order) -> number: Text {
    on fail transient { retry 5 backoff 2s }
    on fail           { notify owner "No parcel for {order}: {failure_reason}"  abort }
  }
  return "{order} is on its way ({number}); {left ?? 0} {item}s left"
}

test "the shop was down once, the stock all day" {
  run main() as owner
  tool stock fails "503 busy"
  tool parcel fails "503 busy" then returns "P-9"
  expect result == "A-17 is on its way (P-9); 0 lamps left"
  expect called stock then parcel
}
```

The stock is good to know and no more, so its policy ends with `skip`: after
three attempts the program goes on without it. (An attempt may be several requests: the
engine itself asks a busy service again, up to six times, before it calls that a
failure. `tries: 1` in the `api` makes each attempt [one
request](ch10-02-kinds.md#a-passing-outage-transient).) The step then gives `none`, which is
why its type is `Int?`; written `Int`, it is refused. The parcel is the point of
the program, so it is worth five more tries when the shop is down for a moment, and
the owner hears of it when nothing helps.

The parts are the ones a task has, plain or for a [kind of
failure](ch10-02-kinds.md): `retry`, `backoff` and `wait`, `notify`, then `abort` or
`skip`. There is no `escalate to` and no `ask`, since no agent makes the call: after
a `skip`, an `if left == none { ask owner … }` asks. `work(left).failed` says there why
it failed (`none` when it did not), and `work(left).attempts` how often it was tried.

**A `retry` of the program tries again whatever the failure was.** The engine's own
requests are for a service that is busy or down, and stop at an answer that would be the
same again (a `404`, a `422`). `on fail { retry 5 }` on the call makes it again after
those too. To be choosier, write the kinds: `on fail transient { retry 5 backoff 2s }`
beside a plain `on fail { retry 0 … }`.

**The policy is the call's, not that of its inputs.** They are worked out before anything is asked, and one that cannot be (`stock(item: items.at(7))` of a list
of three) ends the workflow, whatever the call says of failures: it is the program's own mistake. A [`try`](#several-steps-that-are-one-piece-of-work-try)
around the call catches that too.

The inputs of a call, and the goal of a task, may read `attempt`: 1 the first time, 2
the second. `call ask(at: if attempt > 1 { "spare" } else { "main" }) -> …` goes
elsewhere when the first place fails.

All the tries of a call carry one key, so a service that reads `Idempotency-Key`
does the thing once, and a limit of the policy counts one call. What is made again is
a tool that *failed*. A call the policy blocks, or one a person refused, would end the
same way a second time, and ends the workflow.

### The same for every call

A workflow that calls ten tools of a service that is down now and then need not say so
ten times. `calls { … }`, among the settings of the workflow, holds for every `call` in
it, inside its loops, its branches and its `undo`s too:

*Listing 10-13: one policy for all the calls (main.leash)*

```leash
use roles { owner }

api shop {
  url: "https://shop.example/api"
  tool stock(item: Text) -> Int get "/stock/{item}" "How many are left."
  tool parcel(order: Text) -> Text post "/parcels" "Orders a parcel, and gives its number."
  tool label(number: Text) -> Text get "/labels/{number}" "The label of a parcel."
}

main(order: Text = "A-17", item: Text = "lamp") {
  calls {
    within: 20s
    on fail transient { retry 5 backoff 2s up to 10s }
    on fail           { notify owner "{order} stands still: {failure_reason}"  abort }
  }
  call stock(item: item) -> left: Int? { on fail { skip } }
  call parcel(order: order) -> number: Text
  call label(number: number) -> label: Text
  return "{number}: {label}; {left ?? 0} left; asked {work(number).attempts} times"
}

test "the shop was down twice" {
  run main() as owner
  tool stock fails "503 busy"
  tool parcel fails "503 busy" then fails "503 busy" then returns "P-9"
  tool label returns "A-17 to Lyon"
  expect result == "P-9: A-17 to Lyon; 0 left; asked 3 times"
}

test "an order the shop does not know" {
  run main() as owner
  tool stock returns 3
  tool parcel fails "422 no such order"
  expect failed
  expect notified owner "A-17 stands still"
}
```

`stock` has an `on fail` of its own, which says how it ends and nothing of trying again: it has
the retries of `calls` first, and then goes on without. One that says its own (`on fail { retry 1
skip }`) has those alone. It says
nothing of time, so its `within` is the 20 seconds of the others. Those 20 seconds are for one try of the program's, all in all: the
engine asks a busy service again by itself within them ([`tries:`](ch08-01-declaring.md)). `skip` cannot stand in
`calls`: going on without an answer is for each call to say, since its type is
optional then.

Each wait of a `backoff` is twice the one before it. `by` says otherwise: `backoff 2s by 3 up to 1m`
waits 2s, 6s, 18s, 54s, then a minute each time, and `backoff 5s by 1` five seconds each time. `backoff 5s plus 5s` waits 5s, 10s,
15s: each five seconds longer. A pause may be worked out as the retry comes, from what the step can read: with
`base: Duration = 2s` among the workflow's inputs, `backoff base up to base * 10`.

An `on fail` on a workflow that has no task in it is played by nothing, and `leash
check` warns of it.

### A workflow that may fail

A workflow played with `run` takes the one around it down when it fails. Where its result
is only welcome, say `skip`, as for a `call`:

*Listing 10-13b: a summary that can do without the reviews (main.leash)*

```leash
use roles { owner }

agent writer { provider: anthropic  model: "claude-haiku-5-5" }

api shop {
  url: "https://shop.example"
  tool reviews(product: Text) -> Text get "/reviews/{product}" "What buyers say of a product."
}

workflow opinions(product: Text) -> Text {
  on fail { retry 1  notify owner "no opinions on {product}: {failure_reason}"  abort }
  call reviews(product: product) -> all: Text
  task sum_up -> said: Text {
    by:   writer
    goal: "In one sentence, what do buyers say?\n\n{all}"
    ensure said.words <= 30
  }
  return said
}

main(product: Text) -> Text {
  run opinions(product) -> said { on fail { skip } }
  return "{product}. {said ?? "No opinions yet."}"
}

test "the shop does not answer, and the page is made all the same" {
  run main(product: "Lamp") as owner
  tool reviews fails "HTTP 503 from shop.example"
  expect result == "Lamp. No opinions yet."
}
```

`said` is a `Text?`, and `work(said).failed` is why there is none. What `opinions` does when
it fails is its own to say: what its tasks try again, whom it tells, and what it takes back with
[`undo`](ch10-03-undo.md). The block may also say that the whole of it is played again: `run opinions(product) -> said
{ on fail transient { retry 2 backoff 10s }  on fail { skip } }`. A limit of the whole run (`limit money`) still ends the whole run.
For many at once, [`isolated as`](ch11-05-side-by-side.md) sets aside those that failed.

### Several steps that are one piece of work: `try`

Some steps make sense together only. A lamp is set aside, then paid for: when the
payment fails, the lamp must be let go, and trying again means setting one aside again.
A policy on each `call` cannot say that. `try` makes one piece of the steps between its
braces, and what follows says what is done when that piece fails:

*Listing 10-13c: reserved and paid, or neither (main.leash)*

```leash
use roles { owner, clerk }

api shop {
  url: "https://shop.example/api"
  tool reserve(sku: Text) -> Text  post "/reservations" "Sets one aside, and gives the number."
  tool release(id: Text)  -> Text  delete "/reservations/{id}" "Lets it go."
  tool pay(sku: Text, cents: Int) -> Text once post "/payments" "Pays, and gives the receipt."
}

main(sku: Text = "lamp", cents: Int = 4900) -> Text {
  receipt = try {
    call reserve(sku: sku) -> held: Text
    undo { call release(id: held) }
    call pay(sku: sku, cents: cents) -> paid: Text
    yield "{held}, {paid}"
  } on fail transient { retry 2 backoff 5s }
    on fail when failure_code == "card_declined" {
      notify clerk "{sku}: {failure_reason}"
      skip
    }

  if receipt == none { return "Not ordered: {work(receipt).failure?.code ?? "it failed"}" }
  return "Ordered: {receipt}"
}

test "the payment service was down once" {
  run main() as owner
  tool reserve returns "R-1" then returns "R-2"
  tool release returns "gone"
  tool pay fails "503 busy" then returns "P-9"
  expect result == "Ordered: R-2, P-9"
  expect called release(id: "R-1") 1 times
}

test "the card is refused" {
  run main() as owner
  tool reserve returns "R-1"
  tool release returns "gone"
  tool pay fails "402 \{\"error\": \{\"code\": \"card_declined\", \"message\": \"no funds\"\}\}"
  expect result == "Not ordered: card_declined"
  expect notified clerk "lamp: `call pay`: HTTP 402"
  expect called release 1 times
}
```

```bash
leash test .
```

```text
ok    the payment service was down once  (29 events)
ok    the card is refused  (21 events)
2 test(s), 0 failed
```

What happens in the first test, in order: `R-1` is reserved, the payment fails, `R-1` is released by its
[`undo`](ch10-03-undo.md), five seconds go by, `R-2` is reserved and paid. In the second, no section but the
one with the condition takes the failure: `R-1` is released, the clerk is told, and the run goes on without a receipt.

- **`yield`** gives what the `try` is worth. Because a section says `skip`, `receipt` is a `Text?`; with no `skip` it would be a `Text`.
  What is made inside, `held` and `paid`, is not read outside.
- **A step deals with its own failure first.** A `call` with an `on fail` in the `try` makes its own retries. What they do not mend fails the `try`.
- **The end** of the policy is `skip` or `abort`. With neither, the run fails with the reason, as it would have without the `try`.
- **No `ask`** and no `escalate`: they are a task's. Write `skip`, and [ask](ch09-01-ask.md) in an `if` after it.

**What a new try does not do twice.** A payment that failed may have gone through all the same: the answer was lost,
not the money. The next try sends it under the same `Idempotency-Key`, so a service that reads the key pays once. A tool that is
[`once`](ch08-01-declaring.md#done-once-across-attempts-and-across-runs) and was answered in an earlier try is not
called again: the try has the answer it gave, unless an `undo` right after the call put it right. What acts, is
not `once`, and has no `undo` is done anew by each try, and `leash check` says so:

```text
main.leash:8: warning: this `try` is played again when it fails (`retry`), and each try that comes to `call reserve` does it anew: `shop.reserve` acts. What puts it right stands right after it, `undo { ... }`; or write `once` in its contract, and a later try is given what it answered
```

There is no `catch` and no `finally`. What is done about a failure is a step after the `try`, which reads what failed;
what is done in both cases is a step after it too.

A second try plays every step anew, those that only write something down too: a `note jobs.taken += 1` in it counts twice, a `notify` tells twice.
Count after the `try`.

### So long, and no longer: `try within`

A `within:` on a [task or a `call`](ch10-02-kinds.md#a-step-that-takes-too-long-and-one-that-has-stopped) is about that step alone. `try within 2h { … }` gives a time to several
steps together, whatever they do or wait for: a call, a task, a loop, a question to a person.

*Listing 10-13f: a room is held for two hours (main.leash)*

```leash
use roles { owner, buyer }

api desk {
  url: "https://desk.example/api"
  tool hold(room: Text) -> Text  post "/holds" "Holds a room, and gives the number."
  tool free(id: Text)   -> Text  delete "/holds/{id}" "Lets it go."
}

main(room: Text = "12") -> Text {
  booked = try within 2h {
    call hold(room: room) -> held: Text
    undo { call free(id: held) }
    ask buyer -> nights: Int { label: "The room is held for you. How many nights?"  show: room }
    yield "{held}, {nights} night(s)"
  } on fail { notify owner "Room {room}: {failure_reason}"  skip }

  return booked ?? "no room"
}

test "answered in time" {
  run main() as owner
  tool hold returns "H-1"
  later 1h
  answer nights with provide 3 as buyer
  expect result == "H-1, 3 night(s)"
  expect !called free
}

test "nobody answers" {
  run main() as owner
  tool hold returns "H-1"
  tool free returns "gone"
  later 2h
  expect result == "no room"
  expect called free(id: "H-1") 1 times
  expect notified owner "it was not done within 2h"
}
```

```text
ok    answered in time  (15 events)
ok    nobody answers  (23 events)
2 test(s), 0 failed
```

When the two hours are over, the question is taken back from the buyer's list, the room is let go by its `undo`, and
the `try` has failed with *it was not done within 2h*, a `transient` failure. What comes after is the policy's, as for any other.

- The time goes on while the run is parked or the server is down: it is counted by the clock, not by work done. (`budget { time: 12h }` counts work.)
- With `retry`, each try has the whole time anew. Where one `try within` stands in another, the shorter of what is left holds.
- It is from 1 second to 10 years, and may be worked out: `try within hours * 1h { … }`.
- A call or a model that is at work when the time ends is given up; what a tool that acts was asked may have been done all the same.
  An `undo` below that call is not reached then: write it [ahead of the call](ch10-03-undo.md#when-the-answer-never-came).
- The `undo`s it did reach are let take their time, though its own is over.
- `run order(sku) -> got { within: 10m  on fail { skip } }` is the same for one workflow.
- **A whole workflow** that must be over in time has its steps between those braces: `try within 1d { … } on fail { abort }`.

### What failed, as a value

`work(receipt).failure` is a `Failure?`, none when all went well. It has what a program needs to choose
what comes next:

| Field | Holds |
|---|---|
| `kind` | the [kind](ch10-02-kinds.md), one of nine words: `"transient"`, `"auth"`, … |
| `reason` | what was said |
| `status` | the HTTP status, an `Int?` |
| `code` | the service's own word, a `Text?`: `card_declined`, read from the JSON it answered. For what the engine found itself, [its word](ch10-02-kinds.md#the-engines-own-codes): `timed_out` |
| `title` | what such a failure is called, the same each time, a `Text?`: the `title` of a [problem document](https://www.rfc-editor.org/rfc/rfc9457) |
| `tool`, `step` | the tool that failed and the name of the step, each a `Text?` |
| `path`, `at` | where it began, in the run (`main/order[1]/n`) and in the program (`main.leash:12`), each a `Text?` |

It is there for a `try`, a `run`, a `call` and a task that the run went on without. A loop gives one for each item it sets aside,
with `isolated as lost with failure`. And a program says its own, with `fail … as <kind> code "…" title "…"`, of which it may leave out any but the reason:

*Listing 10-13d: gone, or not looked at (main.leash)*

```leash
use roles { owner, clerk }

tools stock { tool left(sku: Text) -> Int reads "How many there are." }

workflow order(sku: Text) -> Text {
  call left(sku: sku) -> n: Int
  if n == 0 { fail "no {sku} left" as validation code "out_of_stock" }
  return "one {sku}"
}

main(skus: List<Text> = ["lamp", "rug"]) -> Text {
  done = for sku in skus isolated as lost with failure {
    run order(sku) -> got
    yield got
  }
  let gone = lost.filter((n, f) => (f.code ?? "") == "out_of_stock").map((n, f) => skus.at(n))
  let rest = lost.filter((n, f) => (f.code ?? "") != "out_of_stock").map((n, f) => "{f.tool ?? "a step"}: {f.reason}")
  if rest.len > 0 { notify owner "Not looked at: {rest.join(", ")}" }
  return "{done.join(", ")}; gone: {gone.join(", ")}"
}

test "one is gone" {
  run main() as owner
  tool left when sku == "lamp" returns 3
  tool left when sku == "rug" returns 0
  expect result == "one lamp; gone: rug"
}

test "one could not be looked at" {
  run main() as owner
  tool left when sku == "lamp" fails "503 busy"
  tool left when sku == "rug" returns 2
  expect result == "one rug; gone: "
  expect notified owner "stock.left"
}
```

The two failures are not the same news. A rug that is sold out is an answer; a stock service that is down is something the owner
has to know. The code tells them apart, where the words of a reason would change with the first edit.

To let a failure go on up as it was, fail with it: `fail work(got).failure ?? Failure { kind: "other", reason: "nobody said" }`.
Whoever runs this workflow reads the same kind, the same code and the same status.

### The same policy in several places: `failures`

`calls { … }` holds for the calls of one workflow. A policy that several workflows, agents or steps share has a name, at the top of a file:

*Listing 10-13e: one policy, used by name (main.leash)*

```leash
use roles { owner }

failures patient {
  on fail transient { retry 5 backoff 2s up to 1m jitter }
  on fail quota     { retry for 1h backoff 1m plus 1m }
  on fail           { notify owner "{failed_tool}: {failure_reason}"  abort }
}

api shop {
  url: "https://shop.example"
  tool stock(item: Text) -> Int get "/stock/{item}" "How many are left."
  tool parcel(order: Text) -> Text once post "/parcels" "Orders a parcel, and gives its number."
}

main(order: Text = "A-17", item: Text = "lamp") -> Text {
  call stock(item: item) -> left: Int? {
    on fail validation { skip }
    on fail as patient
  }
  call parcel(order: order) -> number: Text { on fail as patient }
  return "{number}; {left ?? 0} left"
}

test "down for a moment" {
  run main() as owner
  tool stock fails "503 busy" then returns 4
  tool parcel fails "429 slow down" then returns "P-9"
  expect result == "P-9; 4 left"
}

test "an item the shop does not know, and a parcel it will not take" {
  run main() as owner
  tool stock fails "422 no such item"
  tool parcel fails "422 no such order"
  expect failed
  expect notified owner "shop.parcel: HTTP 422"
}
```

`on fail as patient` stands wherever an `on fail` does, and means what the policy says as if it were written there. Beside it,
a step may say something of its own, written before: `stock` does without an item the shop does not know, and has the rest of `patient`.
Kept in a file of its own, `care/retry.leash`, and marked `public`, it is `on fail as care::retry::patient` in the other folders.

## What a retry must not do twice

An attempt that is refused may already have done something: sent a reply,
refunded an order, booked an entry. The next attempt is a new model turn
with the same task, and asks for the same tools. A tool marked `once` is
not sent again for a call an earlier attempt made and was answered by: the
agent is told it was done, and what it answered
([Done once](ch08-01-declaring.md#done-once-across-attempts-and-across-runs)).
A tool that acts and is not `once` is sent again.

`leash check` says where that can happen: for each task that can be tried
again (by its `on fail`, its agent's or a workflow's, by the engine's own
two retries when none says otherwise, or by a run resumed after a crash)
and is offered a tool that acts and is not `once`, it names the retry and
the line to write:

```text
main.leash:12: warning: task `reply` can be tried again: the `on fail` of workflow `care` (line 8) tries it again (`retry 2`). It is offered `care.send_reply`, which acts and is not `once`: a second attempt can do again what the first did. To do it once, write `once: [send_reply]` in tools `care`; `once by <input>` keeps it done across runs too
```

`retries idempotent only` in the policy turns each warning into an error,
and refuses a tool nothing describes as well: under it, every tool a task
that can be tried again is offered either only reads or is done once.

## Ending a workflow on purpose: `fail`

Sometimes the program itself knows that the work cannot go on. The `fail`
step stops the workflow there, failed, with a reason:

*Listing 10-14: `fail`, with the hooks that observe the end (main.leash)*

```leash
use roles { owner }

main(count: Int = 500) {
  on error    { notify owner "The batch of {count} was refused" }
  on finalize { log finished }
  if count > 100 { fail "{count} is too many for one batch" }
  return "ok: {count}"
}
```

This program has no agent, so it runs as it is:

```bash
$ leash run .
```

```text
#1    1             main             run.started         main by owner  plan 052934f7b9c2…
#2    1             main             workflow.started    
#3    1             main             branch.taken        count > 100  (then branch)
#4    1             main             workflow.failed     500 is too many for one batch
#5    1             main             notify.sent         -> owner: The batch of 500 was refused
#6    1             main             hook.fired          on finalize: log finished
#7    1             main             run.failed          500 is too many for one batch
-- failed: 500 is too many for one batch
   at main.leash:6, in main/fail
```

and with a small batch:

```bash
$ leash run . count=5
```

```text
#1    1             main             run.started         main by owner  plan 052934f7b9c2…
#2    1             main             workflow.started    
#3    1             main             branch.taken        count > 100  (else branch)
#4    1             main             workflow.done       
#5    1             main             hook.fired          on finalize: log finished
#6    1             main             run.done            ok: 5
-- done
"ok: 5"
```

`on error` played only when the workflow failed; `on finalize` played both
times. These are two of the *hooks*, which the rest of this section covers.

## Hooks

A hook is a block of actions attached to a moment of a workflow. Unlike
`on fail`, which decides what happens to a failing task, the other hooks only
observe: they tell people, write a line on the journal, or call your
application. They never change what the run does ([`around`](#steps-around-each-step-around), further down, holds steps that do). They hold for the workflows that this one runs too, and read the names of the workflow
they are written in: `{name}` in a hook of `main` is `main`'s, whatever is being played.

*Listing 10-15: the forms of the hooks*

```leash,fragment
before task      { <actions> }     // before each task inside the workflow
before workflow  { <actions> }     // before the workflow itself
after task       { <actions> }
after workflow   { <actions> }
on event <event> { <actions> }     // when the journal records that event
on error         { <actions> }     // the workflow ends failed
on finalize      { <actions> }     // the workflow ends: done, failed or stopped
on cancel        { <log | notify | call> }   // the run is told to stop
```

The actions a hook may hold are:

| Action | Meaning |
|---|---|
| `log <word>` | a line on the journal (`hook.fired`) |
| `notify <role> ["<message>"]` | tell the people of a role |
| `call <handler>` | send a POST to your application, through a declared `handlers` block |
| `emit <signal>(<value>)` | say a [signal](ch11-01-signals.md): who listens to it is begun. Not in `on cancel` nor `on fail` |

Here is the welcome note with every kind of hook:

*Listing 10-16: hooks around the welcome note (main.leash)*

```leash
use roles { owner }

agent clerk { provider: local  model: hub::text::qwen_0_5b }

handlers app {
  url: "https://my-app.example/hooks"
  use: [note_written, archive_run, release_seat]
}

main(name: Text = "Ana") {
  agent: clerk
  before task      { log audit }
  after workflow   { notify owner "The note for {name} is ready: {note}" }
  on event task.done { call note_written }
  on error    { notify owner "No note for {name}" }
  on finalize { call archive_run }
  on cancel   { log stopped  call release_seat }
  on fail {
    retry 1
    ask owner "The note for {name} is not getting there" { retry | provide | abort }
  }
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  return note
}

test "a note is written, and the application hears of it" {
  run main() as owner
  task draft returns "Welcome to the team, Ana."
  expect done
  expect called note_written
  expect called archive_run
  expect event notify.sent
}

test "the owner gives up on it" {
  run main() as owner
  task draft returns "Welcome!" then returns "Welcome!"
  answer draft with abort
  expect failed
}
```

```bash
$ leash test . --holes off
```

```text
ok    a note is written, and the application hears of it  (13 events)
ok    the owner gives up on it  (20 events)
2 test(s), 0 failed
```

Each hook has its own reason to exist:

- **`before` and `after`** frame each task, or the workflow, with a line or
  a message. `after workflow` here tells the owner the note is ready, and can
  quote it, since `note` has a value by then.
- **`on event`** listens to the journal's events by name: `task.done`,
  `task.attempt_failed`, `task.failed`, `ensure.failed`, `tool.called`,
  `tool.denied`, `gate.blocked`, `notify.sent` and the others the
  [Reference](appendix-01-reference.md#on-event) lists. An event name that
  does not exist is refused. It does not see the run begin or end: the next
  three hooks are for that.
- **`on error`** plays when the workflow ends failed. It observes the
  failure; it does not turn it into a success. `failure_reason` has the words of it.
- **`on finalize`** plays whenever the workflow ends, done, failed or
  stopped: the place to archive or release what the run held.
- **`on cancel`** plays when someone stops the run while this workflow is
  under way (`leash cancel`). It tidies up and tells, so it holds only `log`,
  `notify` and `call`. `on finalize` plays after it; `on error` does not,
  since a run that was stopped did not fail. A workflow that is given up while the run goes on (it
  lost a [`race`](ch11-05-side-by-side.md), one beside it failed, its time was over) plays its `on cancel` too.

`before`, `after`, `on event` and `on fail` hold for everything inside the
workflow, nested workflows included. `on error`, `on finalize` and `on cancel`
hold only for the workflow that declares them. None of them plays while the
run waits for a person or a time: the run has not ended.

`call note_written` sends a POST to the `handlers` block that declares the
name, with the hook, the step, the status, the reason, the output and the
visible values. From an `on event`, the body has the `event` too: its `kind`,
the `path` of its step, and in `data` what it says, such as the `value` just
written to a note. The visible values are those from before it, so what
an event brings is read there. The call is written on the journal first, so it
leaves at most once per run, however often the run is played. A handler that answers
with an error is an event of its own (`handler.failed`), not a failure of
the run. [Tools](ch08-01-declaring.md) shows how handlers are declared.

One channel for all that goes wrong in a program is a signal that each workflow says
when it fails, and one workflow that listens:

*Listing 10-16a: every failure on one channel (main.leash)*

```leash
use roles { owner, support }

type Trouble { order: Text, why: Text }
signal trouble: Trouble

workflow deliver(order: Text, street: Text) -> Text {
  on error { emit trouble(Trouble { order: order, why: failure_reason }) }
  if street == "" { fail "order {order} has no street" }
  return "sent to {street}"
}

workflow heard(t: Trouble) -> Text {
  on signal trouble as support
  notify support "{t.order}: {t.why}"
  return t.why
}

test "a failure is said on the channel" {
  run deliver(order: "o-7", street: "") as owner
  expect failed "has no street"
  expect emitted trouble(order: "o-7", why: "order o-7 has no street") 1 times
}
```

The signal is said once, and the run fails as it would have. Where the reason is a stranger's text (a tool that is
`untrusted` failed), it is untrusted in the signal too, and `heard` could not hand it to an agent that acts.

`gate` is also written among the hooks: it is a condition every matching tool
call must meet, and it is covered with the other checks on tools in
[Approvals and gates](ch09-02-approvals.md).

## Steps around each step: `around`

A hook tells of a step. Sometimes there is work to do before or after it: a line in the company's books for each reservation, a person's yes before anything goes out, a figure moved after each call.
Written by hand, that work stands at every place, and is forgotten at the next one. `around` says it once:

*Listing 10-16b: each reservation is in the books, before and after (main.leash)*

```leash
use roles { owner }

tools shop {
  url: "https://shop.example/mcp"
  tool stock(item: Text) -> Int reads "How many are left"
  tool reserve(item: Text, n: Int) -> Text once "Reserves, and gives the reference"
}
tools books {
  url: "https://books.example/mcp"
  tool enter(line: Text) -> Text once "Writes a line in the company's books"
}

around call when step.name == "shop.reserve" {
  run entered("asked for {step.name}: {step.given}")
  proceed
  run entered("done, {step.output}")
}

workflow entered(line: Text) -> Text {
  call enter(line: line) -> page: Text
  return page
}

main(item: Text = "lamp") -> Text {
  call stock(item: item) -> left: Int
  if left < 2 { return "too few" }
  call reserve(item: item, n: 2) -> reference: Text
  return reference
}

test "both ends of a reservation are in the books" {
  tool stock returns 5
  tool reserve returns "R-81"
  tool enter returns "page 3"
  run main() as owner
  expect result == "R-81"
  expect called enter(line: "asked for shop.reserve: {\"item\":\"lamp\",\"n\":2}")
  expect called enter(line: "done, R-81")
  expect called enter 2 times
}
```

```bash
$ leash test . --holes off
```

```text
ok    both ends of a reservation are in the books  (21 events)
1 test(s), 0 failed
```

After `around` stand the kinds of step it is for, several with commas (`around call, run`), or `step` for all. `proceed` is the step itself. What is written before it is played before,
and what is written after it, after. `when` picks among the steps, by what they are (`step.kind`, `step.name`), by what they are given (`step.given.n`), and by the workflow's own inputs.

The steps read four things of the one they stand around:

| | |
|---|---|
| `step.kind` | `call`, `run`, `task`, `ask`, `emit`, `let`, `if`… |
| `step.name` | the tool with its set (`shop.reserve`), or the name of the workflow, the task, the signal |
| `step.given` | what it was given, each input under its name: `step.given.sku`. Around steps whose inputs differ, it is read as a `Json`: `step.given.at("sku")?.text` |
| `step.output` | what it gave, after `proceed` |

This one stands at the top of the program, so it is around the calls of every workflow; `entered`, which it runs, is left out, or it would have no end. Written in a workflow, it is around
that workflow's own steps.

The plan shows what comes of it:

```bash
$ leash plan .
```

```text
plan 139ce623cbbf
1               main                       workflow  
1.1               left                     call      stock, by the engine itself
1                 if left < 2                
1.3               entered                  workflow (run)  
1.3.1               page                   call      enter, by the engine itself
1.2               reference                call      reserve, by the engine itself
1.4               entered                  workflow (run)  
1.4.1               page                   call      enter, by the engine itself
```

These are steps like the others. They are on the journal, a run stopped between two of them goes on with the next, and a text a stranger wrote is as untrusted in `step.given` as it was in the call.

What stands before `proceed` can keep the step from being played. Here nobody hears of an offer before the owner agrees:

*Listing 10-16c: a yes before each signal goes out (main.leash)*

```leash
use roles { owner }

signal offer: Text

workflow agreed(what: Text) -> Bool {
  ask owner -> yes: Bool { label: "May this go out?"  show: what }
  return yes
}

main(names: List<Text> = ["Ana", "Bo"]) -> Int {
  around emit {
    run agreed(what: "{step.name}: {step.given}") -> yes
    if !yes { fail "{step.name} was held back" }
    proceed
  }
  sent = for name in names {
    emit offer("A lamp for {name}")
    yield name
  }
  return sent.len
}

test "a no keeps it in" {
  answer yes with provide true
  answer yes with provide false
  run main() as owner
  expect failed "offer was held back"
  expect emitted offer("A lamp for Ana") 1 times
}
```

What a step is given is known in the run, and `when` may ask of it. Here a large order waits for a yes, and what was agreed is said after it:

*Listing 10-16d: a large order waits for a yes (main.leash)*

```leash
use roles { owner }

tools shop {
  url: "https://shop.example/mcp"
  tool reserve(item: Text, n: Int) -> Text once "Reserves, and gives the reference"
}

workflow agreed(what: Text) -> Text {
  ask owner -> word: Text { label: "This is a large order. Under which number is it agreed?"  show: what }
  return word
}

main(item: Text, n: Int, most: Int = 10) -> Text {
  around call when step.name == "shop.reserve" && step.given.n > most {
    run agreed(what: "{step.given.n} of {step.given.item}") -> number
    proceed
    say "agreed under {number}: {step.output}"
  }
  call reserve(item: item, n: n) -> reference: Text
  return reference
}

test "a large one is agreed first" {
  answer word with provide "A-7"
  tool reserve returns "R-81"
  run main(item: "lamp", n: 40) as owner
  expect said "agreed under A-7: R-81"
}

test "a small one goes out at once" {
  tool reserve returns "R-82"
  run main(item: "lamp", n: 2) as owner
  expect result == "R-82"
  expect !said "agreed"
}
```

What `when` reads of the step's kind and name is worked out as the program is read. So `step.given.n` is asked only of `shop.reserve`, and the calls of a tool with no `n` are none of its concern.

A `let`, an `if`, a `match` and a `fail` are steps too. `around fail { say "stopped: {step.given.reason}"  proceed }` says why a workflow gives up, at each place where it does.
`around let` reads the value in `step.output`, after `proceed`.

A task, a question or a loop is written in a workflow of its own, as `agreed` is, and the `around` runs that. If the step itself fails, what is after `proceed` is not played: that is for `on error`, or for
a `try` around it. Something that should never stop the work, such as a line sent to a dashboard, stands in a `try { … } on fail { skip }`.

An `around` is for the steps you write. What an agent calls in its turns is held by the policy and by `gate`, in [Approvals and gates](ch09-02-approvals.md).

## Summary of the rules

- A task with no `on fail` anywhere above it has three attempts, then the run
  fails and its starter is told.
- `on fail` lists `retry`, `escalate to`, `notify`, then one `ask` or
  `abort`, in that order, and must tell or ask someone.
- The nearest policy plays: the task's, its agent's, then the workflows'
  around it.
- What a person provides is held to the task's `ensure`s.
- A `call` has its policy between braces after it, and may end with `skip`.
- The other hooks observe and tell; they do not change the run.
- An `around` holds steps, played before and after each step of a kind, with `proceed` where the step itself stands.

The next section, [Kinds of failure](ch10-02-kinds.md), gives a policy one
section per kind of failure, so that an expired token and a passing outage
are not handled the same way.
