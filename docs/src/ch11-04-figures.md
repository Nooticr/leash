# Shared figures and team rules

Signals say what happened. A team also needs to know where it stands: how
many people signed up this week, whether an incident is open, how many posts
went out. In Leash these are *figures* (the keyword is `metric`): typed
values on a board outside the runs, which every workflow reads by name and
moves with `post`. With them comes the team's *goal*, a sentence and the
*targets* that say when it is met, which every agent of the team is told.

This section takes the two workflows of [Signals](ch11-01-signals.md),
`count` and `celebrate`, and makes them a team with a goal.

## The `team` block

*Listing 11-25: a team with a goal, two figures and two targets (main.leash)*

```leash
use roles { owner, marketing }

type Spike { day: Text, signups: Int }

signal signup_spike: Spike

team {
  goal: "More people signing up, on a platform that stays up"
  metric signups_this_week: Int = 0
  metric open_incidents:    Int = 0
  target signups_this_week >= 500
  target open_incidents == 0
}

workflow count(day: Text = "Monday", signups: Int = 120) -> Text {
  post signups_this_week += signups
  if signups > 100 {
    emit signup_spike(Spike { day: day, signups: signups })
  }
  return "{signups_this_week} this week"
}

workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing
  if open_incidents > 0 { fail "no celebration while an incident is open" }
  say "{spike.signups} people joined on {spike.day}"
  return "celebrated {spike.day}"
}

test "the week's figure moves" {
  given signups_this_week = 300
  run count(day: "Monday", signups: 120) as owner
  expect done
  expect signups_this_week == 420
  expect emitted signup_spike
}

test "no celebration during an incident" {
  given open_incidents = 1
  run celebrate(spike: Spike { day: "Monday", signups: 120 }) as marketing
  expect failed
}
```

The form:

```leash,fragment
team {
  goal: "<what the team works towards>"
  metric <name>: <Int | Text | Bool> = <start value>
  target <condition on the metrics>
}
```

- `goal` is one sentence, for the agents and for the people who read
  `leash team`.
- `metric signups_this_week: Int = 0` declares a figure: its name, its type
  (an `Int`, a `Text` or a `Bool`) and its value before anyone moves it.
- `target signups_this_week >= 500` is a condition on the figures that says
  when the goal is met. There may be several.

A program has one `team` block.

### Reading and moving a figure

A figure is read by its name, like a value of the program: in a goal, an
`ensure`, an `if`, a message, a gate. `celebrate` reads `open_incidents` to
decide whether to go on. It is moved with `post`:

```leash,fragment
post <metric> = <value>      // set it
post <metric> += <value>     // add to it
```

The tests set a figure as it stands before the run with `given`, and read it
afterwards with `expect`:

```bash
$ leash test . --holes off
```

```text
ok    the week's figure moves  (7 events)
ok    no celebration during an incident  (6 events)
2 test(s), 0 failed
```

Two real runs of `count`, kept in one folder:

```bash
$ leash run . count --as owner --journal runs/c1.jsonl
```

```text
#1    1             count            run.started         count by owner  plan c022f804ce15…
#2    1             count            workflow.started    
#3    1.1           signups_this_wee… metric.posted       + 120 -> now 120
#4    1             count            branch.taken        signups > 100  (then branch)
#5    1.2           signup_spike     signal.emitted      {"day":"Monday","signups":120}  -> celebrate
#6    1             count            workflow.done       
#7    1             count            run.done            120 this week
-- done
"120 this week"
```

```bash
$ leash run . count day=Tuesday signups=80 --as owner --journal runs/c2.jsonl
```

```text
#1    1             count            run.started         count by owner  plan c022f804ce15…
#2    1             count            workflow.started    
#3    1.1           signups_this_wee… metric.posted       + 80 -> now 200
#4    1             count            branch.taken        signups > 100  (else branch)
#5    1             count            workflow.done       
#6    1             count            run.done            200 this week
-- done
"200 this week"
```

The second run started from where the first left the figure: 120, then 200.
The board is a file beside the journals (for `leash run` and `leash serve`),
not a value inside one run.

### How figures behave when runs overlap

Several runs read and move the same figures, at the same time. Three rules
keep that sound:

- **A run reads a figure as it stands at each step**, at the start of each
  attempt and at each gate. What another run posted a moment ago counts for
  this one.
- **What a run decided stays decided.** A branch taken, a check passed, a
  result handed in are on the journal; a run played again from its journal
  does not decide them again on today's figures.
- **A post is applied once**, whatever is retried, and posts made side by
  side add up exactly: two runs that each `post signups_this_week += 50` add
  100.

What the compiler checks is what you would expect: a post of the wrong type,
a figure that does not exist, a target that is not a condition.

*Listing 11-26: posting a text to a number (main.leash)*

```leash,fails
use roles { owner }
team {
  goal: "More people signing up"
  metric signups: Int = 0
  target signups >= 500
}
main(count: Text = "12") {
  post signups += count
  return count
}
```

```text
main.leash:8:8: what is posted to `signups` is a Text, where an Int is expected
```

*Listing 11-27: a target that is not a condition (main.leash)*

```leash,fails
use roles { owner }
team {
  goal: "More people signing up"
  metric signups: Int = 0
  target signups + 500
}
main(count: Int = 12) {
  post signups += count
  return "x"
}
```

```text
main.leash:5:3: `target signups + 500` is an Int: it must be true or false
```

## Where the team stands: `leash team`

`leash team` shows the goal, the figures as they stand, each target met or
not, which workflow each signal begins, and every run of the team with what
began it:

```bash
$ leash team . --runs runs
```

```text
goal: More people signing up, on a platform that stays up
  signups_this_week    200
  open_incidents       0
  not yet  signups_this_week >= 500
  met      open_incidents == 0
  signal signup_spike  begins celebrate (as marketing)
  run done       celebrate          begun by signal signup_spike, from run 1a276180852-6fb9-0 at step 1.2
  run done       count              begun by a person
  run done       count              begun by a person
```

Without `--runs`, it shows the starting values. A server gives the same at
`GET /team`. For one run, `leash status` says what began it on its
`begun by:` line, as [Signals](ch11-01-signals.md#listening-on-signal)
showed.

## Team rules: a gate that reads the figures

The program's `policy` (see [Approvals and gates](ch09-02-approvals.md))
already stands over every run of every workflow: it is the team's rule book
as much as each workflow's. A gate in it may read the figures. Here, no post
goes out on the public accounts while an incident is open:

*Listing 11-28: a policy gate on a figure (main.leash)*

```leash
use roles { owner, marketing }

team {
  goal: "More people signing up, on a platform that stays up"
  metric open_incidents:  Int = 0
  metric posts_published: Int = 0
}

agent writer { provider: local  model: hub::text::qwen_0_5b }

tools social {
  url: "https://tools.example/mcp"
  tool publish_post(text: Text) -> Text once  "Publish a post."
}

policy {
  approve tool_call social.publish_post by marketing
  gate tool_call social.publish_post { require open_incidents == 0 }
}

main(day: Text = "Monday") {
  agent: writer
  on fail { retry 1  notify marketing "The post did not go out"  abort }
  link: Text = task publish {
    goal:  "Write and publish, with publish_post, a short post about the people who joined on {day}"
    tools: [publish_post]
    ensure link.starts_with("https://")
  }
  post posts_published += 1
  return link
}

test "no post while an incident is open" {
  given open_incidents = 1
  run main(day: "Monday") as owner
  task publish calls publish_post(text: "Welcome to the 120 people who joined on Monday") returns "https://social.example/p/1"
  expect failed
  expect event gate.blocked in publish
  expect posts_published == 0
}

test "a post goes out once marketing agrees" {
  run main(day: "Monday") as owner
  task publish calls publish_post(text: "Welcome to the 120 people who joined on Monday") returns "https://social.example/p/1"
  tool publish_post returns "https://social.example/p/1"
  answer publish with approve
  expect done
  expect posts_published == 1
}
```

```bash
$ leash test . --holes off
```

```text
ok    no post while an incident is open  (10 events)
ok    a post goes out once marketing agrees  (17 events)
2 test(s), 0 failed
```

The gate is read at the moment of the call, not when the run began. A post
that waited an hour for marketing's yes, and is approved a minute after an
incident opened in another workflow, is still stopped. A shut gate fails the
task at once, with no retry and no escalation: another attempt would meet
the same gate. The `on fail` then tells marketing, as the chapter on
[failures](ch10-01-on-fail.md) requires.

## The goal, told to every agent

Every agent of every workflow of the team is told the team's `goal`, its
`target`s and where the figures stand when its task begins. An agent that
writes a post knows the platform is meant to stay up; an agent that triages
an incident knows that sign-ups are the point. This is the only shared
context the agents have: a goal and figures, typed and on record, never each
other's words.

## Summary

The workflows of one program form a team. They do not talk: a workflow
**emits** a signal and those that listen begin runs of their own; a run can
**wait** for a moment or for its own signal, parked on its journal;
**schedules**, **watchers** and **follow-ups** look at the world on the
clock without a model; and every run reads and moves the same **figures**,
under one **policy** that may read them too. Everything that passes between
the workflows is typed, on record, and in the audit.

The next chapter, [What outlives a run](ch12-00-outlive.md), turns to what a
program keeps from one run to the next: what it remembers of each customer,
the knowledge it answers from, and the work it carries over.
