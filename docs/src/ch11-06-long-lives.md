# A run that lives for years

Most runs end. Some stand for something that does not: the account of a customer, a
machine that reports, a subscription that is renewed each month. One run for each of them is a
natural way to write it. The run holds what is known, waits for the next thing that
concerns it, and changes what it knows. Two commands for one account are never played
at the same time, because one run takes them one after the other.

There is a catch. A run is played from its journal, so everything it ever did is read each
time it wakes. After a year of commands that is a long read. `begin again` ends the run
and begins another of the same workflow in its place, which is given what must go on and
nothing else.

## The form

*Listing 11-41: the form of `begin again`*

```leash,fragment
begin again(<input>: <value>, ...)
```

It is the last step of a workflow, or of a branch, as `return` is. An input that is not
named keeps the value this run has.

*Listing 11-42: an account, one run after the other (main.leash)*

```leash
use roles { owner }

type Command { user: Text, points: Int, close: Bool }

signal command: Command

workflow account(user: Text, points: Int = 0, rounds: Int = 500) -> Int {
  lived = repeat until closed || round == rounds {
    let before = previous(now) ?? points
    wait for signal command where c.user == user timeout 90d -> c
    let now = before + (c?.points ?? 0)
    let closed = c?.close ?? false
    say "{user} has {now} points"
    yield (now, closed)
  }
  let (now, closed) = lived
  if closed { return now }
  begin again(points: now)
}

test "points add up until the account is closed" {
  run account(user: "ana") as owner
  signal command(Command { user: "ana", points: 30, close: false })
  signal command(Command { user: "bo", points: 5, close: false })
  signal command(Command { user: "ana", points: 12, close: true })
  expect result == 42
}

test "a run hands over what it knows" {
  run account(user: "ana", rounds: 1) as owner
  signal command(Command { user: "ana", points: 30, close: false })
  expect done
  expect begun account(points: 30)
}
```

Each round waits for one command, and `previous(now)` is what the round before left. After
500 rounds the run has read enough: it begins again with the points it has. `rounds` is an
input so that a test, or the demonstration below, can ask for a shorter life.

### Begin again by how much there is to read

Rounds are not all alike: one waits for a command, another works for an hour with ten agents.
`let read = events()` says how many events the run has on its record so far, which is what it
reads each time it wakes:

```leash,fragment
lived = repeat until closed || full || round == 10000 {
  …
  let read = events()
  let full = read > 5000
  yield (now, closed)
}
```

It is read once and written down, so a run played again turns at the same place. On the
machine this was measured on, a run of 5,000 events was read in 0.2 seconds and one of
20,000 in 1.3. It is what the events hold that counts: a run that keeps a long history in
each `yield` is slow far sooner, so hand over at 1,000 or 2,000 events there.

## One goes, another comes

With `rounds=2`, a run takes two commands and hands over:

```bash
$ leash run . account user=ana rounds=2 --as owner --journal runs/ana.jsonl
$ leash emit . command --as owner --value '{"user":"ana","points":30,"close":false}'
$ leash emit . command --as owner --value '{"user":"ana","points":12,"close":false}'
$ leash runs
```

```text
run                               began (UTC)       workflow  state    cost
runs/1a2a207958e-2369-0-r2.jsonl  2026-12-23 08:32  account   waiting  -     for the signal command, until 2027-03-23 08:32 UTC
runs/ana.jsonl                    2026-12-23 08:32  account   done     -     goes on as 1a2a207958e-2369-0-r2

2 run(s): 1 waiting, 1 done
```

The first run is done and says which one goes on. The third command wakes the second run,
which nobody had to be told about:

```bash
$ leash emit . command --as owner --value '{"user":"ana","points":5,"close":true}'
woke the run waiting for it: runs/1a2a207958e-2369-0-r2.jsonl
```

It ends with `47`: the 42 it was given, and 5.

**No command falls between the two.** A signal that arrives while one run ends and the
other begins is the second one's; one that the first had taken is not taken again. A machine
that dies in the middle of the hand-over begins the same second run, once.

`leash cancel` and `leash tell` on a run that has gone on say which run to speak to
instead.

## Beginning the first

A signal can begin the first run, or a `spawn`, or an application over HTTP. What must not
happen is two runs for one account. `one per user`, in the settings of the workflow, sees to
that: while a run lives for Ana, whatever would begin another gets that one. [The next
section](ch11-07-one-for-each.md) is about it, and about asking a run how it stands.

A workflow that begins again is a run of its own. `run account(...)`, which waits for a
result, is refused, and the compiler says to `spawn` it.

## Every night, for each customer

The same shape is a schedule that a person makes while the program runs, at an hour of
their own, where a `schedule` line is written in the program and is the same for
everybody:

*Listing 11-43: a reminder at the hour somebody chose (main.leash)*

```leash
use roles { owner }

workflow remind(who: Text, day: Text, at: Text, text: Text) -> Text {
  wait until "{day}T{at}:00Z"
  say "To {who}: {text}"
  begin again(day: day.add_days(1))
}

test "today at eight, then tomorrow" {
  run remind(who: "Ana", day: "2027-01-10", at: "08:00", text: "Water the plants") as owner
  clock "2027-01-10T06:00:00Z"
  later 2h
  expect said "To Ana: Water the plants"
  expect begun remind(day: "2027-01-11")
}
```

```text
ok    today at eight, then tomorrow  (8 events)
1 test(s), 0 failed
```

`leash cancel` ends it, and beginning it with another hour makes another one.

"Eight o'clock" there is eight in UTC. For an hour where the person lives, ask the clock
of that place: `m.next_at("02:00", "Europe/Paris")` is the next moment, after `m`, at which
a clock in Paris says two in the morning, in winter and in summer
([Moments](std/time.md#moments)). Below, an agent goes over what it knows of each person
once a night, at the hour that person chose, and `one per` keeps it to one run for each:

*Listing 11-43a: every night, at an hour each person can change (main.leash)*

```leash
use roles { owner, app }

agent keeper { provider: anthropic, model: "claude-haiku-5-5" }

type Plan { user: Text, zone: Text, hour: Text }

signal plan: Plan

session chat by user { window 50 turns  keep 30d }

type Portrait { user: Text, about: Text untrusted }

memory portrait: Portrait by user { keep 365d  erase on request }

workflow nightly(plan: Plan) -> Text {
  on signal plan as app
  one per plan.user
  agent: keeper

  let begun = now()
  next = race {
    wait until begun.next_at(plan.hour, plan.zone)
    yield plan
  } or {
    wait for signal plan where p.user == plan.user -> p
    yield p
  }
  if next != plan { begin again(plan: next) }   // another hour, or another zone

  task reflect -> known: Text? {
    goal:      "Write again what we know of this person. Until now: {portrait.about}. Lately: {chat}"
    reads:     [portrait(plan.user), chat(plan.user)]
    remembers: portrait(plan.user) { about: known ?? portrait.about }
    ensure (known ?? "").words <= 300
    on fail { notify owner "The night of {plan.user} was missed"  skip }
  }
  begin again(plan: plan)
}

test "at two in the morning, where Ana is" {
  given chat("ana") = [ChatTurn { user: "I moved to Lisbon", assistant: "Good luck there!" }]
  task reflect returns "Lives in Lisbon."
  run nightly(plan: Plan { user: "ana", zone: "Europe/Paris", hour: "02:00" }) as app
  clock "2027-01-10T20:00:00Z"
  later 5h                                       // 01:00 in UTC is 02:00 in Paris
  expect portrait.first.about == "Lives in Lisbon."
  expect begun nightly(plan: Plan { user: "ana", zone: "Europe/Paris", hour: "02:00" })
}

test "she chooses another hour, and nothing is written twice" {
  run nightly(plan: Plan { user: "ana", zone: "Europe/Paris", hour: "02:00" }) as app
  clock "2027-01-10T20:00:00Z"
  signal plan(Plan { user: "ana", zone: "Europe/Lisbon", hour: "03:00" })
  expect portrait.len == 0
  expect begun nightly(plan: Plan { user: "ana", zone: "Europe/Lisbon", hour: "03:00" })
}
```

```text
ok    at two in the morning, where Ana is  (19 events)
ok    she chooses another hour, and nothing is written twice  (12 events)
2 test(s), 0 failed
```

The run sleeps until the hour or until Ana sends another plan, whichever comes first (the way that listens has no
`timeout`: one of two days would end the sleep of a plan that comes once a month). A
new plan begins the run again with it, so the change counts from tonight. A night that
fails is skipped, the owner is told, and the next one is still on.

An hour is not the only rhythm somebody may want: every two hours, the first of the month, the weekdays at noon. A
[`schedule`](ch11-03-watchers.md#starting-on-the-clock-schedule) says such a thing with a cron, and it is written in the program. Where each person has their own, it is
a text like another: `rhythm.is_cron` says whether it is one, and `m.next_cron(rhythm, zone)` is the next moment that it lets through:

*Listing 11-43c: at a rhythm each person writes (main.leash)*

```leash
use roles { owner, app }

type Rhythm { user: Text, cron: Text, zone: Text }

signal rhythm: Rhythm

workflow remind(rhythm: Rhythm) -> Text {
  require rhythm.cron.is_cron else "`{rhythm.cron}` is no cron: five fields, as in 0 9 * * mon-fri"
  on signal rhythm as app
  one per rhythm.user
  let begun = now()
  wait until begun.next_cron(rhythm.cron, rhythm.zone)
  notify owner "It is time, {rhythm.user}"
  begin again(rhythm: rhythm)
}

test "on the first of the month, at nine in Paris" {
  run remind(rhythm: Rhythm { user: "ana", cron: "0 9 1 * *", zone: "Europe/Paris" }) as app
  clock "2027-01-10T20:00:00Z"
  later 22d
  expect notified owner "It is time, ana"
}

test "words are no rhythm" {
  run remind(rhythm: Rhythm { user: "ana", cron: "every month", zone: "Europe/Paris" }) as app
  expect refused "is no cron"
}
```

```text
ok    on the first of the month, at nine in Paris  (9 events)
ok    words are no rhythm  (0 events)
2 test(s), 0 failed
```

## Work that takes time, while it listens

A run plays its rounds one after the other. If a round spends ten minutes checking a
payment, the next payment waits ten minutes. So the round does not check: it begins a run for the
check, which says what it found with a signal, and goes back to listening.

*Listing 11-43b: payments judged side by side, for thirty days (main.leash)*

```leash
use roles { owner }

type Payment { user: Text, id: Text, cents: Int }
type Verdict { user: Text, id: Text, cents: Int, ok: Bool }
enum News { Asked(what: Payment)  Judged(what: Verdict)  Closing }

signal asked: Payment
signal judged: Verdict

api risk {
  url: RISK_URL
  tool score(id: Text) -> Int get "/score/{id}" "How risky a payment is, from 0 to 100."
}

// The slow part: a run of its own for each payment, which says what it found.
workflow judge_one(of: Payment) -> Bool {
  call score(id: of.id) -> risk: Int
  let ok = risk < 50
  emit judged(Verdict { user: of.user, id: of.id, cents: of.cents, ok: ok })
  return ok
}

// The account: it takes the next payment while the last one is being judged,
// and closes after thirty days whatever comes.
workflow account(user: Text, spent: Int = 0) -> Int {
  let opened = now()
  let closes = opened.add_hours(30 * 24)
  total = repeat until news == Closing || round == 500 {
    let before = previous(now_spent) ?? spent
    news = race {
      wait for signal asked where p.user == user -> p
      yield Asked(p)
    } or {
      wait for signal judged where v.user == user -> v
      yield Judged(v)
    } or {
      wait until closes
      yield Closing
    }
    match news {
      Asked(p) => { spawn judge_one(of: p) -> judging }
      _ => {}
    }
    let now_spent = before + match news { Judged(v) if v.ok => v.cents  _ => 0 }
    yield now_spent
  }
  return total
}

test "a second payment is taken while the first is judged" {
  run account(user: "ana") as owner
  signal asked(Payment { user: "ana", id: "p1", cents: 500 })
  signal asked(Payment { user: "ana", id: "p2", cents: 700 })
  expect waiting
  expect begun judge_one 2 times

  run judge_one(of: Payment { user: "ana", id: "p2", cents: 700 }) as owner
  tool score returns 12
  expect event signal.received 1 times

  run judge_one(of: Payment { user: "ana", id: "p1", cents: 500 }) as owner
  tool score returns 80
  expect emitted judged(ok: false)
}

test "an account closes after thirty days" {
  run account(user: "ana", spent: 700) as owner
  signal judged(Verdict { user: "ana", id: "p3", cents: 100, ok: true })
  later 30d
  expect result == 800
}
```

```text
ok    a second payment is taken while the first is judged  (40 events)
ok    an account closes after thirty days  (21 events)
2 test(s), 0 failed
```

- **Only the account changes the total.** The checks run side by side, as many as there are
  payments, and what each found comes back as one more piece of news, taken in turn. No lock is
  needed.
- **An end for the whole of it.** `closes` is worked out once, as the run begins, and `wait until
  closes` is a way of every round's race: whatever comes, and however often, the run ends that day.
  Hand it on with `begin again(...)` if the run begins again.
- **In the test**, the account goes on [beside the runs begun after
  it](ch14-01-tests.md#two-workflows-that-speak-to-each-other): it hears each verdict as it comes.

## What is refused

*Listing 11-44: beginning again from inside a loop (main.leash)*

```leash,fails
use roles { owner }
workflow count(days: Int = 0) -> Int {
  for d in [1, 2, 3] {
    wait 1d
    begin again(days: days + d)
  }
  return days
}
```

```text
main.leash:5:5: `begin again` inside a loop: `yield` the value and `break`, then begin again after the loop, with what it gave
       5 |     begin again(days: days + d)
         |     ^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A program that begins again and again without waiting for anything would go round for ever.
Runs that end within a second of beginning are counted, and after as many as the policy's
`limit rounds` allows (1 000 when it says nothing) the last one fails and says so.

## Summary

- `begin again(input: value)` ends a run and begins a fresh one of the same workflow, with what
  it is given and an empty journal.
- Signals that nobody took go on with it, and none is taken twice.
- `leash runs` and `leash status` say which run goes on; `expect begun w(input: value)` tests what
  was handed over.

The next section, [One run for each, and asking how it stands](ch11-07-one-for-each.md), keeps
two runs from serving one customer, and lets others ask how the one there is stands.
