# Roles and `ask`

This section brings a person into a workflow: declaring who exists, saying
who may do what, asking a question and waiting for the answer, for as long
as it takes. The running example is a welcome note for a new colleague,
which the owner approves before it is sent.

## Roles: `use roles`

A **role** is a kind of person the program knows: `owner`, `admin`,
`clerk`. The file names roles and no person, so the program does not change when a
person does. Where one person is meant, whoever has the case, a question is for the name the
run holds: [Work given to people](ch11-08-people.md) is about that.

```leash,fragment
use roles { <role>, ... }
```

`use roles` is written once, at the top level of a file. A role that is not
declared is refused wherever it is named, which catches a misspelt role
before a question goes to nobody:

*Listing 9-1: a question to a role that is not declared*

```leash,fails
use roles { owner }

main {
  ask manager -> ok: Approval { label: "Go?" }
}
```

```text
main.leash:4:7: role `manager` is not declared (`use roles { ... }`)
       4 |   ask manager -> ok: Approval { label: "Go?" }
         |       ^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

## Who may do what: `access`

A workflow says which roles may start it, follow it, and answer its
questions:

```leash,fragment
access {
  run:    [<role>, ...]
  watch:  [<role>, ...]
  decide: [<role>, ...]
}
```

- `run`: who may start the workflow. `leash run` starts as the first role
  that may run it, unless `--as ROLE` says who. With no `access`, that is
  the first role of `use roles { ... }`, as written.
- `watch`: who may follow it (its status, its feed on the server).
- `decide`: who answers what a policy or a failure asks where neither names a role
  (`autonomy: ask`), who is told when something is notified, and who may speak to its agents. An
  `ask` step names the role it asks itself, which need not be one of these.

A nested workflow may narrow its parent's access, never widen it, and a
workflow that runs another cannot be started by a role the other does not
allow.

## A question: `ask`

Listing 9-2 writes a welcome note and asks the owner before it goes out. It
calls no model, so it runs as it is:

*Listing 9-2: a note the owner approves (main.leash)*

```leash
use roles { owner, clerk }

main(name: Text = "Ana") -> Text {
  access { run: [owner, clerk]  decide: [owner] }
  let note = "Welcome, {name}. We are glad you are here."
  ask owner -> ok: Approval {
    label: "Send this welcome note?"
    show:  note
  }
  say "sending: {note}"
  return note
}
```

The form of the step:

```leash,fragment
ask <role> -> <name>: <type> {
  label: "<the question>"
  [show: <value>]
  [draft: <value>]
  [timeout <duration> then <notify <role> "<message>" | abort>]
  [teaches: <task>]
}
```

- `ask owner` puts the question to the role `owner`.
- `-> ok: Approval` names the answer and gives its type. An `Approval` is a
  yes or a no.
- `label` is the question. It is fixed text, the same for every run, so
  that a person (and a dashboard) can tell questions apart.
- `show` is the value the person decides on: here, the note itself.
- `draft`, `timeout` and `teaches` are below.

A value written into the label is refused, with the place values go:

*Listing 9-3: a value in a label*

```leash,fails
use roles { owner }
main(name: Text = "Ana") {
  ask owner -> ok: Approval { label: "Send to {name}?" }
}
```

```text
main.leash:3:3: a label is plain text, the same in every run: it cannot hold `{...}`. What differs goes in `show:` (or in the `goal` of a task)
       3 |   ask owner -> ok: Approval { label: "Send to {name}?" }
         |   ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

### What happens when the run reaches the question

The run stops there and is **parked**: the question and everything before it
are on the journal, and nothing is held in memory. `--journal` keeps the
journal in a file, so the run can be answered and taken up again later:

```bash
leash run . --as clerk --journal run.jsonl --view lines
```

```text
#1    1             main             run.started         main by clerk  plan a558993db709…
#2    1             main             workflow.started    
#3    1.1           ok               ask.waiting         owner: Send this welcome note?  [approve | reject]
-- waiting for a human
   1.1  owner: Send this welcome note?  [approve | reject]
```

`leash run` ends here, with the exit code 2, *waiting for a human*. No
process is left behind. `1.1` is the question's place in the plan, and the
id it is answered by. `leash status` shows where the run stands:

```bash
leash status run.jsonl
```

```text
plan a558993db709   run: waiting   3 event(s)
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
1.1              ⏸ ok  waiting
   1.1  owner: Send this welcome note?  [approve | reject]
```

### Answering: `leash answer`

`leash answer` records a person's answer in the journal. It is held to the
workflow's `access`: the clerk who started the run may not decide it.

```bash
leash answer run.jsonl 1.1 approve --as clerk
leash answer run.jsonl 1.1 approve --as owner
```

```text
role `clerk` may not decide this: it is for owner
recorded: owner answered `approve` to 1.1. Run again with the same journal to continue.
```

The run is taken up from its journal, where it stopped. What came before the
question is read back, not done again:

```bash
leash run . --journal run.jsonl --view lines
```

```text
-- resuming: 4 event(s) already in the journal
#5    1.1           ok               ask.done            
#6    1.2           say              said                sending: Welcome, Ana. We are glad you are here.
#7    1             main             workflow.done       
#8    1             main             run.done            Welcome, Ana. We are glad you are here.
-- done
"Welcome, Ana. We are glad you are here."
```

The form of the command:

```leash,fragment
leash answer <RUN.jsonl> <ask-id> <approve|reject|retry|provide|abort>
             --as <ROLE> [--who <NAME>] [--value <JSON>] [--reason <TEXT>] [--always] [--when <COND>]
```

`--who` names the person, for a policy that must tell two people of one role
apart ([Approvals and gates](ch09-02-approvals.md)); `--always` and
`--when` are for [autonomy rules](ch09-03-autonomy.md). On the server,
`POST /runs/{id}/answers` does the same, and `leash serve` takes the run up
by itself once it is answered. In a terminal, `leash run` without `--view
lines` draws the run as a tree and lets you answer its questions right
there.

A `reject` ends the step failed, and with it the run: nothing after the
question is played. An `on fail` is for the work of agents and does not take a
person's no for a failure of theirs. Who is to hear of it is told by a hook,
`on error { notify owner "{failure_reason}" }`
([Hooks](ch10-01-on-fail.md#hooks)), and a run that goes on without the answer asks for one that may be missing, below, or
asks in a workflow of its own: `run review(id) -> ok { on fail { skip } }`. `--reason "too early"` says why, and is in the journal and in the
failure.

## Questions with other answers

An `Approval` is one kind of answer. Any type can be one: the person then
*provides* a value, which is held to the type as a model's answer is.
Listing 9-4 asks the owner how the note should sound before writing it:

*Listing 9-4: a question whose answer is a record (main.leash)*

```leash
use roles { owner, clerk }

type Tone = "warm" | "formal"
type Changes { tone: Tone, add: Text? }

main(name: Text = "Ana") -> Text {
  access { run: [owner, clerk]  decide: [owner] }
  ask owner -> wanted: Changes {
    label: "How should the welcome note sound?"
    show:  name
  }
  let opening = if wanted.tone == "warm" { "Welcome, {name}!" } else { "Dear {name}, welcome." }
  let note = "{opening} {wanted.add ?? ""}".trim
  ask owner -> ok: Approval { label: "Send this welcome note?"  show: note }
  return note
}
```

The question now offers `provide`, and the answer is given as JSON with
`--value`. A value that is not a `Changes` is refused, and the question
stays open:

```bash
leash run . --as clerk --journal run.jsonl --quiet yes
leash answer run.jsonl 1.1 provide --as owner --value '{"tone": "loud"}'
leash run . --journal run.jsonl --view lines
```

```text
-- waiting for a human
   1.1  owner: How should the welcome note sound?  [provide | reject]
recorded: owner answered `provide` to 1.1. Run again with the same journal to continue.
-- resuming: 4 event(s) already in the journal
#5    1.1           wanted           output.rejected     Changes.tone: expected a Tone, one of "warm", "formal", got loud
#6    1.1           wanted           ask.waiting         owner: How should the welcome note sound?  [provide]
-- waiting for a human
   1.1  owner: How should the welcome note sound?  [provide | reject]
```

In a second run, the owner gives a right value, the run goes on to the
second question, and there the owner says no. The run fails at that
question:

```bash
leash run . --as clerk --journal run.jsonl --quiet yes
leash answer run.jsonl 1.1 provide --as owner --value '{"tone": "formal", "add": "Your desk is on the second floor."}'
leash run . --journal run.jsonl --view lines
leash answer run.jsonl 1.2 reject --as owner
leash run . --journal run.jsonl --view lines
```

```text
-- waiting for a human
   1.1  owner: How should the welcome note sound?  [provide | reject]
recorded: owner answered `provide` to 1.1. Run again with the same journal to continue.
-- resuming: 4 event(s) already in the journal
#5    1.1           wanted           ask.done            
#6    1.2           ok               ask.waiting         owner: Send this welcome note?  [approve | reject]
-- waiting for a human
   1.2  owner: Send this welcome note?  [approve | reject]
recorded: owner answered `reject` to 1.2. Run again with the same journal to continue.
-- resuming: 7 event(s) already in the journal
#8    1.2           ok               ask.rejected        rejected by owner
#9    1             main             workflow.failed     main/ok: rejected by owner
#10   1             main             run.failed          main/ok: rejected by owner
-- failed: main/ok: rejected by owner
   at main.leash:14, in main/ok
```

A question whose answer is a choice type (`ask owner -> kind: Kind { ... }`)
is how a person sorts what a model could not. With `teaches: <task>`, what
the person says is also kept as an example for that task to learn from
([Best of N, lessons and learning](ch06-04-learning.md)).

### What an answer must be

A type says a number; `ensure` says which:

*Listing 9-4b: nights that are free (main.leash)*

```leash
use roles { customer }

main(left: Int = 6) -> Text {
  access { run: [customer]  decide: [customer] }
  ask customer -> nights: Int {
    label: "How many nights?"
    ensure nights >= 1 && nights <= left else "Between 1 and {left}: that is what is free"
  }
  ask customer -> phone: Text? { label: "A number to reach you?" }
  return "{nights} night(s), {phone ?? "no number"}"
}

test "nine nights are not free, and no number is given" {
  run main() as customer
  answer nights with provide 9
  answer nights with provide 3
  answer phone with reject
  expect result == "3 night(s), no number"
}
```

The words after `else` are shown with the question. An answer that does not hold is asked
for again, with those words. A question that gives a `T?` may be declined: it is `none`, and
the run goes on.

### An answer that starts from what is there: `draft`

Often the answer is there already, but for one thing: a letter an agent wrote, a customer's
record with an old number. `draft` is what the answer starts as. The person changes what is
wrong in it, and what they leave out stays as it was:

*Listing 9-4c: a letter that is right but for the copies (main.leash)*

```leash
use roles { clerk }

type Letter { to: Text, body: Text, copies: Int, note: Text? }

main(to: Text = "Ana") -> Letter {
  ask clerk -> sent: Letter {
    label: "Is the letter right?"
    draft: Letter { to: to, body: "Thank you for your order.", copies: 1, note: "by hand" }
    ensure sent.copies >= 1 else "at least one copy"
  }
  return sent
}

test "two copies, and nothing else is another" {
  run main() as clerk
  answer sent with provide { copies: 2 }
  expect result.copies == 2
  expect result.body == "Thank you for your order."
}

test "it is right as it is" {
  run main() as clerk
  answer sent with provide
  expect result.copies == 1
}

test "the note is taken out" {
  run main() as clerk
  answer sent with provide { note: none }
  expect result.note == none
}
```

On the command line, `--value` says what is another, and with no `--value` the draft is the answer:

```bash
leash run . --as clerk --journal run.jsonl --quiet yes
leash answer run.jsonl 1.1 provide --as clerk --value '{"copys": 2}'
leash answer run.jsonl 1.1 provide --as clerk --value '{"copies": 2}'
```

```text
-- waiting for a human
   1.1  clerk: Is the letter right?  [provide | reject]
`copys` is no field of the answer, which has to, body, copies, note
recorded: clerk answered `provide` to 1.1. Run again with the same journal to continue.
```

On a page, the boxes are filled in with it; at a terminal, Enter alone takes it. Over HTTP it is the `value` of [the answer](ch15-02-serving.md#answering), with
only what is another in it, or no `value` at all.

- It is of the type that is asked for. A record is corrected field by field, and so is a record inside it: `{"address": {"zip": "2"}}` leaves
  the street. A list, a map, a text or a number is the draft's or a new one, whole. A field that may be none is taken out with `none` (`null` over HTTP).
- Half an answer that was kept (`leash answer run.jsonl 1.1 draft '{…}'`) is read the same way: a name that is no field is refused, and a second half answer takes
  the place of the first.
- An answer that its `ensure` does not hold for is asked for again, and starts from what the person had written.
- Where it may be `none` (`draft: before`, of a `Customer?`), nothing is filled in when it is.
- What nobody corrected is nobody's new words. A draft made of untrusted text gives an untrusted answer; with `show`, what the
  person types is their own.
- An `Approval` has no draft: it is a yes or a no to what `show` shows. Nor has a file, which is sent and not written.

`show` beside it is for something else that helps, the order the letter is about. With a memory, `draft` is
[how a person corrects what is kept](ch12-01-memory.md#a-person-corrects-what-is-kept).

## When nobody answers: `timeout`

A question can wait for ever, and sometimes should. Often it should not
wait silently. `timeout` says what happens once a time has passed with no
answer:

*Listing 9-5: a question that tells an admin when it waits too long
(main.leash)*

```leash
use roles { owner, admin }

main(name: Text = "Ana") -> Text {
  access { decide: [owner] }
  let note = "Welcome, {name}."
  ask owner -> ok: Approval {
    label: "Send this welcome note?"
    show:  note
    timeout 48h then notify admin "A welcome note for {name} is still unanswered"
  }
  return note
}

test "the owner answers late; the admin is told in between" {
  run main() as owner
  later 49h
  answer ok with approve
  expect done
  expect event notify.sent
}

test "nobody answers" {
  run main() as owner
  later 49h
  expect waiting
}
```

- `timeout 48h then notify admin "..."`: after 48 hours, the admins are told
  once, and the question stays open.
- `timeout 2d then abort`: after two days the run stops, failed.
- `timeout 2d then skip`: after two days the run goes on without an answer. The question has to give a `T?`, which is then `none`, and
  nobody can answer it any more. `timeout 2d then notify admin "..." skip` tells somebody first.

A duration is a number and a unit: `30s`, `10m`, `48h`, `3d`. In a test,
`later 49h` moves the run's clock on, as if the time had passed, and
`answer ok with approve` answers the question named `ok`:

```bash
leash test .
```

```text
ok    the owner answers late; the admin is told in between  (9 events)
ok    nobody answers  (5 events)
2 test(s), 0 failed
```

## Telling someone: `notify`

`notify <role> "<message>"` tells the people of a role, and does not wait
for them. The message may read any value of the workflow. It is a step, and
also an *action*, written where something happens: after a `timeout ... then`,
in an `on fail`, or in a hook such as `after workflow { notify owner
"Finished" }`:

*Listing 9-6: telling the owner, and going on*

```leash
use roles { owner }

main(order: Text = "A-17") {
  notify owner "Order {order} is on its way"
  return order
}

test "the owner is told" {
  run main() as owner
  expect notified owner "A-17 is on its way"
  expect result == "A-17"
}
```

`say` is for whoever follows the run, `notify` for the people of a role, and
`ask` waits for their answer.
A notification is an event of the run, `notify.sent`, on the journal and on
the server's feed, where the application that serves the people of a role
picks it up.

The most common `notify` is in an `on fail`. Leash refuses an `on fail` that
tells nobody: every failure ends with a person told or asked.
[`examples/welcome`](https://github.com/nooticr/leash/blob/main/examples/welcome/main.leash)
does the second, with a model writing the note:

```leash,fragment
workflow welcome(name: Text, company: Text) -> Text {
  agent: writer
  on fail {
    retry 2
    ask owner "The note is not getting there" { retry | provide | abort }
  }

  note: Text = task draft {
    goal: "A two-sentence welcome note for {name}, who just joined {company}"
    ensure note.contains(name)   else "the note names the person"
    ensure note.words >= 8       else "two sentences, not a name"
    ensure note.words <= 40      else "at most forty words"
  }

  ask owner -> ok: Approval { label: "Send this note?" show: note }

  ensure note.exists
  return note
}
```

When the task has failed three times, the owner is asked, and the answer
is one of three: `retry` (one more attempt), `provide` (the person writes
the note, held to the same `ensure`s) or `abort`. [`on fail`](ch10-01-on-fail.md)
covers it in full.

## A task, or every task of a workflow, held: `autonomy`

`ask` puts one question at one place. `autonomy` is a setting. On a task it
holds that task; on a workflow, each of its tasks:

```leash,fragment
autonomy: auto | notify | ask
```

| Value | Meaning |
|---|---|
| `auto` | runs and goes on |
| `notify` | runs, goes on, and tells those who decide |
| `ask` | waits for a person's approval before running |

It speaks of the work of agents. A `call` the program makes itself is no task,
and goes out as it is written, `autonomy: ask` or not: `leash check` warns of
one that acts and that nobody was asked about. To hold it, put an `ask` before
it, or say `approve tool_call shop.refund by clerk` in the policy
([Approvals](ch09-02-approvals.md)).

`notify` and `ask` need someone to tell or ask, so the compiler refuses them
with no `decide` role in force:

*Listing 9-7: `autonomy: ask` with nobody to ask*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  autonomy: ask
  return task "One welcome sentence to {name}"
}
```

```text
main.leash:3:1: `main` asks or notifies but no `access { decide: [...] }` says whom
       3 | main(name: Text = "Ana") {
         | ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Adding `access { decide: [owner] }` fixes it. A nested workflow's autonomy
cannot be looser than its parent's.

## Waiting for days

Because a waiting run is a journal and not a process, a question may wait
as long as the people need. The same is true of `wait`, which parks a run
for a time. [`examples/desk`](https://github.com/nooticr/leash/blob/main/examples/desk/main.leash)
answers a morning's mail, has the owner approve each reply, and then gives
the customers three days to write back:

```leash,fragment
let sent = for t in tickets parallel 4 isolated as lost {
  task draft -> reply: Text { ... }
  ask owner -> ok: Approval { label: "Send this reply?"  show: reply  timeout 48h then notify owner "{t.id} is still unanswered" }
  yield t.id
}

wait 3d
say "{sent.len} repl(ies) sent three days ago; {lost.len} left for a person"
```

Each question waits for the owner, with a reminder after two days. The
`wait 3d` that follows parks the run: the moment it ends is written to the
journal, the run says `waiting`, and nothing sleeps. `leash serve` takes each
waiting run up when its moment has
come; `leash run --journal` does it by hand; a restart of the machine
changes nothing. Its tests, run on a copy:

```bash
leash test desk
```

```text
ok    every reply is sent when each is good and approved; the run parks for three days  (20 events)
ok    an email whose reply the checks keep refusing is left for a person, and the other is answered  (35 events)
ok    a refusal by the owner fails that email only  (26 events)
3 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/draft[]
      `reply` would pass as its input `t.text` given back (Where is my order 1042? I ordered on the 5th.); an answer beside the point (I'm sorry, I can't help with that.)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

The first test answers both questions and ends `expect waiting`: the run is
parked on its `wait 3d`. The others say `later 3d` and end `done`.
[Waiting](ch11-02-waiting.md) covers `wait` and its relatives.

The Reference lists [ask](appendix-01-reference.md#ask),
[access](appendix-01-reference.md#access),
[autonomy](appendix-01-reference.md#autonomy) and
[use roles](appendix-01-reference.md#use-roles-and-use-context).

The next section, [Approvals and gates](ch09-02-approvals.md), moves the
person from one step of one workflow to every call of a tool.
