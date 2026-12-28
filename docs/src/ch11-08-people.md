# Work given to people

An `ask` puts a question to a role: any clerk may answer it. An office is stricter, and busier.
The one who files an expense is not the one who checks it. Whoever began a case goes on with it. A clerk
takes a question in hand, so that no other works on it too, and passes it on when they go home. And each
of them wants one list: what waits for me? This section is about all of that.

## Who a question is for

```leash,fragment
ask <role>(<person>, ...) -> <name>: <Type> { ... }                  // one of these people of the role
ask <role>(not <person>, not starter, ...) -> <name>: <Type> { ... } // anyone of the role but these
ask <role>(<person>), <role> -> <name>: <Type> { ... }               // people of several roles, whoever comes first
```

A person is a text, their name, or a list of names; it may be worked out by the run: `case.handler`, `team.on_duty`.
`starter` is whoever began the run. The role itself, given as the name, is anyone of that role:
an input `handler: Text = "clerk"` leaves the choice to whoever begins the run. A name that may be `none` is not
asked for by accident: the compiler wants to know who is asked then, `ask clerk(case.handler ?? "clerk")`.

Who answered is read with `work`, as [what a task did](ch05-03-variants.md#what-the-one-before-did-worktask) is: `work(filed).who`, `.role`, `.at`,
`.reason` (what they said with a no) and `.asked`, how often the question was put. Of a question taken back before
anybody answered (another way of its `race` came in), `.who` is who had it in hand, and an empty text where nobody had:
`not work(first).who` then leaves nobody out.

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

`ask clerk(handler), manager -> paid: Approval { … }` is put to several roles from the start: here to the one clerk who handles
it, and to any manager. The first answer is the answer, `work(paid).role` says as what it was given, and a no reads
`rejected by manager`. Whoever a `not` leaves out in one of the brackets is left out whatever role they come in.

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
| `begin` | says that they are at it now, and takes it in hand | anyone it is for, while nobody else has it |
| `draft JSON` | keeps half an answer with it: whoever has it next finds it there | who has it, and who helps |
| `share NAME` | somebody helps: they may note and draft it too, and answer it where it is asked of their role | who has it |
| `pass NAME` | puts it in the hands of another of the role, named in the question or not: whoever is away hands on what was theirs. One whom a `not` leaves out is refused | who has it |
| `release` | gives it back to all it is for. One that was put to a single person goes to anybody of their role, but whom a `not` leaves out | who has it, or another it is for: somebody falls ill |
| `note "..."` | writes a line on it, for whoever comes next | anyone of the role it is asked of, named in it or not, but one whom a `not` leaves out; and who helps |
| `suspend`, `resume` | lays it aside and takes it up again: it stays theirs. Where the question has a clock, it says for how long, [`suspend up to`](#what-time-does-to-it) | who has it |

`pass`, `release` and `begin` may be `fresh` (`--fresh yes`, or `"fresh": true`): the draft is thrown away, and whoever has it now begins from nothing.

None of them ends the question. Each is on record with its hour and its person. Over HTTP they are answers too: `POST /runs/{id}/answers` with `{"ask": "1.1", "answer": "claim", "as": "clerk",
"who": "ana"}`, with `to`, `note` or `value` (a draft) beside it. Where the question has a [`draft:`](ch09-01-ask.md#an-answer-that-starts-from-what-is-there-draft) of its own, what somebody wrote so far stands over it. In a test they stand where an answer does, as in the third test above; `refused` at the end of a line says
that the person is not let.

## What time does to it

A question may be left lying. What happens then is written in it:

| Line | What it does |
|---|---|
| `else manager after 1d` | the managers are asked too, and the clerks still are |
| `pass to manager("mia") after 1d` | it is Mia's now, and nobody else's, in whoever's hands it was. Several may follow one another, each later than the one before |
| `release after 2h` | whoever took it and has not answered two hours after has it no more: it is anyone's again, and one that was put to a single person is anybody's of their role |
| `release fresh after 2h`, `pass to manager fresh after 1d` | the same, and the draft of whoever had it is gone: the next one begins from nothing |
| `timeout 4d then abort` | nobody is to answer it any more, and the run stops |
| `timeout 4d then skip` | nobody is to answer it any more, and the run goes on with `none`. For a question that gives a `T?` |
| `suspend up to 5d` | whoever has it may let its time stand still while they wait for something, for five days in all. A question with none of these lines has no clock, and may be laid aside for as long as they like |

*Listing 11-51: a question that does not wait for one person (main.leash)*

```leash
use roles { owner, clerk, manager }

workflow refund(order: Text) -> Text {
  ask clerk -> word: Text {
    label: "What does the customer say?"
    show: order
    release after 2h
    pass to manager("mia") after 1d
    suspend up to 5d
    timeout 4d then abort
  }
  return "{word}, says {work(word).who}"
}

test "taken, and let lie" {
  run refund(order: "A-1") as owner
  answer word with claim as clerk who ana
  answer word with draft "it was bro" as clerk who ana
  later 2h
  answer word with provide "it was broken" as clerk who bo
  expect result == "it was broken, says bo"
}

test "after a day it is Mia's alone" {
  run refund(order: "A-1") as owner
  later 1d
  answer word with provide "x" as clerk who ana refused "manager"
  answer word with provide "it came late" as manager who mia
  expect result == "it came late, says mia"
}

test "Ana waits for the customer, and the clock with her" {
  run refund(order: "A-1") as owner
  later 20h
  answer word with suspend as clerk who ana
  later 3d
  answer word with resume as clerk who ana
  answer word with provide "in time" as clerk who ana
  expect result == "in time, says ana"
}
```

```text
ok    taken, and let lie  (10 events)
ok    after a day it is Mia's alone  (8 events)
ok    Ana waits for the customer, and the clock with her  (9 events)
3 test(s), 0 failed
```

All of them count from when the question was put, `release` from when it was taken. Whoever a `not` rules out stays ruled
out when it is passed on.

## What the program does to it

The customer sends a photo while Ana is writing. A lawyer writes. The program learns of it, and moves the question itself:

*Listing 11-54: news comes in while somebody is at it (main.leash)*

```leash
use roles { owner, clerk, manager }

type News { order: Text, what: Text }
signal news: News

workflow refund(order: Text) -> Text {
  race {
    ask clerk -> word: Text { label: "What does the customer say?"  show: order }
    return "{word}, says {work(word).who}"
  } or {
    repeat up to 50 until n.what == "withdrawn" {
      wait for signal news where n.order == order -> n
      if n.what == "photo" { restart word "there is a photo now" }
      if n.what == "lawyer" { pass word to manager fresh "a lawyer wrote" }
    }
    return "withdrawn"
  }
}

test "Ana begins again" {
  run refund(order: "A-1") as owner
  answer word with claim as clerk who ana
  answer word with draft "it was bro" as clerk who ana
  signal news(News { order: "A-1", what: "photo" })
  answer word with provide "x" as clerk who bo refused "ana has this question in hand"
  answer word with provide "it is a scratch" as clerk who ana
  expect result == "it is a scratch, says ana"
}

test "it is for a manager now" {
  run refund(order: "A-1") as owner
  answer word with claim as clerk who ana
  signal news(News { order: "A-1", what: "lawyer" })
  answer word with provide "x" as clerk who ana refused "manager"
  answer word with provide "we pay" as manager who mia
  expect result == "we pay, says mia"
}
```

| Step | What it does |
|---|---|
| `release word` | nobody has it in hand any more, and anyone it is for may take it. One that was put to a single person goes to all of their role |
| `pass word to "bo"` | it is in Bo's hands. Bo is of a role it is asked of, and a `not` does not leave Bo out: else the step fails |
| `pass word to manager`, `pass word to manager("mia")` | it is the managers' now, or Mia's, and nobody else's |
| `restart word` | whoever has it keeps it and begins from nothing: their draft is gone, and their time counts anew |

Behind each may stand `fresh` (the draft is dropped; `restart` always does that), a text that says why, which whoever has it next reads
with the question, and `-> moved`: whether there was anything to move. Nobody had it, or it was answered a moment before: `moved` is `false`, and the run goes on.

The question has to be open while the step is played. So the step stands beside it: in another way of its `race`, as here, in another
branch of a `parallel`, or ahead of a question that is put `early: yes`. The compiler refuses one that would never find it open.
What a person may do with a question is in `access`; what the program does is written in it, and `access` does not come into it.

## Before its turn

Some work can be done ahead. A trip needs a visa once it is paid for, and what the visa asks for can be looked up on any
quiet morning. `early: yes` puts a question as its workflow begins. Whoever has time answers it, and when the run comes
to the step the answer is there:

```leash,fragment
ask owner -> budget: Bool { label: "Is there money for it?"  show: trip.days }
if !budget { return "no money" }
ask clerk -> visa: Text { label: "What does a visa need?"  show: trip.to  early: yes }
```

It is on the worklist with `"early": true`. Where the run ends without coming to it, it is asked no more. So early, there
is nothing to read but what the workflow is given, and no clock: the compiler refuses an early question that shows what
another step makes, one with a `timeout`, one inside an `if` or a loop, which might never be asked, and one in a branch of a `parallel`.

## What waits for me

```bash
$ leash worklist . --as clerk --who ana
Does the receipt match?  (clerk, not dee)
    runs/expense-20261224-234925-2.jsonl 1.1 since 2026-12-24 23:49:25Z, in the hands of ana
    ana: asked cy for the ticket
Does the receipt match?  (clerk, not cy)
    runs/expense-20261224-234925.jsonl 1.1 since 2026-12-24 23:49:25Z
$ leash next . --as clerk --who bo
Does the receipt match?  (clerk, not cy)
    runs/expense-20261224-234925.jsonl 1.1 since 2026-12-24 23:49:25Z, in the hands of bo
```

It goes through every run of the folder, and through the queues that people work. What is in somebody's hands is on their
list and on no other; without `--who`, it is all that waits for the role.

- **What presses comes first.** A question says how much it presses as an item of a queue does, `priority high` and `due in 2d`
  (or `due by case.day`). What is late comes first, then the higher priority, what is due sooner, and what has waited longest.
  `--sort priority`, `due`, `oldest` or `newest` puts them in another order.
- **A part of it**: `--workflow claim`, `--run runs/a.jsonl`, `--queue fixes`, `--state offered` (nobody has it) or `taken`, and `--limit 20`.
- **`leash next` hands out the first**: the most pressing that nobody has, theirs from then on. A person who does one piece of
  work after another asks for nothing else.

- **By what the work is about.** What a question `show`s and what an item says are fields to go by: `--sort -cents` puts the largest amount
  first, `--sort customer.name` goes by name, and `--where 'cents > 1000 && store == "north"'` keeps a part. Work without such a field comes last, or is left out.

`GET /worklist?as=clerk&who=ana&sort=due&limit=20` gives the same to an application, as `{"questions": [...], "items": [...]}`, and
`POST /worklist/next` with `{"as": "clerk", "who": "ana"}` hands out the first.

### One piece after another

Whoever works through a pile does not want to go back to the list each time. An answer may ask for the next piece. It comes with the reply,
in their hands and begun:

```bash
$ leash answer runs/letter-7.jsonl 1.1 provide --value '"a complaint"' --as clerk --who ana --then alike --program .
recorded: ana as clerk answered `provide` to 1.1. Run again with the same journal to continue.
next: What does the letter say?  (clerk)
    {"id":"L-8","cents":4200}
    runs/letter-8.jsonl 1.1 since 2026-12-24 23:49:25Z, begun by ana
```

| `then` | The next piece |
|---|---|
| `alike` | another of the same question, or of the same queue |
| `case` | what the same run asks them next. A server waits up to ten seconds for the run to get there |
| `any` | the first of their list |

Over HTTP it is `"then": "alike"` beside an answer (`POST /runs/{id}/answers`) or beside the closing of an item, and the reply has `"next"`: the piece, or `null`. A desk
where each piece is begun as soon as somebody has it says so in the program, with `begin at once`:

*Listing 11-53: a claim that stays with its handler, one question after the other (main.leash)*

```leash
use roles { owner, clerk }

workflow claim(id: Text, cents: Int, handler: Text) -> Text {
  person: clerk(handler)
  ask clerk -> seen: Text { label: "What is broken?"  show: id  begin at once }
  ask clerk -> paid: Approval { label: "Pay it?"  show: cents  begin at once }
  return "{seen}, paid by {work(paid).who}"
}

test "Ana has the second as she has answered the first" {
  run claim(id: "C-1", cents: 400, handler: "ana") as owner
  answer seen with provide "a tile" as clerk who ana
  answer paid with draft "400 looks high" as clerk who ana
  answer paid with pass "bo" fresh as clerk who ana
  answer paid with approve as clerk who bo
  expect result == "a tile, paid by bo"
}
```

With `begin at once` a question for one person is in their hands from the moment it is put, and one for several from the moment somebody takes it. Either way it has begun. Without it, nobody has a question in hand
until somebody takes it.

## Who sees it, and who may meddle

`access` says who may begin a workflow (`run`) and look at its runs (`watch`). Where no `watch` is said, a run may be looked at in any role
(`leash status --as guest`, `GET /runs/{id}?as=guest`), with its open questions, though a guest's worklist does not show them. The rest may be said apart, each a list of roles:

| Line of `access` | Who | Not said |
|---|---|---|
| `cancel`, `pause`, `fork` | may stop a run, hold it up, begin again from a point of it | whoever may run it or decide in it |
| `tell` | may speak to its agents | whoever may decide in it; where nobody is said to, whoever may run it |
| `pass` | may hand a question on to another person | who has it |
| `offered` | sees the questions nobody has taken, though they are not theirs to answer | whom each is for |
| `taken` | sees those in somebody's hands, and whose | who has it |
| `release` | may take a question out of somebody's hands, for all it is for | who has it, and whoever else it is for |
| `suspend` | may stop the time of any question, for as long as they like, and let it go on (`resume`) | who has it: as long as `suspend up to` says where the question has a clock |

`holder` in the list of `pass` is whoever has the question in hand: `pass: [holder, manager]` leaves it to them and to any manager, `pass: [manager]` to
managers alone. Whoever has it may give it back themselves, whatever `release` says. A clock that a manager stopped stands still, and the question is not answered, until a manager lets it go on. Where `suspend` is said, a question
without a clock is laid aside by those roles alone; with `suspend up to 5d`, by whoever has it too.

```leash,fragment
queue fixes: Fix by store for clerk seen by manager

workflow claim(case: Text) -> Text {
  access { run: [clerk]  cancel: [manager]  pass: [manager]  offered: [manager]  taken: [manager] }
```

A manager then has the clerks' open questions on their own worklist, with `"yours": false`: they see them and do not
answer them. `seen by manager` does the same for the items of a queue; any other role is told that it is not for them.

### Who may answer: `answer finalise`

Whom a question is put to and who may answer it can be two things. A clerk takes a report in hand and writes it; a director says that it is final:

*Listing 11-53b: a clerk prepares it, and a director signs (main.leash)*

```leash
use roles { owner, clerk, director }

workflow report(topic: Text) -> Text {
  access {
    run: [owner]
    answer finalise: [director]
  }
  ask clerk -> figures: Text { label: "The figures?"  show: topic }
  ask clerk, director -> finalise: Text { label: "The final text?"  show: figures }
  return finalise
}

test "a clerk prepares it, and a director signs" {
  run report(topic: "2026") as owner
  answer figures with provide "up by 4%" as clerk who ana
  answer finalise with claim as clerk who ana
  answer finalise with draft "Up by 4%." as clerk who ana
  answer finalise with provide "Up by 4%." as clerk who ana refused "director"
  answer finalise with pass "eva" as clerk who ana
  answer finalise with provide "Up by 4%, as planned." as director who eva
  expect result == "Up by 4%, as planned."
}
```

Ana has the question on her worklist, takes it, and keeps a draft with it. Her answer is refused, and the refusal names who may give it. Eva
finds the draft and answers. The question may be put to clerks alone, as long as one of them can pass it to a person who may answer: `pass` finds her among the people of the program.

## Who the people are

Leash keeps no list of your staff. It reads yours. A JSON file is imported as a value of a type, and `people:` says that these
are the people of this program:

```json
[
  {"name": "ana", "role": "clerk", "can": ["French"], "under": "mo"},
  {"name": "bo", "role": "clerk", "can": ["French", "boats"], "under": "mo"},
  {"name": "mo", "role": "manager", "can": [], "under": null}
]
```

*Listing 11-52: whoever reads the language, and then their manager (main.leash)*

```leash,with=staff.json
use roles { owner, clerk, manager }

type Staff { name: Text, role: Text, can: List<Text>, under: Text? }
import "staff.json" as staff: List<Staff>
people: staff

workflow letter(text: Text, language: Text) -> Text {
  let able = staff.filter(p => p.can.contains(language))
  if able.is_empty { return "nobody reads {language}" }
  ask clerk(able.map(p => p.name)) -> read: Text { label: "What does it say?"  show: text }
  let boss = staff.find(p => p.name == work(read).who)?.under ?? "mo"
  ask manager(boss) -> fine: Bool { label: "Is this right?"  show: read }
  return "{read}: {fine}"
}

test "who can read it, and whom they work for" {
  run letter(text: "Bonjour", language: "French") as owner
  answer read with provide "Hello" as clerk who frde refused "nobody called `frde`"
  answer read with provide "Hello" as clerk who ana
  answer fine with provide true as manager who mo
  expect result == "Hello: true"
}
```

The type is yours: a `name` and a `role` (or `roles`, a list), and whatever else you know of them. The file is held to it
when the program is checked. From then on a name that is on no list is noticed wherever it is given: in the program and its
tests by the compiler, in an answer, a `pass` or a `--who` when it is made. (`leash answer` reads a run's journal, and knows of
the list when it is told where the program is: `--program .`. A server always does.) `people: staff()` takes the list from a function.

`under` is a field that Leash knows: whom somebody answers to, a name (`Text?`, `none` for whoever is at the top) or several (`List<Text>`). Each has to be one of the
people, and nobody may answer to themselves, by however many others; the compiler says who does. `above(name)` is then everyone over
somebody, their own boss first, and `under(name)` everyone below:

```leash,fragment
ask manager(above(starter).first ?? "mo") -> fine: Approval {
  label: "May they go?"
  pass to owner(above(starter).last ?? "zoe") after 2d
}
```

A question that none of them can answer would be open for ever. It is not put. The compiler refuses `ask manager` where nobody on the list is a manager,
and a run whose brackets leave nobody (`not starter`, begun by the only clerk there is) fails the step: *nobody can answer it: `ana` began this run, and this
question is for somebody else*. An `on error` hook is told, and a `run ... { on fail { skip } }` around it goes on without. A question that goes on to another role in time (`else`, `pass to`) is put, and waits for that.
Where the staff changes by the hour, leave `people:` out and read the list with a `call`.

One case, one person, is a line too: `person: clerk(handler)`, in a workflow, makes every question it puts to a clerk the
handler's, unless the question names somebody. The workflows it plays with `run` ask the same person, unless they have a `person: clerk(...)`
of their own; `ask clerk("clerk")` is for any clerk all the same.

## Somebody is away

Ana is ill. What she had in hand would lie there until she is back, and what is for her alone would be put to nobody.
Say so once, and the work goes on:

```bash
$ leash away . ana --until 2027-01-08 --cover bo --as clerk --who ana
ana is away until 2027-01-08 00:00:00Z
  runs/expense-7.jsonl expense/filed: to bo
  fixes north: to bo
$ leash away .
ana is away until 2027-01-08 00:00:00Z, bo stands in
$ leash back . ana
ana is back
```

- What they have in hand goes to whoever stands in, with the draft and the notes. With nobody named (no `--cover`), or where that person is not of the role or is left out by a `not`, it is
  given back to all it is for. `--fresh yes` drops the drafts.
- A question that is put to them alone from now on goes the same way as it is put. So does one a colleague would `pass` to them: that is refused, and says who stands in.
- `least_busy`, `in_turn` and `random` over a list of people do not choose whoever is away, as long as anybody else is on it. `present(team)` gives the ones who are there:
  `let who = present(team).first ?? "mo"`.
- It ends by itself on the day (`--until`, or `--for 3d`), or with `leash back`. What was handed on stays where it went.
- Anybody may say it of themselves, and so may whoever they answer to (`under`). A command with no `--as` is the operator's, and says it of anyone. Where `access` keeps `pass` to some, what somebody else hands on
  is given back instead, and what cannot be moved at all is listed with the reason.

A server has `POST /worklist/away` with `{"name": "ana", "until": "2027-01-08", "cover": "bo", "as": "clerk", "who": "ana"}`, `GET /worklist/away` and `POST /worklist/back`.
In a test it is a line between the others:

*Listing 11-55: Bo stands in for Ana (main.leash)*

```leash
use roles { owner, clerk }

workflow claim(id: Text) -> Text {
  ask clerk("ana") -> seen: Text { label: "What is broken?"  show: id }
  ask clerk("ana") -> paid: Approval { label: "Pay it?"  show: seen }
  return "seen by {work(seen).who}, paid by {work(paid).who}"
}

test "she falls ill between the two" {
  run claim(id: "C-1") as owner
  answer seen with provide "a tile" as clerk who ana
  away ana for 3d cover bo
  answer paid with approve as clerk who bo
  expect result == "seen by ana, paid by bo"
}
```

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

- `for clerk, manager` lets people of these roles `take`, `begin`, `pass`, `share`, `release`, `note`, `draft`, `suspend`, `resume` and `close` its items, and
  puts them on their worklist. `at most 2 taken` counts what people hold as well as what runs hold.
- What is laid aside (`suspend`) is still theirs and is not counted, so that they can take another while they wait for the hinge. `resume` is
  refused as long as they have as many as they may.
- `begin at once`, after `for clerk`, has whoever takes an item begin it. `release after 2h` there gives an item back that somebody has had in hand for so long; what they laid aside waits. `release fresh after 2h` drops their
  draft too.
- The program moves an item as it moves a question: `release fixes f "the store called"`, `pass fixes f to "bo"`, `pass fixes f to manager` (any of them may take it), `restart fixes f`, with `fresh` and `-> moved`
  behind them. It closes one that somebody has in hand only where it says so, `close fixes f done "it was the wrong door" anyway`. What a run has in hand is not moved.
- `else emit overdue(f)` says the signal once, if the item is still open when it is due: a workflow that listens begins, and a run
  that waits for it goes on.
- `then emit mended(f)` says it once the item is closed, whoever closes it, a person or a run. So the run that asked for
  the work can wait for it, and read how it went with `fixes.status(store)`.

```bash
$ leash run . broken store=north problem=door --as shop --runs runs --quiet
$ leash worklist . --as clerk --who ana --runs runs
north of fixes: {"store":"north","problem":"door"}
    ready, high, due 2026-12-26 19:01:47Z
$ leash carried . fixes take north --as clerk --who ana --runs runs
`north` of `fixes`: take done
$ leash carried . fixes close north done "new hinge" --evidence '{"photo":"door.jpg","minutes":20}' \
    --as clerk --who ana --runs runs
`north` of `fixes` is done
$ leash tick . --runs runs
woke the run waiting for it: runs/broken-20261224-190147.jsonl
```

`leash serve` does what `leash tick` does here, at once. Its routes are `POST /carried/fixes/north/take`, `/begin`, `/pass`,
`/share`, `/note`, `/draft`, `/suspend`, `/resume`, `/release` and `/close`, with `as` and `who` in the body, and `to`, `note`, `value`, `fresh`, `evidence`, `reason`, `outcome`
(`"done"` or `"blocked"`) and `then` where they are meant. A field that is not meant is refused by its name.

An item is held by one at a time, a run or a person. When a person releases an item that a run has taken, that run can no longer
close it: its step fails and says who has it now, instead of writing over what they did.

## Summary

- Which person, when several could: whoever has room, has the least to do, or each in turn, is in [Who does the work](ch12-05-who.md).
- `ask clerk(name)` is for one person, `ask clerk(not first.who, not starter)` for anyone but these; `work(x).who` says who answered.
- `claim`, `pass`, `release`, `draft`, `share` and `note` say in whose hands an open question is, and what was found out meanwhile.
- `release after`, `pass to ... after` and `suspend up to` say what time does to it; `early: yes` lets it be answered before its turn.
- `release word`, `pass word to manager` and `restart word` are steps: the program moves a question that is open beside them, or an item of a queue.
- `leash away . ana --cover bo` hands on what somebody has, and what would be put to them; `present(team)` is who is there.
- `leash worklist` and `GET /worklist` show a person what waits for them, over every run and queue, the most pressing first, or by the fields of the work; `leash next` hands out the first.
- `then` with an answer brings the next piece, and `begin at once` has work begin as somebody has it.
- `access` says apart who may stop a run, pass its questions on and see them; `queue ... seen by` who sees its items.
- `import "staff.json" as staff: List<Staff>` and `people: staff` make the names a program gives the names of its people; `above(name)` and `under(name)` say who answers to whom.
- `queue ... for clerk` lets people work the items of a queue beside runs; `then emit` tells the program that one is closed.

The next chapter, [What outlives a run](ch12-00-outlive.md), turns to what a program
keeps from one run to the next: what it remembers of each customer, the
knowledge it answers from, and the work it carries over.
