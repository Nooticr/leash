# Who does the work

Five reviewers, a hundred documents. Who gets the next one? A workflow can
name one agent, or one person ([Work given to
people](ch11-08-people.md)). This page is about choosing among several:

| The next one goes to | Written |
|---|---|
| whoever has room, first the one who holds the fewest | `hold desk(one of team) -> who { … }` |
| each in turn, across all the runs | `let who = in_turn(team)` |
| the person with the least to do | `let who = least_busy(team)` |
| the person who has done this most often | `worked(team)` |
| one drawn by chance | `let who = random(team)` |
| whoever is there today | `let here = present(team)` |
| one who can do it | `team.filter(a => a.can.contains("French"))` |
| the one who did the first part | `let who = work(sort).by ?? junior` |

`team` is a list the program has: of agents, `[ana, ben]`, or of people's
names, `["ana", "ben"]`.

## Whoever has room: `one of`

A [lock](ch12-04-locks.md) with a key says how much one reviewer has in hand.
`at most 2` is two at a time. `one of team` takes the lock of any one of them,
and `-> who` is the one it was:

*Listing 12-29: documents shared out between two reviewers (main.leash)*

```leash
use roles { owner }

agent ana { provider: local  model: hub::text::qwen3_4b }
agent ben { provider: local  model: hub::text::qwen3_4b }

lock desk(who: Agent) at most 1

workflow review(docs: List<Text>) -> Text {
  on fail { notify owner "The review stopped."  abort }
  said = for d in docs parallel 4 {
    hold desk(one of [ana, ben]) -> who {
      task note -> text: Text {
        by:   who
        goal: "Say in a sentence what is wrong in {d}."
        ensure text.words <= 30
      }
      yield "{who}: {text}"
    }
  }
  return said.join("\n")
}

test "nobody has two at once" {
  run review(docs: ["a.txt", "b.txt", "c.txt"]) as owner
  task note when d == "a.txt" returns "The date is missing."
  task note when d == "b.txt" returns "The sum is wrong."
  task note when d == "c.txt" returns "Nothing is wrong."
  // Who has which document depends on who is ready first.
  expect result.contains("ana: ")
  expect result.contains("ben: ")
  expect event lock.taken 3 times
}
```

- The one who holds this lock the fewest times is taken: of two who hold it
  as often, the one who has waited longest for something to do; then the first
  of the list. What they do outside a `hold` of this lock is not seen, so take
  it around all that is to count.
- When everybody is busy, the run waits for the first who is free, whoever
  that is, an hour or as long as `within` says. Those who came before it are
  served before it.
- It holds for every run of the program: a hundred runs at once, on several
  servers, give nobody more than the lock allows.
- With an empty list there is nobody to wait for: the `else` is played at
  once, or the step fails and says so.
- Who it was is on the journal. A run that is killed and played again goes on
  with the same one.

For people, the block holds the question: `hold desk(one of clerks) -> who {
ask clerk(who) -> … }`. Two questions each, and the third waits until
somebody has answered one. The lock stays with whom it was taken for: a question
that is [passed on](ch11-08-people.md#in-whose-hands-it-is) counts for the one
who passed it on until it is answered.

## Each in turn: `in_turn`

`one of` asks who is free. `in_turn(team)` asks whose turn it is, busy or not:

*Listing 12-30: claims go round the team (main.leash)*

```leash
use roles { owner, clerk }

workflow claim(id: Text, team: List<Text>) -> Text {
  let who = in_turn(team)
  ask clerk(who) -> fine: Bool { label: "Is this claim in order?"  show: id }
  return "{who}: {fine}"
}

test "round, and round again" {
  run claim(id: "C-1", team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ana
  expect result == "ana: true"
  run claim(id: "C-2", team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ben
  expect result == "ben: true"
  run claim(id: "C-3", team: ["ana", "ben"]) as owner
  answer fine with provide false as clerk who ana
  expect result == "ana: false"
}

test "on a day that is Ben's" {
  given who = "ben"
  run claim(id: "C-1", team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ben
  expect result == "ben: true"
}
```

It gives the one of the list whose last turn is longest ago; somebody new on
the list has had none, and comes first. The turns are kept with the program's
other notes, so all its runs go round together, and a turn given twice to one
run (it was killed, and played again) counts once. Each such step of the
program keeps turns of its own.

`random(team)` draws one instead. Like `random(1, 6)`, it is drawn once, and
the same when the run is played again.

## The least to do, and the most practice: `least_busy`, `worked`

A person has questions open from many runs, and items of queues in their hands. Leash counts them for a program that asks:

*Listing 12-33: a claim goes to whoever has the least open (main.leash)*

```leash
use roles { owner, clerk }

workflow claim(id: Text, team: List<Text>) -> Text {
  let who = least_busy(team)
  ask clerk(who) -> fine: Bool { label: "Is this claim in order?"  show: id }
  return "{who}: {fine}"
}

workflow practised(id: Text, team: List<Text>) -> Text {
  let all = worked(team)
  let by_practice = all.sort_by(p => 0 - (p.steps.get("claim.fine") ?? 0))
  let who = by_practice.map(p => p.who).first() ?? "clerk"
  ask clerk(who) -> sure: Bool { label: "A hard one. Is it in order?"  show: id }
  return "{who}: {sure}"
}

test "Ana has one open, and Ben none" {
  run claim(id: "C-1", team: ["ana", "ben"]) as owner
  expect waiting
  run claim(id: "C-2", team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ben
  expect result == "ben: true"
  run practised(id: "C-3", team: ["ana", "ben"]) as owner
  answer sure with provide false as clerk who ben
  expect result == "ben: false"
}
```

- `least_busy(team)` gives the one with the fewest open: what was put to them alone, what they took, what was passed on to them, and the items
  they hold. Of two with as many, it is the one who was given something longest ago.
  One whom it just gave counts as having one more for a minute, or until they are asked: two runs that begin together do not
  both choose Ben.
- `worked(team)` gives a record for each: `open`, `done`, `failed`, `minutes`, `last`, and `steps`, how often they did each step (`"claim.fine"`, or the name of a
  queue). `failed` is what they declined, or closed as `blocked`.
- `worked(team, of: "claim.fine", within: 90d)` counts one step, and the last ninety days only. Each may be said alone.
- The list may be of [agents](#whoever-can-can): `worked([quick, deep], of: "write.draft")` says how often each one's draft passed its checks (`done`) and
  how often it did not (`failed`).
- The list is of names, or of records with a `name`: `least_busy(staff.filter(p => p.can.contains("French")))` gives one of them, whole.
- It is counted from the first run of a program that says either word. What was done before is not known.
- Whoever is [away](ch11-08-people.md#somebody-is-away) is left out by `least_busy`, and by `in_turn` and `random` over a list of people, as long as anybody else is on it. `present(team)` gives those
  who are there, and an empty list where nobody is.

## Whoever can: `can`

What an agent is good for is a line of its own:

*Listing 12-31: a claim goes to an agent that reads its language (main.leash)*

```leash
use roles { owner }

agent ana { provider: local  model: hub::text::qwen3_4b  can: ["French", "contracts"] }
agent ben { provider: local  model: hub::text::qwen3_4b  can: ["German"] }
agent cy  { provider: local  model: hub::text::qwen3_4b  can: ["French"] }

lock desk(who: Agent) at most 1

workflow claim(text: Text, language: Text) -> Text {
  on fail { notify owner "A claim was not read."  abort }
  let able = [ana, ben, cy].filter(a => a.can.contains(language))
  let said = hold desk(one of able) -> who {
    task read -> summary: Text {
      by:   who
      goal: "Say in a sentence what this claim asks for: {text}"
      ensure summary.words <= 30
    }
    yield "{who.name}: {summary}"
  } else {
    fail "nobody reads {language}"
  }
  return said
}

test "Ana is busy, and Cy reads French too" {
  given desk("ana") held
  run claim(text: "Bonjour", language: "French") as owner
  task read returns "A new pump."
  expect result == "cy: A new pump."
}

test "nobody" {
  run claim(text: "Hej", language: "Danish") as owner
  expect failed "nobody reads Danish"
}
```

`a.can` is a `List<Text>`, empty where the agent does not say; `a.name` is
its name. An agent written `from` another can what the other can, unless it
has a `can:` of its own. The words are yours: nothing checks that the model is
in fact good at it, which is for an [eval](ch14-02-evals.md) to say.

When a model does the choosing (`task route -> next: Agent { … }`), it is told
of each agent what it can do.

What *people* can do is a list of records, which changes when somebody joins or takes
a course: from a [file of your staff](ch11-08-people.md#who-the-people-are), an input or a `call` to your staff
system. Filter that: `staff.filter(p => p.can.contains(language) && p.years > 10).map(p =>
p.name)`.

## The one who did the first part: `work(task).by`

A second task is often best done by whoever did the first. Usually that is
plain, since the program named it. After an [`escalate
to`](ch05-03-variants.md#escalate-to-handing-a-failed-task-up) it is not:

*Listing 12-32: whoever sorted it answers it (main.leash)*

```leash
use roles { owner }

agent junior { provider: local  model: hub::text::qwen_0_5b }
agent senior { provider: local  model: hub::text::qwen3_4b }

workflow reply(text: Text) -> Text {
  on fail { notify owner "Not answered."  abort }
  task sort -> kind: Text {
    by:   junior
    goal: "Is this about a bill, a delivery or a fault? One word: {text}"
    ensure ["bill", "delivery", "fault"].contains(kind.lower)
    on fail { escalate to senior  notify owner "Not sorted."  abort }
  }
  let same = work(sort).by ?? junior
  task answer -> words: Text {
    by:   same
    goal: "Answer this customer, about a {kind}: {text}"
    ensure words.words <= 80
  }
  return "{same.name}: {words}"
}

test "the senior took it over, and keeps it" {
  run reply(text: "It hums.") as owner
  task sort returns "It is hard to say" then returns "fault"
  task answer returns "We will send somebody on Monday."
  expect result == "senior: We will send somebody on Monday."
}
```

It is an `Agent?`, with what the agent was given, and none where a person gave
the answer in its place. Of a question, `work(answer).who` is who answered it.

## Summary

- `hold desk(one of team) -> who { … }` gives the work to whoever has room, and waits when nobody has.
- `in_turn(team)` goes round, over all the runs; `random(team)` draws.
- `least_busy(team)` is the person with the fewest questions and items open; `worked(team)` says what each has open and has done, of one
  step and in so many days where that is said.
- `can: ["French"]` says what an agent is good for; `a.can` and `a.name` read it.
- `work(task).by` is the agent that did a task.
- An agent that is handed out by any of these must have an `on fail`, or the task or its workflow must: the compiler [follows each of them](ch05-03-variants.md#the-compiler-follows-agent-values).

## The chapter in short

A program keeps what it learns of each subject
in a **memory**, the turns of a conversation in a **session**, the text it
answers from as **knowledge**, a workflow's own past in **notes**, and
unfinished work in a **queue**. A **lock** keeps runs from doing one thing at
the same time, and `uuid()` names what a run makes. Each is typed, each is on
the journal, and none lets two runs overwrite each other in silence. A run
played again reads what it read the first time.

The next chapter, [Modules and workspaces](ch13-00-modules.md), splits a
program into files, and joins several programs into one organisation.
