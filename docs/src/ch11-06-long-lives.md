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

*Listing 11-40: the form of `begin again`*

```leash,fragment
begin again(<input>: <value>, ...)
```

It is the last step of a workflow, or of a branch, as `return` is. An input that is not
named keeps the value this run has.

*Listing 11-41: an account, one run after the other (main.leash)*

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

A signal can begin the first run, or an application, with an id of its own. What must not
happen is two runs for one account. Over HTTP, `POST /runs` with a `key` (`"key": "ana"`) begins one run
however often it is asked. In the program, a workflow that answers "somebody new" can keep
a [shared note](ch12-03-notes.md) of who has an account, under a
[lock](ch12-04-locks.md) for each, and `spawn account(user: who) -> id` when there is none.

A workflow that begins again is a run of its own. `run account(...)`, which waits for a
result, is refused, and the compiler says to `spawn` it.

## Every night, for each customer

The same shape is a schedule that a person makes while the program runs, at an hour of
their own, where a `schedule` line is written in the program and is the same for
everybody:

*Listing 11-42: a reminder at the hour somebody chose (main.leash)*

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

## What is refused

*Listing 11-43: beginning again from inside a loop (main.leash)*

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

The next chapter, [What outlives a run](ch12-00-outlive.md), turns to what a program
keeps from one run to the next: what it remembers of each customer, the
knowledge it answers from, and the work it carries over.
