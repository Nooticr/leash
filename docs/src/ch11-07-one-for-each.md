# One run for each, and asking how it stands

A shop has one run for each account, a research desk one for each report. Two things follow.
There must never be two runs for one account. And while a run is busy, somebody asks:
what is the balance, how far is the report, please stop. This section is about both.

## The form

*Listing 11-45: what a workflow says of its runs, and what others ask of them*

```leash,fragment
one per <expression>                      // in the settings: one run at a time for each
shows <Type>                              // in the settings: what a run lets others see
show <value>                              // a step: what they see from now on

let <name> = <workflow>.status(<which>)   // how that run stands, at once
tell <workflow>(<which>) "text" -> heard  // says something to the agents at work in it
cancel <workflow>(<which>) "why" -> stopped
```

`<which>` is what the run is of, or, for a workflow that is not `one per` anything, the id that
`spawn` gave.

*Listing 11-46: an account, and somebody who asks about it (main.leash)*

```leash
use roles { owner, shop }

type Command { user: Text, amount: Int }
type State { balance: Int, doing: Text }

signal command: Command

workflow account(first: Command) -> Int {
  on signal command as shop
  one per first.user
  shows State
  notes { balance: Int = 0 }

  show State { balance: balance, doing: "moving {first.amount}" }
  wait 1m                                 // the bank takes its time
  note balance += first.amount
  show State { balance: balance, doing: "nothing" }
  return balance
}

workflow ask_account(user: Text) -> Text {
  let a = account.status(user)
  return match a.state {
    "none" => "{user} has no account"
    _ => "{user} has {a.shown?.balance ?? 0}: {a.shown?.doing ?? "just begun"}"
  }
}

test "a balance is told while money moves" {
  given account("ana") running shows State { balance: 40, doing: "moving 5" }
  run ask_account(user: "ana") as owner
  expect result == "ana has 40: moving 5"
}

test "nobody by that name" {
  run ask_account(user: "bo") as owner
  expect result == "bo has no account"
}

test "each account has its own balance" {
  run account(first: Command { user: "ana", amount: 30 }) as shop
  given balance = 12
  expect result == 42
}
```

```text
ok    a balance is told while money moves  (5 events)
ok    nobody by that name  (5 events)
ok    each account has its own balance  (9 events)
3 test(s), 0 failed
```

`one per first.user` makes the run one of Ana's, or of Bo's. `notes` are kept for each of them too: the
balance of `account` is the balance of that account.

## Two commands for one account

Send two commands for Ana and one for Bo, one right after the other:

```bash
$ leash emit . command --as shop --value '{"user":"ana","amount":30}'
$ leash emit . command --as shop --value '{"user":"ana","amount":12}'
$ leash emit . command --as shop --value '{"user":"bo","amount":5}'
```

```text
began account as shop: runs/sig-command-716f6704ddb68e23-account.jsonl
account: run sig-command-716f6704ddb68e23-account lives for it, and hears it: none is begun
began account as shop: runs/sig-command-c6b3c94a64ce5cb0-account.jsonl
```

Ana's second command began no run, because one lives. Nobody waits for the bank to be asked how things
stand:

```bash
$ leash run . ask_account user=ana --as owner --quiet
ana has 0: moving 30
```

A minute later the first run is over, and the command it had not taken has begun the next:

```bash
$ leash runs
```

```text
run                                              began (UTC)       workflow        state    cost
runs/sig-command-f125eb269ff72d8b-account.jsonl  2026-12-23 11:21  account("ana")  running  -     {"balance":30,"doing":"moving 12"}
runs/sig-command-c6b3c94a64ce5cb0-account.jsonl  2026-12-23 11:20  account("bo")   done     -     5
runs/sig-command-716f6704ddb68e23-account.jsonl  2026-12-23 11:20  account("ana")  done     -     30
```

So for each account the commands are done one at a time and in the order they came, while different
accounts go on side by side. Nothing had to be written for that: no queue, no lock.

A run that lives long hears its commands itself. The account of [the section
before](ch11-06-long-lives.md) waits with `wait for signal command where c.user == user`: with `on signal
command as shop` and `one per user` in its settings, the first command begins it, it takes the ones that
follow, and there is never a second one.

Whatever asks for a run while one lives is told which: `spawn` gives its id, `POST /runs` answers
with it (`"lives": true`), and `leash run` stops:

```text
-- failed: `account` has one run at a time for each `first.user`, and run `sig-command-716f6704ddb68e23-account` lives for this one
```

**What such a `spawn` or request was given is not kept.** The run that lives has inputs of its own and never reads
these. A message, an order, a command: whatever has to be done even if a run lives is sent as a signal
(`emit command(...)`), which waits its turn.

A run lives until it is done, has failed or was cancelled. One that waits for a month lives.

An application that knows its customer and not the run's id says which run by what it is of, in every
route of `leash serve` that takes an id:

```bash
curl -g 'localhost:7700/runs/account("ana")?as=owner'
curl -g -X POST 'localhost:7700/runs/account("ana")/answers' \
  -d '{"ask": "1.4", "answer": "provide", "value": 12, "as": "owner"}'
```

It is the run that lives for Ana, or, where none does, the last that did.

## What `status` gives

`account.status(user)` reads the journal of the run, not the run. It is answered in a moment, and what it
gave is on record: played again, the run that asked reads the same.

| Field | What it holds |
|---|---|
| `state` | `"none"`, `"starting"`, `"running"`, `"waiting"`, `"paused"`, `"held"`, `"done"`, `"failed"` or `"cancelled"` |
| `alive` | whether it goes on |
| `run` | its id |
| `shown` | what it last showed, if the workflow `shows` something |
| `result` | what it gave, once it is done |
| `error` | why it failed, or was cancelled |
| `asks` | the questions it waits for a person to answer |
| `began`, `ended` | the moments, in UTC |

`shown`, `result` and `error` may be missing, so `a.shown?.balance ?? 0`. A `match` on `a.state` is held to
every state or a `_`, so that a new one cannot be forgotten.

What a run shows is also in `leash status`, `leash runs`, `GET /runs/{id}` and on the page of
[`leash serve --view`](ch15-02-serving.md). Each says which one it is too: `account("ana")` in the lists, and `of` in the JSON.

## Hurry it, or stop it

A run that `spawn`ed another holds its id. Here a desk gives a writer ten minutes, then asks for less, then
gives up:

*Listing 11-47: a desk that does not wait for ever (main.leash)*

```leash
use roles { owner }

agent writer { provider: anthropic, model: "claude-haiku-5-5" }

workflow report(topic: Text) -> Text {
  agent: writer
  on fail { notify owner "The report was not written." }
  task write -> text: Text {
    goal: "Write one page about {topic}."
    ensure text.words > 100
  }
  return text
}

workflow desk(topic: Text) -> Text {
  spawn report(topic: topic) -> id
  wait 10m
  let first = report.status(id)
  if !first.alive { return first.result ?? "nothing came of it" }

  tell report(id) "Half a page is enough" -> heard
  wait 10m
  cancel report(id) "it took too long" -> stopped
  if stopped { return "stopped" }
  let last = report.status(id)
  return last.result ?? "nothing came of it"
}

test "one that is quick is left alone" {
  given report("r1") done after 5m returns "All about tides."
  run desk(topic: "tides") as owner
  expect result == "All about tides."
  expect !told report("r1")
}

test "one that takes long is hurried, and is done in time" {
  given report("r1") done after 15m returns "Tides, briefly."
  run desk(topic: "tides") as owner
  expect told report("r1") "Half a page"
  expect !cancelled report("r1")
  expect result == "Tides, briefly."
}

test "and one that does not end is stopped" {
  given report("r1") running
  run desk(topic: "tides") as owner
  expect cancelled report("r1") "too long"
  expect result == "stopped"
}
```

```text
ok    one that is quick is left alone  (9 events)
ok    one that takes long is hurried, and is done in time  (15 events)
ok    and one that does not end is stopped  (14 events)
3 test(s), 0 failed
```

- `tell` is read by the agent at its next turn, in the middle of its task. It is the program's
  [`leash tell`](ch15-01-runs.md). `heard` is `false` when no agent was at work; without `-> heard`, a word
  that nobody hears fails the step, so that it is not lost in silence.
- `cancel` stops the run and plays its [`undo`s](ch10-03-undo.md). `stopped` is `false` when there was
  nothing left to stop.
- To put a new run in the place of one that lives, cancel it and spawn: `cancel account(user) "newer" -> _`, then `spawn
  account(user) -> id`. The new one waits until the old one has wound up, a minute at most.
- `report.status(id)` with the id that `spawn` gave is that very run, also once another has taken its place.
- To go on the moment it ends, rather than after ten minutes: [`wait until !report.status(id).alive timeout 10m -> over`](ch11-02-waiting.md#waiting-for-another-run).

Where it is not one run but all of them, `cancel every` needs no id:

*Listing 11-47a: an office that closes (main.leash)*

```leash
use roles { owner, clerk }

workflow claim(id: Text) -> Text {
  ask clerk -> fine: Bool { label: "Is it in order?"  show: id }
  return "{id}: {fine}"
}

workflow close_office(why: Text) -> Text {
  cancel every claim why -> stopped
  return "{stopped} claim(s) stopped"
}

test "each claim that goes on is stopped" {
  given claim("c-1") waiting
  given claim("c-2") running
  given claim("c-3") done returns "c-3: true"
  run close_office(why: "the river is in the cellar") as owner
  expect result == "2 claim(s) stopped"
  expect cancelled claim("c-1") "river"
  expect !cancelled claim("c-3")
}
```

It stops each run of that workflow that has not ended, as `cancel` does, and gives how many there were. Those are the runs of this
program, and of this tenant. From outside, `leash cancel . --workflow claim --as owner` does the same.

A run is told to stop, and is over a moment later, once it has let go of what it held. Until then its `status` says what it said before.

Where the other workflow is `one per` nothing, a test does not know the id that `spawn` gave: `expect cancelled report "too long"` is any run of it.

The tests say how the other run goes, and play nothing of it: `given report("r1") done after 15m returns
"..."` runs for a quarter of an hour of the test's time, then has given that. Each `spawn report` takes the next
`given report(...)`, in the order they are written. A second one with the same words in the brackets is the run that is begun once the
first is over, or was cancelled. For a workflow that is `one per` something, what stands in
the brackets is what it is of: `given account("ana") running shows State { ... }`.

## What is refused

A run asks as its role, and is held to the `access` of the other workflow, before anything runs:

*Listing 11-48: a guest who closes accounts (main.leash)*

```leash,fails
use roles { owner, guest }

workflow account(user: Text) -> Text {
  access { run: [owner]  decide: [owner] }
  one per user
  wait 1h
  return user
}

workflow close(user: Text) -> Bool {
  access { run: [guest] }
  cancel account(user) -> stopped
  return stopped
}
```

```text
main.leash:12:3: `cancel account`: only owner may stop it, but this workflow can be started by guest
      12 |   cancel account(user) -> stopped
         |   ^^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Those who may start or decide a run may cancel it; `tell` is for those who decide; `status` for those who
may [`watch`](ch09-01-ask.md) it. Text that came from outside is refused in a `tell`: its agents take it for the program's
own word. (A goal may hold it, where it is marked as what somebody else wrote.)

## Summary

- `one per x` keeps one run at a time for each `x`, with notes of its own. A **signal** that comes meanwhile is heard by it, or
  begins the next run after it, in order. A `spawn` or a request that comes meanwhile is told which run lives, and its
  inputs go nowhere: what must not be lost comes by a signal. `one per "drive"`, a fixed text, keeps one of the workflow.
- It holds for runs: a workflow that is `one per` something is begun by a signal, a request or `spawn`. The compiler refuses to
  play it inside another with `run`, or as an agent's tool, where it would be no run of its own. For a part of a run, hold a
  [lock](ch12-04-locks.md).
- `show` says what others see of a run; `w.status(x)` reads it at once, however busy the run is.
- `tell w(x) "..."` speaks to its agents and `cancel w(x)` stops it. Both say whether somebody was there. `cancel every w` stops them all.
- `leash notes main.leash 'account("ana")'` reads the notes of one.

The last section of this chapter is about [the work that people do](ch11-08-people.md).
