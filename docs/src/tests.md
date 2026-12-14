# Tests and evals

[`examples/welcome`](https://github.com/nooticr/leash/blob/main/examples/welcome/main.leash) is the same note with a hosted
model and a person's yes before it is sent. Its test is written in Leash and
plays the whole loop with scripted answers in place of the model:

```
test "a note that is too long is refused, then accepted" {
  run welcome(name: "Ana", company: "Atelier Nord") as owner
  task draft
    returns "Welcome Ana, we are so very glad, and so on, … well past forty words."
    then returns "Welcome, Ana. Atelier Nord is glad you are here."
  answer ok with approve
  expect done
  expect event ensure.failed in draft
}
```

```bash
leash test examples/welcome     # 1 test, 0 failed: no model, no network
leash plan examples/welcome     # the fixed plan: 1.1 draft, 1.2 ok, and its fingerprint
```

A check holds what it reads and no more: `note.contains(name)` alone is
passed by "Ana", and a real model handed in just that. So `leash test` also
says which wrong results a task's checks would let through. It makes them
from the right result the test hands in (an input given back, an answer
beside the point, one word, a thousand words) and plays them with no model:

```
checks that would let a wrong result through (...):
  welcome/draft
      `note` would pass as its input `name` given back (Ana)
```

`ensure note.words >= 8` closes that one, and the example has it. The engine
itself refuses what is never a result (the task's goal or one of its checks
handed back as the answer). What a text means takes a model, `ensure judge
"..."`, and `leash test --holes ask` asks that judge for real whether it can
say no. `--holes fail` makes an open hole a failure, for CI.

To play it with a real model, put `ANTHROPIC_API_KEY=…` in
`examples/welcome/.env`, then:

```bash
leash run examples/welcome name=Ana company="Atelier Nord" --journal run.jsonl
                                               # stops at 1.2: the owner is asked
leash answer run.jsonl 1.2 approve --as owner
leash run examples/welcome --journal run.jsonl # picks up where it stopped
leash audit examples/welcome run.jsonl         # was the whole plan played?
```

The journal is the run. Kill the process at any point and the same command
resumes it: steps already played are not played again.

A test says the program does what it is written to do; an `eval` says how
often the models get it right, and what that costs. It plays a workflow on
the real models for each case of a dataset, as many times as asked, and
scores each run:

```
eval "the desk sorts each message right" {
  cases from "evals/messages.json"
  run main(subject: case.subject, body: case.body) as support
  times 3
  answer go with approve
  score "kind": result.starts_with(case.kind) at least 90%
  score "a refund only when one is asked": result.contains("refund") == case.refund
}
```

```
$ leash eval examples/triage --parallel 4
eval "the desk sorts each message right": 8 case(s), 24 run(s) of `main`
  ended done                       24/24
  kind                             24/24  100.0%  (at least 90%: met)
  a refund only when one is asked  24/24  100.0%
  cost: 0.003401 USD in all; 24 model turns, 4536 tokens in (27860 read back, 5572 written to the cache), 3970 out
  time: 2.2 s a run
```

It exits with 1 when a score is under its `at least`, so it can hold a
program in CI; `--model` plays every agent on another model, to compare.

To choose between models, one eval can be played by several agents:
`against brain: [haiku, qwen35, lfm3]` hands each, in turn, to the
workflow's `brain: Agent` input, and the report is one table (scores, cost,
time, tokens a second) and the cheapest agent that holds every `at least`.
A model on this machine is loaded once for all its runs. An agent can also
say what its model holds and cannot do (`context: 4096`, `tools: none`): a
turn that cannot fit is not asked, and goes up to the agent behind it
(SPEC.md [§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), [§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)).

## The specification: tests and evals

<!-- spec:begin "9. Tests" intro level=3 -->

### 9. Tests: checking the whole loop inside the language

A `test` plays an entire run. The agents and the people are written in the
test; the engine is the real one: same plan, same `ensure`, same resumes, same
hooks. No model, no key, no network.

```
test "a note that is too long goes up to the owner" {
  run outreach(segment: Segment { name: "SMEs" }, n: 1) as owner
  given quota = { week: 120 }                       // the context
  tool fetch_page returns "The company has equipped 300 workshops."

  task find calls search_people(segment: segment.name) returns [ Lead { … } ]
  task write returns "…too long…"                   // what the agent does
       then returns "Hello {lead.name}"             // on the next attempt
  judge write returns true                          // what a `judge` of that task says

  answer write with provide "Hello Louis Garnier"   // what the person answers
  answer ok with approve
  answer ok with approve as finance who dana        // a named person of a role (§8, *Separation of duties*)
  clock "2026-03-02T10:00:00Z"                      // the run's clock stands here when it begins
  later 49h                                         // time goes by, if nobody answers
  cancel as owner "wrong customer"                  // the run is told to stop, where it waits

  expect done                                       // done | failed | waiting | cancelled | refused
  expect result.len == 1
  expect called archive_run
  expect event tool.denied in research
}
```

A team is tested the same way. `given` also sets one of the team's figures as
it stands when the run begins; an expectation reads the figures as the run
left them; `expect begun name` says a workflow was begun by a `spawn` or a
signal (it is put on record, not played: it is a run of its own, with tests of
its own); `expect emitted name` says the run said that signal, whoever listens
(a member of a workspace tests what it tells the others this way, [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)).

```
test "a spike begins the campaign, from where the team stands" {
  run watch() as owner
  given signups_this_week = 400
  task measure returns Stats { day: "Thursday", signups: 120, errors: 0 }
  expect done
  expect begun celebrate
  expect signups_this_week == 520
}
```

`returns … then returns …` is counted by attempts: the first for a task's
first attempt, the next for its second, the last for every attempt after.
Each item of a `for` and each round of a `repeat` begins the sequence again,
so a result refused once is refused once an item.

A task or a tool may have several lines, each with a `when`: the first whose
condition holds answers, and the line without one answers the rest. A
task's `when` reads what stands where the task runs (the loop's item,
`round`, `previous(...)`, what earlier steps made); a tool's reads the
call's arguments by name. A line with a `when` that never answered fails the
test: it would have let it pass by accident.

`answer` lines are given in the order written, each to the first open question
of that name. Questions open side by side (in a `parallel` loop) are taken in
the order of the plan, item 1 before item 2, whatever order their threads
reached them in: a test reads the same on every run.

```
task write when round == 1 returns "far too many words in this draft"
task write returns "a short draft"
task apply when step == "translate" && previous(out) == "short" returns "court"
tool fetch_page when url.contains("acme") returns "Acme makes anvils."
tool fetch_page returns "Some other page."
``` A `judge` is
scripted with `judge t returns true | false ["why"]`, and by judge with `judge
t by critic returns false "too long"`: a line that names a judge answers for it,
a line that names none for every judge of the task. Several lines for one judge
are its answers in turn, the last one for every question after; a task with a
`judge` and no such line fails there ("no judge answered"). A judge of a
cascade that says yes without being sure is `judge t by haiku returns true
unsure`; a task with `best of` takes one line of `task` for each candidate
it makes (over all its attempts) and a picker is scripted with `judge t by
expert picks 2 "why"` (the candidate's number among those that passed, from 1);
and `trusted t` (or `trusted t since 3`) says before the run that the sampled
checks of task `t` have their record already (and that so many runs have gone
by without being judged), so that a test can play a run that is passed over. `expect event` takes the journal's names: `task.done`,
`task.attempt_failed`, `task.failed`, `ensure.failed`, `ensure.passed`, `judge.voted`,
`judge.sampled`, `task.candidate`, `candidate.dropped`, `candidate.picked`,
`output.rejected`, `output.fixed`, `tool.called`, `tool.denied`,
`gate.blocked`, `notify.sent`, `branch.taken`, `memory.read`,
`memory.written`, `knowledge.retrieved`, `data.masked`, `data.denied`,
`spotlight.applied`. `expect told describe "text"` holds if the agent of task
`describe` was sent that text in its first message of any attempt. A judge of a
rubric is asked once for each criterion and answers its lines in turn, so a
rubric of three criteria takes three lines for each attempt, in the order
written.

A task whose agent has skills ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)) can be scripted to load one:
`task answer calls load_skill(name: "refund-policy") returns "..."` plays the
call for real from the program's skills, and `expect loaded refunds` and
`expect read refunds "references/windows.md"` hold if the run loaded that
skill, or read that file of it.

`leash test` plays them all. A test cannot pass by accident:

- it is refused at compile time if it names a task, a tool, an input, a step or
  an event that does not exist;
- it fails if a task ran without the test saying what it does, or if one of its
  answers was never asked for;
- a refused launch (role, inputs, context) is `refused`, not `failed`;
- `cancel as` is played like `later`, when the run waits on a person and the
  test has no answer left to give; a run that ended first fails the test,
  and a role that may not stop the workflow is refused at compile time.

<!-- spec:end -->

<!-- spec:begin "Evals: how often the models get it right" level=3 -->

### Evals: how often the models get it right

A test plays the run with the agents written in, and says the program does
what it is written to do. An `eval` plays it on the real models and
measures how often they get it right:

```
eval "the desk sorts each message right" {
  cases from "evals/messages.json"        // a JSON list, or one JSON value a line
  run main(subject: case.subject, body: case.body) as support
  times 3                                 // each case three times
  answer go with approve                  // what a person answers, as in a test
  score "kind": result.starts_with(case.kind) at least 90%
  score "a refund only when one is asked": result.contains("refund") == case.refund
}
```

- **`cases`**: `cases from "path"` reads a file beside the program (a JSON
  list, or one JSON value a line); `cases [ ... ]` writes them in place.
  Each is `case` where the eval reads it: in what the run is given, in what
  a person answers, and in the scores.
- **`answer`**: a run that asks a person is answered as the eval says, and
  goes on. A question's lines are given in order, the last again once they
  are used; a question no line answers fails the run.
- **`score`**: a condition read on `case` and `result`, the value the run
  returned. A run that did not end done holds no score. `at least N%` is
  the share of runs it must hold on.

`leash eval <program>` plays every eval (`--eval NAME` one of them),
`--times N` in place of what each says, `--parallel N` runs side by side.
For each score it says how many runs it held on; then what the runs cost
(money, where the agents give a `price`; tokens, read back and written to
the provider's cache apart) and how long a run took, how much of it the
models took and how fast they wrote; then each run that
missed, with why and the journal it left (under `.leash/evals/`, to read
with `leash status` or `leash explain`). It exits with 1 when a score is
under its `at least`. `--model MODEL` plays every agent reached over an API
on that model, to compare two on the same cases; `--out FILE` writes the
report as JSON. Played on Claude Haiku 5.5, the eval above held both scores
on its 24 runs and cost 0.0034 dollar.

The compiler holds an eval to what exists: its workflow and the workflow's
inputs, its role, the questions it answers, scores it names once, and
expressions that read `case` (and `result`, in a score) and nothing else.

#### One eval, several models: `against`

To choose between models, an eval says which agents it is played by, and the
same cases are played by each:

```
workflow main(only: Text, brain: Agent = care) -> Summary { agent: brain  … }

eval "the desk on each model" {
  against brain: [care, qwen35, lfm3, gemma4]   // `brain` takes each, in turn
  cases from "evals/threads.json"
  run main(only: case.thread) as owner          // `brain` is not given here
  times 3
  score "the right action": … at least 90%
  score "and nothing it must not": … at least 100%
}
```

`against input: [a, b, …]` names an input of the workflow of type `Agent` and
the agents it takes (two or more, each once, each an agent that needs nothing
handed to it). The compiler refuses an input that does not exist or is not
an `Agent`, one the `run` also gives, an agent that does not exist, and an
agent that takes inputs with no default.

The agents are played **one after the other**, all the runs of one (`--parallel`
side by side within it) and then the next. A model on this machine is loaded
once for all its runs and let go before the next is loaded, so a comparison
holds one model in memory at a time. The report is one table, a column for
each agent, then the choice (here two stand-in servers, one right twice and
one wrong once, the second the cheaper):

```
eval "which model sorts": 2 case(s), 4 run(s) of `classify`, `brain` one of: big, small
                    big           small
  model             big-one       small-one
  ended done        2/2           2/2
  the right label   2/2 100.0%    1/2 50.0% !
  cost              0.000300 USD  0.000030 USD
  tokens in / out   200 / 20      200 / 20
  time a run        0.1 s         0.0 s
  in the model      0.0 s a run   0.0 s a run
  tokens/s written  370.4         1111.1
  (! is under its `at least`)
choice: `big`: the only agent that holds every `at least`
missed by `small`:
  case 2 run 1: "the right label"  [.leash/evals/which-model-sorts/small/case2-run1.jsonl]
```

- **The choice.** Of the agents that hold every `at least`, the cheapest
  (money over all the runs); where no price tells them apart (local models
  have none), the fastest. It is said only when the eval says what good
  enough is: with no `at least` on any score, "nothing says what is good
  enough". With none that holds them, "no agent holds every `at least`".
  `fastest` and the agents that fit are in the JSON report.
- **Speed.** Each column has the time a run took, how much of it was in the
  models, and the tokens a second they wrote (what they wrote over the time
  of their turns). Measure speed with `--parallel 1`: runs side by side
  share one server and each is slower.
- **The exit status** is 0 when at least one agent holds every `at least`
  and 1 when none does. `--out` writes each agent's own report (the
  `scores`, `cost`, `played` of a plain eval) under `agents`, with `choice`.
- `leash eval --against qwen35,lfm3` plays the evals that have an `against`
  with these agents in place of the ones they name (with `--eval NAME`, that
  one, and it is an error if it has no `against`). Journals are kept apart,
  one folder an agent under `.leash/evals/`.
- A plain eval (no `against`) loads a local model once for all its runs,
  too, where it used to load it for each run.

What a run took in the models, and so how fast they wrote, is also in
`leash status` (`the models took 2.9 s (41 tokens/s written)`).

#### One eval, played with different values

The same eval is often wanted on several agents, or on several sets of
cases: the models of a comparison, a held-out file beside the tuning one.
Written once with inputs, as an agent or a workflow takes them, it is made
into each of its evals by one line:

```
eval desk(brain: Agent, emails: Text = "evals/threads.json", rounds: Int = 3) {
  cases from emails                        // an input, where a file is named
  run main(only: case.thread, brain: brain) as owner
  times rounds                             // or where the count is
  answer decide with provide "approve"
  score "the right action": result.handled.any(h => h.thread == case.thread) at least 90%
}

eval "on Qwen3 1.7B"                = desk(small)
eval "on Qwen3.5 2B, held-out"      = desk(qwen35, "evals/fresh.json")
eval "on Haiku, held-out, 5 rounds" = desk(care, "evals/fresh.json", rounds: 5)
```

- `eval name(inputs) { ... }`, named with a word, is a template: it is not
  played. `eval "title" = name(values)` is an eval, played, reported and
  asked for (`--eval "title"`) under its own title, exactly as if the template
  were written out with the values in it.
- Values are given in the order of the inputs, or by name, or the first ones
  in order and the rest by name; an input passed over keeps its default.
  An input with no default must be given.
- An input stands wherever a value is read in the template: the inputs of
  the run, an answer, a score, `cases [ ... ]`. Where a lambda or a pattern
  names the same word again, the name is the lambda's own. `cases from
  input` and `times input` take their value written out (a path, a whole
  number), because the cases are read before anything is played.
- `case` and `result` cannot be inputs: an eval reads them on its own.
- A template's name is the program's: two files may not both declare one,
  and a file may use a template of another.
- What is wrong with the made eval is said at the line that makes it, as for
  any eval: a workflow that does not exist, a score that names a stranger. A
  template nothing makes is not checked.

<!-- spec:end -->

<!-- spec:begin "Live scoring" level=3 -->

### Live scoring: `eval live`

An `eval` plays the program on cases the owner chose. What the program really
does, on the runs customers started, is read from their journals, by a judge,
on a share of the runs that finish:

```
eval live "tone" sample 10% {
  workflow support                  // only the runs of this workflow (all, without)
  judge referee                     // an agent of the program: the only model called
  score "polite": "The reply is polite and promises no refund" at least 90%
  score "on topic": "The reply answers what the customer asked"
}
```

- *Which runs.* A run is in the share when the hash of the eval's name and
  the run's id falls under the percentage: nothing else decides, so the same
  runs are in it whenever, and by whichever process, it is asked. A run counts
  once it has ended `done` (a failed or cancelled run has no result to
  judge), in the folder given with `--runs` (`runs` by default).
- *What the judge is shown.* The run's workflow, the inputs it was given, the
  calls it made to tools (the first thirty, with their arguments) and the result
  it returned, read from its journal. For each `score` it is asked its
  criterion and says yes or no, as an `ensure judge` does; no answer is
  recorded as such and is not a no.
- *The judge's journal.* The judge is the only model call, and it is written
  down as a journal of its own, `scores/<eval>/<run>.jsonl` beside the runs
  (chained, and signed where the policy signs journals, [§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)): its turns, its
  tokens and money, and each verdict. The run's own journal is only read. A
  run scored is not scored again, a judge cut short goes on from the
  criterion it was at, and `keep journals` and `redact` of the policy apply to
  these journals as to any.
- *Doing it.* `leash score <program> [--runs DIR] [--eval NAME]` scores the
  runs in the share that have not been scored. `leash serve` does the same
  every thirty seconds, for a program that has an `eval live`.
- *Reading it.* `leash scores <program> [--runs DIR] [--format json]` says, for
  each eval, how many runs have finished, how many are in the share, how many
  are scored and how many wait; for each score how many runs it held on and the
  rate; the latest misses, with their journals; and what the judge cost.
  It exits 1 when a score is under its `at least`, so that a schedule or a
  monitor can say so.
- *The compiler holds it to what exists:* a workflow and an agent of the
  program, a share above 0% and up to 100%, scores named once, and a `judge`
  and at least one `score`.

An `eval live` scores runs after the fact; it changes none of them, and
no run waits for it.

<!-- spec:end -->

<!-- spec:begin "Which steps the small model holds" level=3 -->

### Which steps the small model holds

`leash steps <program> [--runs DIR] [--since 7d] [--workflow NAME] [--json yes]`
reads the journals of finished runs and says, for each task (a *step*), whether
the agent it is written for holds it alone, or whether a judge, a retry or an
`escalate to` is what gets it through. It only reads: no model is called, and
a journal that is hash-chained or signed ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) reads as any other.

- *What counts.* The runs of the program's workflows under `--runs` (`runs` by
  default), optionally those begun within `--since` (`90m`, `12h`, `7d`) and of
  `--workflow`. A task in a loop is one step, whatever the item. A task that
  has neither finished nor failed (its run is waiting) is counted as open and
  left out of the rates.
- *Versions.* A journal belongs to the version of the program it ran on
  ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)), its latest one if it was migrated. Runs of another version are never
  mixed into a table: by default only the program's own version is counted and
  the others are said to be left out; `--all-versions yes` gives each version a
  table of its own.
- *Per step.* Runs and executions; attempts per execution (mean, p50, p90,
  nearest rank); the first-try pass rate (the first attempt passed, with no
  agent change); the `ensure`s that refused, most first, named by their `else`
  words and their text; judge turns, how many said no and the commonest
  reasons; how many executions went up to another agent and from which agent the
  kept result came (`by` of `task.done`); tokens, money (per currency) and turns
  for each agent in each role (`producer`: the task's own agent, `escalation`:
  an agent it was handed up to, `judge`); and time (wall, and in models and
  tools).
- *Judges.* A judge's turn is an `agent.turn` with `judge: true` and its
  `verdict`, and counts as the agent named in its `agent` when it has one, else
  the agent that took the attempt. Its reason for a no is the turn's `reason`
  when it has one, else the `why` of the `ensure.failed` that follows it.
  Several judge turns before one `ensure` event (a quorum) are each counted.
- *Sampling and candidates.* A step whose judge is sampled ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)) says how many
  runs were judged and how many were passed over (`judge.sampled`). A step with
  `best of` ([§4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)) says how many candidates were made (`task.candidate`), how many
  the checks dropped (`candidate.dropped`) and how many picks were asked; a
  picker's turns are counted in the role `picker`, not as a judge's, and its
  money is its own.
- *The verdict.* `small model holds` when the first-try pass rate is at least
  `--holds-first-try` (80) percent and the escalation rate at most
  `--holds-escalation` (10); `hand to the big model` when the escalation rate
  is at least `--hand-over-escalation` (50) or the first-try pass rate is under
  `--hand-over-first-try` (30); `needs the judge` between the two (it gets
  there by its retries, its judges or the odd escalation); and `too few runs`
  under `--min-runs` (5) executions. The thresholds are percentages.
- *`--json yes`* prints the same as one JSON document: `versions`, each with
  its `steps`, and `skipped_versions`.

<!-- spec:end -->

<!-- spec:begin "What the checks would let through" level=3 -->

### What the checks would let through

A test hands a task a right result. After the tests, `leash test` makes
wrong ones from it and plays each against the task's type, its `fix`, the
engine's own refusals ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)) and every `ensure` that is a computation. No
model is asked.

| Wrong result | What is put in the text's place |
|---|---|
| an input given back | each text the task read, one after the other |
| an answer beside the point | "I'm sorry, I can't help with that." |
| its first word alone | when the right text has four words or more |
| the same said over and over | the right text, repeated to a thousand words |

Each text of a result is tried on its own (`lead.reason`,
`outline.parts[].title`); a choice, a number, and what a model that hears,
speaks or draws hands in are not. What got through is said once a task:

```
$ leash test examples/welcome          # before `ensure note.words >= 8`
ok    a note that is too long is refused, then accepted  (18 events)
1 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  welcome/draft
      `note` would pass as its input `name` given back (Ana)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

A text that takes both the answer beside the point and the thousand words is
read by nothing: "nothing computed reads what `lead.company` says". A task that has a `judge` or a `check` is said apart ("held by a
`judge` or a `check` alone"): a model or a tool is asked there, and is not
played in a test.

| | |
|---|---|
| `leash test` | says them, and ends as the tests do |
| `--holes fail` | ends in failure when a hole is open that no `judge` or `check` stands behind: for a program that means to have none |
| `--holes off` | says nothing of them |
| `--holes ask` | asks each judge for real |

`--holes ask` needs the judge's model (its key, or its server on this
machine). Each wrong result a judge alone stands against is put to it three
times, and so is the right result the test hands in, with the question as
this run's values make it:

```
$ leash test examples/studio --holes ask
...
a judge that says no to the result its own test hands in:
  main/answer
      no 1 time(s) in 3 to Of course, Friday works well for me! (each such no costs a try)

held by its judge (no, 3 times in 3):
  main/answer
      `reply`: an answer beside the point (I'm sorry, I can't help with that.)
```

It ends in failure when a judge said yes to a wrong result, or never said
yes to the right one. A no now and then to the right result costs a try and
lets nothing through: it is said, and is no failure.

What this does not see: an `ensure` of the workflow, which is played once
the tasks are done; a `check`, whose tool is not called; a way of being
wrong that is none of the four. No hole said is not a proof that there is
none, and a text with no hole is not thereby true: it is a text the checks
read.

<!-- spec:end -->
