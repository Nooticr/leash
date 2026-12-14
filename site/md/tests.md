## Tests and evals

A test plays a whole run with no model and no network. An eval plays it on real models and counts how often they get it right.

### test

The agents and the people are written in the test. The engine is the real one: same plan, same `ensure`, same resumes, same hooks.

_examples/welcome_

```leash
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

```sh
leash test examples/welcome
# ok    a note that is too long is refused, then accepted  (20 events)
# 1 test(s), 0 failed
```

- `task NAME returns …`: What the agent hands in. `then returns …` is the next attempt.
- `tool NAME returns …`: What a tool answers. A `when` picks a line by the call's arguments.
- `answer ask with approve`: What the person answers.
- `later 49h`: Time goes by, when nobody answers.
- `signal name(…)`: Sends the signal while the run waits.
- `given quota = {…}`: The context, a team figure, or a note as an earlier run left it.
- `expect done`: `done`, `failed`, `waiting`, `cancelled` or `refused`. Also `expect result …`, `expect called tool`, `expect event ensure.failed in step`, `expect begun workflow`.

A test cannot pass by accident. It is refused at compile time if it names a task, tool, input or step that does not exist, and it fails if a task ran without the test saying what it does, or if one of its answers was never asked for.

### eval

An `eval` plays a workflow on the real models for each case of a dataset, as many times as asked, and scores each run.

_examples/triage_

```leash
eval "the desk sorts each message right" {
  cases from "evals/messages.json"
  run main(subject: case.subject, body: case.body) as support
  times 3
  answer go with approve
  score "kind": result.starts_with(case.kind) at least 90%
  score "a refund only when one is asked": result.contains("refund") == case.refund
}
```

_output_

```text
$ leash eval examples/triage --parallel 4
eval "the desk sorts each message right": 8 case(s), 24 run(s) of `main`
  ended done                       24/24
  kind                             24/24  100.0%  (at least 90%: met)
  a refund only when one is asked  24/24  100.0%
  cost: 0.003401 USD in all; 24 model turns, 4536 tokens in, 3970 out
  time: 2.2 s a run
```

It exits with 1 when a score is under its `at least`, so it can hold a program in CI. `--model` plays every agent on another model, to compare.

### The same work on several models

An eval can be a template over an agent. `against brain: [haiku, qwen35, lfm3]` hands each, in turn, to the workflow's `brain: Agent` input, and the report is one table of scores, cost, time, and tokens a second, with the cheapest agent that holds every `at least`.

_examples/variants_

```leash
eval desk(brain: Agent, rounds: Int = 3) {
  cases [ { message: "Charged twice for May", kind: "billing" } ]
  run sort(message: case.message, brain: brain) as owner
  times rounds
  score "the kind": result == case.kind at least 90%
}

eval "on Haiku"      = desk(haiku)
eval "on Qwen3 1.7B" = desk(qwen)
eval "on Opus, once" = desk(opus, rounds: 1)
```
