# Work given to people

An `ask` puts a question to a role: any clerk may answer it. An office is stricter, and busier.
The one who files an expense is not the one who checks it. Whoever began a case goes on with it. A clerk
takes a question in hand, so that no other works on it too, and passes it on when they go home. And each
of them wants one list: what waits for me? This section is about all of that.

## Who a question is for

```leash,fragment
ask <role>(<person>, ...) -> <name>: <Type> { ... }                  // one of these people of the role
ask <role>(not <person>, not starter, ...) -> <name>: <Type> { ... } // anyone of the role but these
```

A person is a text, their name, or a list of names; it may be worked out by the run: `case.handler`, `team.on_duty`.
`starter` is whoever began the run. The role itself, given as the name, is anyone of that role, and so
is `none`: an input `handler: Text = "clerk"` leaves the choice to whoever begins the run.

Who answered is read with `work`, as [what a task did](ch05-03-variants.md#what-the-one-before-did-worktask) is: `work(filed).who`, `.role`, `.at`,
`.reason` (what they said with a no) and `.asked`, how often the question was put.

*Listing 11-49: two clerks look at an expense, and neither is who spent it (main.leash)*

```leash
use roles { clerk, manager }

type Expense { id: Text, by: Text, cents: Int, what: Text }

api bank {
  url: "https://bank.example"
  tool pay(id: Text, cents: Int) -> Text once post "/payments" "Pays an expense back."
}

workflow expense(e: Expense, handler: Text = "clerk") -> Text {
  access { run: [clerk, manager] }
  ask clerk(handler, not e.by) -> filed: Approval {
    label: "Does the receipt match?"
    show: e
    timeout 2d then abort
  }
  let first = work(filed)
  ask clerk(not first.who, not e.by) -> second: Approval {
    label: "A second look: pay it?"
    show: e
    else manager after 1d
  }
  call pay(id: e.id, cents: e.cents) -> receipt: Text
  return "{receipt}: filed by {first.who}, checked by {work(second).who}"
}

test "two clerks, and neither is who spent it" {
  run expense(e: Expense { id: "E-1", by: "cy", cents: 4500, what: "train" }) as clerk who cy
  answer filed with approve as clerk who ana
  answer second with approve as clerk who bo
  tool pay returns "paid E-1"
  expect result == "paid E-1: filed by ana, checked by bo"
}

test "the first of them is not asked twice" {
  run expense(e: Expense { id: "E-1", by: "cy", cents: 4500, what: "train" }) as clerk who cy
  answer filed with approve as clerk who ana
  later 1d
  answer second with approve as manager who mo
  tool pay returns "paid E-1"
  expect result == "paid E-1: filed by ana, checked by mo"
}

test "one of them has it in hand" {
  run expense(e: Expense { id: "E-1", by: "cy", cents: 4500, what: "train" }) as clerk who cy
  answer filed with claim as clerk who ana
  answer filed with note "asked cy for the ticket" as clerk who ana
  answer filed with pass "bo" as clerk who ana
  answer filed with approve as clerk who ana refused "bo has this question in hand"
  answer filed with approve as clerk who bo
  expect waiting
}
```

```text
ok    two clerks, and neither is who spent it  (13 events)
ok    the first of them is not asked twice  (14 events)
ok    one of them has it in hand  (9 events)
3 test(s), 0 failed
```

`not first.who` is written as it is meant: not the person who answered `filed`, whatever the role they come back in.
`else manager after 1d` asks the managers too once a day has passed. Names are of the role asked first, so any manager
may then answer; whoever a `not` rules out stays ruled out.

A name is what the application, the token or `--who` says. Two things follow. Names are the same however
their letters are cased (`Ana`, `ana`). And where a question leaves somebody out, an answer that gives no name is
refused: it might be them. The same holds for `not starter` and `quorum` in a [policy](ch09-02-approvals.md).

What a stranger wrote does not choose who decides. An input marked `untrusted` in those brackets is refused:

```leash,fails
use roles { clerk, visitor }

workflow claim(handler: Text untrusted) -> Text {
  ask clerk(handler) -> ok: Approval { label: "Pay it?"  timeout 2d then abort }
  return "paid"
}
```

```text
main.leash:4:3: `ask clerk(handler)`: who is asked is named by untrusted text (the input `handler` of `claim`, marked untrusted), and text someone outside the program wrote must not choose who decides: pick the name among the program's own, or say why it is safe with `.vouch("...")`
       4 |   ask clerk(handler) -> ok: Approval { label: "Pay it?"  timeout 2d then abort }
         |   ^^^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

## In whose hands it is

A question that is open may be taken in hand. Nobody else answers it then.

```bash
$ leash answer runs/expense-20261224-190137.jsonl 1.1 claim --as clerk --who ana
ana has 1.1 in hand
$ leash answer runs/expense-20261224-190137.jsonl 1.1 approve --as clerk --who bo
ana has this question in hand: it is theirs to answer, to pass on (`pass`) or to give back (`release`)
$ leash answer runs/expense-20261224-190137.jsonl 1.1 note "asked cy for the ticket" --as clerk --who ana
noted on 1.1
```

| | What it does | Who |
|---|---|---|
| `claim` | takes it in hand | anyone it is for, while nobody has it |
| `pass NAME` | puts it in the hands of another, whom it must be for | who has it |
| `release` | gives it back to all it is for | who has it, or another it is for: somebody falls ill |
| `note "..."` | writes a line on it, for whoever comes next | anyone it is for |

None of them ends the question, and its `timeout` and `else` go on as before. Each is on record with its hour and its
person. Over HTTP they are answers too: `POST /runs/{id}/answers` with `{"ask": "1.1", "answer": "claim", "as": "clerk",
"who": "ana"}`, and `to` or `note` beside it. In a test they stand where an answer does, as in the third test above; `refused` at the end of a line says
that the person is not let.

## What waits for me

```bash
$ leash worklist . --as clerk --who ana
Does the receipt match?  (clerk, not cy)
    runs/expense-20261224-190137.jsonl 1.1 since 2026-12-24 19:01:37Z, in the hands of ana
    ana: asked cy for the ticket
$ leash worklist . --as clerk --who bo
nothing waits
```

It goes through every run of the folder, and through the queues that people work. `GET /worklist?as=clerk&who=ana`
gives the same to an application, as `{"questions": [...], "items": [...]}`. What is in somebody's hands is on their list
and on no other; without `--who`, it is all that waits for the role.

## A queue that people work

A question holds up a run. Work that is not a step of one run, a door to mend, a customer to call back, is an item of a
[queue](ch12-03-notes.md#carried-work-queue). Say whom the queue is for, and people work it as agents do.

*Listing 11-50: clerks mend what the shops report (main.leash)*

```leash
use roles { shop, clerk, manager }

type Fix { store: Text, problem: Text }
type Proof { photo: Text, minutes: Int }

queue fixes: Fix by store for clerk, manager at most 2 taken evidence Proof

signal overdue: Fix
signal mended: Fix

workflow broken(store: Text, problem: Text) -> Text {
  let f = Fix { store: store, problem: problem }
  add fixes f "reported" priority high due in 2d else emit overdue(f) then emit mended(f)
  wait for signal mended where m.store == store timeout 10d -> m
  if m == none { return "nobody has mended {store}" }
  let s = fixes.status(store)
  return "{store} is {s.state}, by {s.by}: {s.reason}"
}

workflow hurry(f: Fix) -> Text {
  on signal overdue as shop
  notify manager "{f.store} is not mended: {f.problem}"
  return f.store
}

test "a clerk mends it" {
  run broken(store: "north", problem: "door") as shop
  take fixes "north" as clerk who ana
  note fixes "north" "the hinge is ordered" as clerk who ana
  later 3d
  close fixes "north" done "new hinge" evidence Proof { photo: "door.jpg", minutes: 20 } as clerk who ana
  expect begun hurry
  expect result == "north is done, by ana: new hinge"
}

test "passed on, and it cannot be done" {
  run broken(store: "north", problem: "door") as shop
  take fixes "north" as clerk who ana
  pass fixes "north" to "bo" as clerk who ana
  close fixes "north" blocked "no such part any more" as clerk who bo
  expect result == "north is blocked, by bo: no such part any more"
}
```

```text
ok    a clerk mends it  (9 events)
ok    passed on, and it cannot be done  (9 events)
2 test(s), 0 failed
```

- `for clerk, manager` lets people of these roles `take`, `pass`, `release`, `note` and `close` its items, and puts them on their
  worklist. `at most 2 taken` counts what people hold as well as what runs hold.
- `else emit overdue(f)` says the signal once, if the item is still open when it is due: a workflow that listens begins, and a run
  that waits for it goes on.
- `then emit mended(f)` says it once the item is closed, whoever closes it, a person or a run. So the run that asked for
  the work can wait for it, and read how it went with `fixes.status(store)`.

```bash
$ leash run . broken store=north problem=door --as shop --runs runs --quiet
$ leash worklist . --as clerk --who ana --runs runs
north of fixes: {"store":"north","problem":"door"}
    ready, due 2026-12-26 19:01:47Z
$ leash carried . fixes take north --as clerk --who ana --runs runs
`north` of `fixes`: take done
$ leash carried . fixes close north done "new hinge" --evidence '{"photo":"door.jpg","minutes":20}' \
    --as clerk --who ana --runs runs
`north` of `fixes` is done
$ leash tick . --runs runs
woke the run waiting for it: runs/broken-20261224-190147.jsonl
```

`leash serve` does what `leash tick` does here, at once. Its routes are `POST /carried/fixes/north/take`, `/pass`, `/note`,
`/release` and `/close`, with `as` and `who` in the body, and `to`, `note`, `evidence`, `reason` and `outcome` (`"done"` or `"blocked"`) where they are meant.

An item is held by one at a time, a run or a person. When a person releases an item that a run has taken, that run can no longer
close it: its step fails and says who has it now, instead of writing over what they did.

## Summary

- Which person, when several could: whoever has room, or each in turn, is in [Who does the work](ch12-05-who.md).
- `ask clerk(name)` is for one person, `ask clerk(not first.who, not starter)` for anyone but these; `work(x).who` says who answered.
- `claim`, `pass`, `release` and `note` say in whose hands an open question is, and what was found out meanwhile.
- `leash worklist` and `GET /worklist` show a person what waits for them, over every run and queue.
- `queue ... for clerk` lets people work the items of a queue beside runs; `then emit` tells the program that one is closed.

The next chapter, [What outlives a run](ch12-00-outlive.md), turns to what a program
keeps from one run to the next: what it remembers of each customer, the
knowledge it answers from, and the work it carries over.
