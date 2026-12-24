# Who does the work

Five reviewers, a hundred documents. Who gets the next one? A workflow can
name one agent, or one person ([Work given to
people](ch11-08-people.md)). This page is about choosing among several:

| The next one goes to | Written |
|---|---|
| whoever has room, the least busy first | `hold desk(one of team) -> who { … }` |
| each in turn, across all the runs | `let who = in_turn(team)` |
| one drawn by chance | `let who = random(team)` |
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
  expect result.contains("ana: The date is missing.")
  expect result.contains("ben: The sum is wrong.")
  expect event lock.taken 3 times
}
```

- The one with the least in hand is taken: of two who have the same, the one
  who has waited longest for something to do; then the first of the list.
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
somebody has answered one.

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

What *people* can do is in no program: it changes when somebody joins or takes
a course. Keep it as a list of records, from an input, a file or your staff
system, and filter that: `staff.filter(p => p.can.contains(language)).map(p =>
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
