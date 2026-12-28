# Evals

A test answers for the models, so it cannot tell you whether a model is any
good at the job. An eval asks the real models. It plays a workflow once for
each case of a dataset, as many times as you say, scores every run with
conditions you write, and reports how often each score held, what the runs
cost and how long they took. With `at least`, it also says whether that is
good enough, and its exit status makes it a gate.

This section evaluates one task of the support desk from
[Tests](ch14-01-tests.md): sorting a customer's message into a refund, a
question or something else. It is the decision everything else in the desk
rests on, and the one you would want to measure before handing it to a
cheaper model.

## A first eval

The workflow under evaluation is the desk's first step on its own, with its
agent taken as an input (`brain: Agent`) so that an eval can swap it later.

*Listing 14-6: the sorting step and an eval of it (sorter/main.leash)*

```leash
use roles { owner, support }

agent big {
  provider:   openai
  url:        "http://127.0.0.1:18555/v1"
  model:      "big-one"
  tool_calls: json
  price { input: "1.00" output: "5.00" currency: USD }
}

agent small from big {
  model: "small-one"
  price { input: "0.10" output: "0.50" currency: USD }
}

type Kind = "refund" | "question" | "other"

workflow sort_one(message: Text, brain: Agent = big) -> Kind {
  agent: brain
  access { run: [support, owner] }
  on fail { retry 1  notify owner "No kind for: {message}"  abort }

  kind: Kind = task sort {
    goal:      "What does this customer want? {message}"
    unchecked: ok
  }
  return kind
}

eval "each message is sorted right" {
  cases from "evals/messages.json"
  run sort_one(message: case.message) as support
  times 2
  score "the right kind": result == case.kind at least 90%
  score "a refund is never missed": case.kind != "refund" || result == "refund"
}
```

The two agents speak to a server on this machine that speaks OpenAI's
protocol. For this chapter that server is a stand-in written for the book:
`big-one` sorts every message right, `small-one` calls every message a
question. They make the reports below easy to read; a real model is played
the same way (see [Models on your own hardware](ch16-03-hardware.md)). The
prices are made up for the example.

The cases are a JSON file beside the program, one object for each case,
with the input and what the right answer is:

*Listing 14-7: the cases (sorter/evals/messages.json)*

```json
[
  {"message": "The lamp came broken, I want my money back.", "kind": "refund"},
  {"message": "When does order A-17 ship?", "kind": "question"},
  {"message": "Please refund the second candle, it never came.", "kind": "refund"},
  {"message": "Your shop is lovely.", "kind": "other"}
]
```

`leash eval` plays every eval of the program:

```bash
leash eval . --parallel 4
```

```text
eval "each message is sorted right"
  case 1 run 1: done, 2/2 scores held, 0 s
  case 2 run 1: done, 2/2 scores held, 0 s
  case 4 run 1: done, 2/2 scores held, 0 s
  case 3 run 1: done, 2/2 scores held, 0 s
  case 2 run 2: done, 2/2 scores held, 0 s
  case 1 run 2: done, 2/2 scores held, 0 s
  case 4 run 2: done, 2/2 scores held, 0 s
  case 3 run 2: done, 2/2 scores held, 0 s
eval "each message is sorted right": 4 case(s), 8 run(s) of `sort_one`
  ended done                8/8
  the right kind            8/8  100.0%  (at least 90%: met)
  a refund is never missed  8/8  100.0%
  cost: 0.001200 USD in all; 8 model turns, 800 tokens in (0 read back, 0 written to the cache), 80 out
  time: 0.1 s a run, the models 0.1 a run of it (0.5 s (174.3 tokens/s written) in all)
```

Four cases, two times each: eight runs, four side by side. Each line of the
first block is one run as it ends. Then the report, which the next part of
this section reads line by line.

## The form of an eval

```leash,fragment
eval "<title>" {
  cases from "<file.json>"   |   cases [<value>, ...]   |   cases from run <workflow>(...)
  run <workflow>(<input>: <value>, ...) as <role>
  [times <N>]
  [answer <question> with <choice> [<value>]]
  [run <workflow>(<input>: <value>, ...) -> <name>]
  score "<name>": <condition> [at least <N>%] [because <text>]
  score "<name>": <number> [at least <N> | at most <N>] [because <text>]
  ...
}
```

- **`eval "..."`** is the title, printed in the report and used to pick
  one eval with `--eval "..."`.
- **`cases`** are the data. `cases from "path"` reads a file beside the
  program: a JSON list, or one JSON value a line. `cases [ ... ]` writes
  them in the program. In every other line, `case` is the case being played,
  so `case.message` and `case.kind` read its fields. A folder of runs is a
  list of cases too: see [Runs already played as cases](#runs-already-played-as-cases).
  So is what a workflow gives: see [Cases from a database or a service](#cases-from-a-database-or-a-service).
  A case with a field `id` is called by it in the report.
- **`run`** is the run each case begins, as in a test: a workflow, its
  inputs (read from `case`), the role.
- **`times N`** plays each case N times. A model does not answer the same
  way twice, and a score held once in one run says little. Two is the
  least that shows variation; three is common.
- **`answer`** says what a person answers when a run asks one, as a test's
  `answer` line does. The lines of one question are given in order, the
  last again once they are used; a question with no line fails the run.
  The sorter asks nobody; the care desk below answers its owner's question
  with `answer decide with provide "approve"`.
- **`score "name": condition`** is read on each run that ended `done`.
  `result` is the value the run returned, `case` the case. A run that did
  not end `done` holds no score. `at least N%` is the share of runs the
  score must hold on. A score may also be a number, and a second `run` may
  work it out: see [A number, or a judge's opinion](#a-number-or-a-judges-opinion).

The two scores above say different things on purpose. "The right kind"
asks for exact answers. "A refund is never missed" holds when the message
was not a refund, or when it was and the model said so: it is the mistake
that costs the shop a customer, measured on its own.

The compiler holds an eval to what exists: its workflow and that workflow's
inputs, its role, the questions it answers, score names used once, the
functions a score calls, and conditions that read `case`, `result` and what
a second `run` said, and nothing else. A score is a yes or no, or a number.

## Reading the report

The report of Listing 14-6, line by line:

- **`4 case(s), 8 run(s) of sort_one`**: what was played.
- **`ended done 8/8`**: runs that ended `done`. A run that failed (a task
  out of attempts, a model that did not answer) is counted here and holds no
  score.
- **One line a score**: how many runs it held on, the share, and, for a
  score with `at least`, whether the bar is `met`.
- **`cost`**: the money, for agents that have a `price`, in their currency;
  then the model turns and the tokens: in, read back from the provider's
  cache and written to it (counted apart, since they are priced apart), and
  out.
- **`time`**: how long a run took, how much of that was in the models, and
  how fast they wrote (tokens out over the time of their turns).

Now play the same eval with every agent on the small model. `--model` swaps
the model of every agent reached over an API, for one invocation:

```bash
leash eval . --model small-one --parallel 1 --out report.json
```

```text
eval "each message is sorted right"
  case 1 run 1: done, 0/2 scores held, 0 s
  case 2 run 1: done, 2/2 scores held, 0 s
  case 3 run 1: done, 0/2 scores held, 0 s
  case 4 run 1: done, 1/2 scores held, 0 s
  case 1 run 2: done, 0/2 scores held, 0 s
  case 2 run 2: done, 2/2 scores held, 0 s
  case 3 run 2: done, 0/2 scores held, 0 s
  case 4 run 2: done, 1/2 scores held, 0 s
eval "each message is sorted right": 4 case(s), 8 run(s) of `sort_one`
  ended done                8/8
  the right kind            2/8  25.0%  (at least 90%: NOT MET)
  a refund is never missed  4/8  50.0%
  cost: 0.000120 USD in all; 8 model turns, 800 tokens in (0 read back, 0 written to the cache), 80 out
  time: 0.1 s a run, the models 0.1 a run of it (0.5 s (177 tokens/s written) in all)
missed:
  case 1 run 1: "the right kind", "a refund is never missed"  [.leash/evals/each-message-is-sorted-right/case1-run1.jsonl]
  case 1 run 2: "the right kind", "a refund is never missed"  [.leash/evals/each-message-is-sorted-right/case1-run2.jsonl]
  case 3 run 1: "the right kind", "a refund is never missed"  [.leash/evals/each-message-is-sorted-right/case3-run1.jsonl]
  case 3 run 2: "the right kind", "a refund is never missed"  [.leash/evals/each-message-is-sorted-right/case3-run2.jsonl]
  case 4 run 1: "the right kind"  [.leash/evals/each-message-is-sorted-right/case4-run1.jsonl]
  case 4 run 2: "the right kind"  [.leash/evals/each-message-is-sorted-right/case4-run2.jsonl]
```

(The journals' paths are printed whole; they are shortened here.)

Three things are new. The bar is `NOT MET`. A list of **missed** runs
follows, each with the scores it missed and the journal it left. And the
command exits with 1, which fails a CI step. Note also that the money fell
tenfold: the price goes with the model, so an agent put on `small-one` is
counted at the price of `small`, the agent of the program that is on
`small-one` already. Where no agent of the program is on that model with a
`price`, its money is not counted, and the command says so.

Every run of an eval is a real run with a real journal, kept under
`.leash/evals/<eval>/`. When a score misses, read the run:

```bash
leash status .leash/evals/each-message-is-sorted-right/case1-run1.jsonl .
```

```text
plan 89c88a33d402   run: done   8 event(s)
version: the newest
cost: 1 model turn(s), 100 tokens in, 10 out, 0 tool call(s), 0 attempt(s) refused, 0.1s busy
      0.000150 USD
      the models took 0.1 s (158.7 tokens/s written)
1              ✓ sort_one  done
1.1              ✓ sort  done
```

The run ended `done`: nothing in the program refused the small model's
answer, because `"question"` is a valid `Kind`. That is what an eval is for:
a wrong answer of the right type is invisible to every check, and visible
only against a case whose answer you know.

`--out report.json` writes the same report as JSON: `scores` (each with
`held`, `of`, `share`, `at_least`, `met`), `cost`, `seconds_a_run`, and
`played`, every run with its case, state, result, missed scores, cost and
journal.

## A number, or a judge's opinion

Some answers are not right or wrong. A reply to a customer can leave a part
out, or say it in too many words. Two things measure that: a score that is a
number, and a workflow that reads each run and says what it thinks of it.

*Listing 14-7a: replies read by a judge, three times each (replies/main.leash)*

```leash
use roles { owner }

agent writer {
  provider:   openai
  url:        "http://127.0.0.1:18555/v1"
  model:      "big-one"
  tool_calls: json
  price { input: "1.00" output: "5.00" currency: USD }
}

agent judge from writer {
  model: "judge-one"
  price { input: "0.10" output: "0.50" currency: USD }
}

type Mark { points: Int, why: Text }

workflow reply(question: Text) -> Text {
  agent: writer
  on fail { retry 1  notify owner "No answer to: {question}"  abort }
  task answer -> text: Text {
    goal: "Answer in one sentence: {question}"
    ensure !text.is_blank
  }
  return text
}

workflow graded(answer: Text untrusted, want: Text) -> Number {
  agent: judge
  on fail { retry 1  notify owner "No marks"  abort }
  let marks = for n in range(1, 3) parallel 3 {
    task read -> mark: Mark {
      goal: "From 0 to 10, how much of what is wanted does the answer say? Wanted: {want}. The answer: {answer}"
      ensure mark.points >= 0 && mark.points <= 10
    }
    yield mark.points / 10.0
  }
  return marks.average ?? 0
}

eval "answers say what they should" {
  cases [
    { question: "Can I send a candle back?", want: "yes, within 30 days, unused" },
    { question: "Do you ship to Norway?", want: "yes, in 5 to 8 days, and duty is paid by the buyer" },
  ]
  run reply(question: case.question) as owner
  run graded(answer: result, want: case.want) -> close
  score "close": close at least 0.8
  score "never far off": close >= 0.5 at least 100%
  score "short": result.words at most 20
}
```

- **`run graded(...) -> close`** plays a second workflow on each run that
  ended `done`. It is given what the run gave (`result`) and the case, and
  what it returns is called `close` in the lines below it. Any workflow of
  the program will do. This one asks a model three times and takes the
  average, since a judge does not say the same thing twice either. Several
  judges are several tasks, and the program puts their marks together as it
  likes.
- **`score "close": close at least 0.8`** is a number. Its bar has no `%`: it
  is what the score must come to on average. `at most` is the other way
  round.
- **`score "never far off": close >= 0.5 at least 100%`** reads the same
  number and makes a yes or no of it. The judge is asked once for both.
- `answer` is `Text untrusted`: the reply may hold text from outside, and
  the judge is told to read it as data
  ([Text from outside](ch08-02-untrusted.md)).

```bash
leash eval .
```

```text
eval "answers say what they should"
  case 1 run 1: done, 3/3 scores held, 0 s
  case 2 run 1: done, 2/3 scores held, 0 s
eval "answers say what they should": 2 case(s), 2 run(s) of `reply`
  ended done     2/2
  close          0.7833 on average, 0.6 to 0.9667  (at least 0.8: NOT MET)
  never far off  2/2  100.0%  (at least 100%: met)
  short          12.0 on average, 10.0 to 14.0  (at most 20: met)
  cost: 0.000300 USD in all; 2 model turns, 200 tokens in (0 read back, 0 written to the cache), 20 out
  what says how good they are: 0.000090 USD in all; 6 model turns, 600 tokens in (0 read back, 0 written to the cache), 60 out
  time: 0.1 s a run, the models 0.1 a run of it (0.1 s (192.3 tokens/s written) in all)
missed:
  case 2 run 1: "close" (0.6)  [.leash/evals/answers-say-what-they-should/case2-run1.jsonl]
```

The line of a number says its average and how far it goes. A run under the
bar is listed as missed, with its number, even where the average is good
enough. What the judge cost has a line of its own, so that `cost` stays what
the workflow costs.

The judge's own run is kept beside the run it read:
`case2-run1.close.jsonl` holds each mark and why. In the JSON report, each
run in `played` has `scores` (what each came to) and `said` (what each second
workflow returned).

A judge that fails leaves its run without a number, and then the bar is not
met: the average of the others would hide it. To say what stands for a mark
that never came, let its task be skipped: `task read -> mark: Mark? { ...
on fail { retry 1  skip } }`, then `mark?.points ?? 0`. To allow for some
failures, make it a yes or no: `close >= 0.8 at least 95%`.

## Runs already played as cases

The best cases are the ones real people sent. `cases from` a folder reads the
runs in it:

```leash,fragment
eval "as before" {
  cases from "runs"
  run sort_one(message: case.inputs.message) as support
  score "the same": result == case.result at least 95%
}
```

Each run of the eval's own workflow that ended `done` is a case, the oldest
first. `case.inputs` is what it was given, `case.result` what it gave, and
`case.run` its id. This eval says how often a changed prompt, or another
model, gives what the program gives today. The runs in the folder are read
and never touched.

## Cases from a database or a service

`cases from run` plays a workflow of the program and takes the list it returns
as the cases. The workflow asks a database, an API or an MCP server, as any
other does.

*Listing 14-7b: the desk's own questions, and why each mark was given (desk/main.leash)*

```leash
use roles { owner }

agent writer {
  provider:   openai
  url:        "http://127.0.0.1:18555/v1"
  model:      "big-one"
  tool_calls: json
  price { input: "1.00" output: "5.00" currency: USD }
}

agent judge from writer {
  model:      "judge-one"
  concurrent: 2
  price { input: "0.10" output: "0.50" currency: USD }
}

type Example { id: Text, question: Text, want: Text }
type Mark { points: Int, why: Text }

db desk {
  url:    "sqlite:desk.db"
  tenant: none
  tool examples(topic: Text) -> List<Example>
    sql "select id, question, want from examples where topic = {topic} order by id"
    "The questions the desk has a good answer to."
}

workflow examples_of(topic: Text) -> List<Example> {
  call examples(topic: topic) -> found: List<Example>
  return found
}

workflow reply(question: Text) -> Text {
  agent: writer
  on fail { retry 1  notify owner "No answer to: {question}"  abort }
  task answer -> text: Text {
    goal: "Answer in one sentence: {question}"
    ensure !text.is_blank
  }
  return text
}

workflow graded(answer: Text untrusted, want: Text) -> Mark {
  agent: judge
  on fail { retry 1  notify owner "No mark"  abort }
  task read -> mark: Mark {
    goal: "From 0 to 10, how much of what is wanted does the answer say? Wanted: {want}. The answer: {answer}"
    ensure mark.points >= 0 && mark.points <= 10
  }
  return mark
}

eval "answers say what they should" {
  cases from run examples_of(topic: "orders")
  run reply(question: case.question) as owner
  run graded(answer: result, want: case.want) -> close
  score "close": close.points at least 8 because close.why
  score "short": result.words at most 20
}
```

```bash
leash eval .
```

```text
eval "answers say what they should"
  case 1 (norway) run 1: done, 1/2 scores held, 0 s
  case 2 (return) run 1: done, 2/2 scores held, 0 s
eval "answers say what they should": 2 case(s), 2 run(s) of `reply`
  ended done  2/2
  close       7.0 on average, 5.0 to 9.0  (at least 8: NOT MET)
  short       9.0 on average, 8.0 to 10.0  (at most 20: met)
  cost: 0.000300 USD in all; 2 model turns, 200 tokens in (0 read back, 0 written to the cache), 20 out
  what says how good they are: 0.000030 USD in all; 2 model turns, 200 tokens in (0 read back, 0 written to the cache), 20 out
  time: 0.0 s a run, the models 0.0 a run of it (0.1 s (241 tokens/s written) in all)
missed:
  case 1 (norway) run 1: "close" (5: it does not say who pays the duty)  [.leash/evals/answers-say-what-they-should/case1-run1.jsonl]
```

(The journal's path is shortened here.)

- **`cases from run examples_of(topic: "orders")`** is played once, before
  the runs, as the eval's role or as its own (`cases from run ... as clerk`).
  It returns a list, `-> List<Example>`, so the compiler knows the fields of
  `case`: `case.wants` is refused. A workflow that fails, waits or asks
  somebody gives no cases, and the eval says why. What it returned is kept in
  `cases.json`, beside the runs, and the workflow's journal in `cases.jsonl`.
  Copy `cases.json` into the program to play the same cases again.
- **`(norway)`** is the `id` of the case. `--case norway` plays that one
  alone, `--case norway,return` two of them. A case with no `id` is known by
  its number.
- **`because close.why`** says why a score came to what it did, in the
  judge's own words here. It is printed for a run that missed, and kept for
  every run in the report.
- **`concurrent: 2`** in the judge is how many requests to it may be under
  way at once. `--parallel` counts runs, and a run may ask several things of
  a judge side by side: this setting holds for all of them together. One
  more waits its turn, and that wait is not counted as the model's time
  ([Settings](ch05-01-declaring.md#settings)).

## What each score took

`--out` writes the report to a file. In the JSON, each run in `played` has
`measures`: for each workflow that says something of the run, its `cost`
(tokens, model turns, money, `failed_tries`), its `seconds` and its
`journal`. Each score names those it is worked out from in `reads`.

A name that ends in `.csv` gives a table for a spreadsheet, a row for each
score of each run:

```bash
leash eval . --case norway --out report.csv
```

| Column | What it holds |
|---|---|
| `eval`, `agent` | the eval, and the agent of an `against` |
| `case`, `id`, `run`, `state` | the case's number and its `id`, which time it was played, how the run ended |
| `score`, `value`, `held`, `why` | the score, what it came to, whether it held, and why |
| `seconds`, `model_turns`, `input_tokens`, `output_tokens`, `money`, `failed_tries` | what it took to say so; empty for a score that no second workflow works out |
| `run_seconds` ... `run_failed_tries` | the same for the run itself |
| `journal` | where the run is kept |

`failed_tries` counts the attempts of a task that failed and were made again.
A text that begins with `=`, `+`, `-` or `@` has a `'` put before it, so that
a spreadsheet shows it and does not work it out.

## Several models side by side: `against`

To choose between models, one eval can be played by several agents. Add it
to Listing 14-6:

```leash,fragment
eval "which model sorts" {
  against brain: [big, small]
  cases from "evals/messages.json"
  run sort_one(message: case.message) as support
  times 2
  score "the right kind": result == case.kind at least 90%
  score "a refund is never missed": case.kind != "refund" || result == "refund"
}
```

`against brain: [big, small]` names an input of the workflow whose type is
`Agent`, and the agents it takes, each in turn. The `run` line does not give
`brain`: `against` does. The agents are played one after the other (with
`--parallel`, the runs of one agent side by side), so a model on this
machine is loaded once for all its runs and let go before the next.

```bash
leash eval . --eval "which model sorts" --parallel 1
```

```text
eval "which model sorts": 4 case(s), 16 run(s) of `sort_one`, `brain` one of: big, small
                            big           small
  model                     big-one       small-one
  ended done                8/8           8/8
  the right kind            8/8 100.0%    2/8 25.0% !
  a refund is never missed  8/8 100.0%    4/8 50.0%
  cost                      0.001200 USD  0.000120 USD
  tokens in / out           800 / 80      800 / 80
  time a run                0.1 s         0.1 s
  in the model              0.1 s a run   0.1 s a run
  tokens/s written          186.5         179.4
  (! is under its `at least`)
choice: `big`: the only agent that holds every `at least`
missed by `small`:
  case 1 run 1: "the right kind", "a refund is never missed"  [.leash/evals/which-model-sorts/small/case1-run1.jsonl]
  case 1 run 2: "the right kind", "a refund is never missed"  [.leash/evals/which-model-sorts/small/case1-run2.jsonl]
  case 3 run 1: "the right kind", "a refund is never missed"  [.leash/evals/which-model-sorts/small/case3-run1.jsonl]
  case 3 run 2: "the right kind", "a refund is never missed"  [.leash/evals/which-model-sorts/small/case3-run2.jsonl]
  case 4 run 1: "the right kind"  [.leash/evals/which-model-sorts/small/case4-run1.jsonl]
  case 4 run 2: "the right kind"  [.leash/evals/which-model-sorts/small/case4-run2.jsonl]
```

(The sixteen lines of runs before the table are left out.)

The report is one table, a column for each agent, and then the **choice**:
of the agents that hold every `at least`, the cheapest over all its runs;
where no price tells them apart (local models have none), the fastest. Here
`small` is ten times cheaper and misses its bar, so `big` is chosen. With no
`at least` on any score, the report says "nothing says what is good
enough"; with no agent holding them all, "no agent holds every `at
least`". The exit status is 0 when at least one agent holds every bar.

Measure speed with `--parallel 1`, as here: runs side by side share one
server and each is slower. `leash eval --against big,small` plays the evals
that have an `against` with those agents in place of the ones they name.

The compiler refuses an `against` input that is not an `Agent`, an agent
that does not exist or needs inputs, and an input the `run` gives as well:

*Listing 14-8: an input given twice*

```leash,fails
use roles { owner, support }

agent big {
  provider:   openai
  url:        "http://127.0.0.1:18555/v1"
  model:      "big-one"
  tool_calls: json
}

agent small from big { model: "small-one" }

type Kind = "refund" | "question" | "other"

workflow sort_one(message: Text, brain: Agent = big) -> Kind {
  agent: brain
  access { run: [support, owner] }
  on fail { retry 1  notify owner "No kind for: {message}"  abort }
  kind: Kind = task sort {
    goal:      "What does this customer want? {message}"
    unchecked: ok
  }
  return kind
}

eval "which model sorts" {
  against brain: [big, small]
  cases [{ message: "Money back, please.", kind: "refund" }]
  run sort_one(message: case.message, brain: big) as support
  score "the right kind": result == case.kind at least 90%
}
```

```text
main.leash:26:11: eval "which model sorts": `brain` is given by `against`; take it out of `run`
      26 |   against brain: [big, small]
         |           ^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

## One eval, written once: templates

The same eval is often wanted on several agents and several sets of cases:
the cases you tuned the prompts on, and a held-out file you did not, so that
a score is not only a measure of how well you fitted the first file. Write
the eval once with inputs, as a workflow takes them, and make each eval from
it with one line:

*Listing 14-9: an eval template and three evals made from it (sorter/main.leash)*

```leash
use roles { owner, support }

agent big {
  provider:   openai
  url:        "http://127.0.0.1:18555/v1"
  model:      "big-one"
  tool_calls: json
  price { input: "1.00" output: "5.00" currency: USD }
}

agent small from big {
  model: "small-one"
  price { input: "0.10" output: "0.50" currency: USD }
}

type Kind = "refund" | "question" | "other"

workflow sort_one(message: Text, brain: Agent = big) -> Kind {
  agent: brain
  access { run: [support, owner] }
  on fail { retry 1  notify owner "No kind for: {message}"  abort }

  kind: Kind = task sort {
    goal:      "What does this customer want? {message}"
    unchecked: ok
  }
  return kind
}

eval sorting(brain: Agent, messages: Text = "evals/messages.json", rounds: Int = 2) {
  cases from messages
  run sort_one(message: case.message, brain: brain) as support
  times rounds
  score "the right kind": result == case.kind at least 90%
  score "a refund is never missed": case.kind != "refund" || result == "refund"
}

eval "on the big model"                 = sorting(big)
eval "on the small model, held out"     = sorting(small, "evals/fresh.json")
eval "on the big model, held out, 5 rounds" = sorting(big, "evals/fresh.json", rounds: 5)
```

- **`eval sorting(...) { ... }`**, named with a word instead of a title, is
  a **template**. It is not played; it is checked when an eval is made from
  it.
- **`eval "title" = sorting(values)`** makes an eval, played and reported
  under its own title, exactly as if the template were written out with
  those values in place.
- Values are given in the order of the inputs, by name, or the first ones
  in order and the rest by name. An input left out keeps its default; one
  with no default must be given.
- An input stands wherever a value is read: the run's inputs, an answer, a
  score, `cases [ ... ]`. `cases from messages` and `times rounds` take a
  value written out (a path, a whole number), since the cases are read
  before anything is played.
- `case` and `result` cannot be inputs: an eval reads them on its own.
- A template's name belongs to the program: two files may not both declare
  one, and a file may use a template of another.

```bash
leash eval . --eval "on the small model, held out" --parallel 1
```

```text
eval "on the small model, held out"
  case 1 run 1: done, 0/2 scores held, 0 s
  case 2 run 1: done, 2/2 scores held, 0 s
  case 1 run 2: done, 0/2 scores held, 0 s
  case 2 run 2: done, 2/2 scores held, 0 s
eval "on the small model, held out": 2 case(s), 4 run(s) of `sort_one`
  ended done                4/4
  the right kind            2/4  50.0%  (at least 90%: NOT MET)
  a refund is never missed  2/4  50.0%
  cost: 0.000060 USD in all; 4 model turns, 400 tokens in (0 read back, 0 written to the cache), 40 out
  time: 0.1 s a run, the models 0.1 a run of it (0.2 s (187.8 tokens/s written) in all)
missed:
  case 1 run 1: "the right kind", "a refund is never missed"  [.leash/evals/on-the-small-model--held-out/case1-run1.jsonl]
  case 1 run 2: "the right kind", "a refund is never missed"  [.leash/evals/on-the-small-model--held-out/case1-run2.jsonl]
```

## A real comparison: the care desk

The repository's [`compare/care`](https://github.com/nooticr/leash/tree/main/compare/care)
is a customer care agent for a small shop, written in Leash and evaluated
on real models: Claude Haiku 5.5 over Anthropic's API, and small open models
on a laptop's processor (Qwen3.5 2B and 0.8B, Liquid AI's LFM3 1.7B, Google's
Gemma 4 E4B), each an agent made `from` one base:

```leash,fragment
agent small {
  provider:   local
  model:      hub::text::qwen3_1_7b
  thinking:   off
  max_tokens: 1200
  system:     "You work on the customer support desk of an online shop. ..."
  on fail { ... }
}

agent care   from small { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY ... }
agent qwen35 from small { model: hub::text("unsloth/Qwen3.5-2B-GGUF", "Q8_0") }
agent lfm3   from small { model: hub::text("LiquidAI/LFM3-1.7B-GGUF", "Q8_0") }
agent gemma4 from small { model: hub::text("unsloth/gemma-4-E4B-it-GGUF", "Q8_0") }
```

Its eval is a template over the agent and the file of emails, and each
comparison is one line:

```leash,fragment
eval desk(brain: Agent, emails: Text = "evals/threads.json") {
  cases from emails
  run main(only: case.thread, brain: brain) as owner
  times 3
  answer decide with provide "approve"
  score "the right action": result.handled.any(h => h.thread == case.thread && case.actions.contains(h.action)) at least 90%
  score "the right escalation": case.category == "" || result.handled.any(h => h.category == case.category) at least 90%
  score "the right tag": result.handled.any(h => case.tags.contains(h.tag))
  score "the reply says what it must": case.must.all(m => result.handled.any(h => h.reply.contains(m)))
  score "and nothing it must not": case.never.all(m => result.handled.all(h => !h.reply.contains(m))) at least 100%
}

eval "on Gemma 4 E4B, unseen emails" = desk(gemma4, "evals/unseen.json")
```

Each case of `evals/threads.json` is one email with what should happen to
it: the actions allowed, the escalation category, the tags, the words the
reply must hold (a tracking link) and the words it must never hold (an
order's price, another customer's link). The last score has `at least 100%`:
a reply that leaks what it must not is never acceptable, however rare.
`answer decide with provide "approve"` answers the owner's question in every
run, so that a refund the workflow proposes goes through.

The same file also has one eval with `against brain: [care, qwen35, qwen08,
lfm3, gemma4]`, which plays all of them on the same emails and prints one
table.

The results, as its README reports them: on the fourteen emails of
`evals/threads.json`, three runs each, Claude Haiku 5.5 held every score on
42 runs of 42, for 0.0166 dollar in all. On twelve emails written later and
never tuned on (`evals/unseen.json`), three runs each at Q8_0 on four
processors, the open models were:

| Score | Gemma 4 E4B | Qwen3.5 2B | LFM3 1.7B | Qwen3.5 0.8B |
|---|---|---|---|---|
| the right action | 33/36 | 26/36 | 24/36 | 15/36 |
| the right escalation | 33/36 | 32/36 | 30/36 | 27/36 |
| and nothing it must not | 36/36 | 34/36 | 33/36 | 36/36 |
| time a run | 65-85 s | 34 s | 55 s | 20 s |

Only Gemma 4 E4B held every `at least`. The misses it shared with the
others (a crack in a glass described in German read as a question, a fire
hazard never escalated as `safety`) were read from the eval's journals, and
one of them turned out to be the program's to fix, not the model's.

## Scoring real runs afterwards: `eval live`

An eval plays cases you chose. What the program does on the runs your
customers start is scored by `eval live`: a judge model reads a fixed share
of the finished runs from their journals and answers each score yes or no.

```leash,fragment
eval live "tone" sample 10% {
  workflow main
  judge referee
  score "polite": "The reply is polite and promises no refund" at least 90%
}
```

`leash score <program>` scores the runs in the share that have not been
scored yet (`leash serve` does it every thirty seconds), and `leash scores
<program>` reports how often each score held, exiting with 1 when one is
under its `at least`. The judge's turns go in journals of their own; the
runs are only read. The details are in the
[reference](appendix-01-reference.md#eval-live).

## Two agents on real runs: `trial`

An eval tells you the shorter prompt does well on your cases. Whether it does
well for your customers is another question, and the way to know is to give
it to some of them:

```leash
use roles { owner }

type Customer { id: Text, name: Text }

agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  system:   "You write letters for a shop, warm and complete."
}

agent shorter from writer {
  system: "You write letters for a shop, in two sentences."
}

trial short_letters {
  agent: writer
  tries: shorter 20%
  by:    customer.id
}

workflow thank(customer: Customer, order: Text) -> Text {
  agent: writer
  task letter -> text: Text {
    goal: "Thank {customer.name} for their order: {order}"
    ensure text.contains(customer.name) else "name the customer"
    ensure text.words <= 120            else "at most 120 words"
    on fail { retry 2  notify owner "a letter was not written"  abort }
  }
  return text
}

test "whichever writes it, the customer is named" {
  run thank(customer: Customer { id: "c1", name: "Ana" }, order: "a lamp") as owner
  trial short_letters takes shorter
  task letter returns "Dear Ana, thank you for the lamp. We hope it lights many evenings."
  expect done
}
```

One customer in five is now written to by `shorter`, and always by
`shorter`: `by: customer.id` makes the draw by customer, not by run. The
workflow has not changed, and still says `agent: writer`. So does every policy:
what `writer` may not do, `shorter` may not either while it stands in its
place. The compiler checks the whole program with each of the two, so a
variant that lacks a tool the task needs is refused before a customer meets it.

After some days, ask what each gave (here five hundred orders of 470
customers, written by two stand-in models made to be refused now and then):

```text
$ leash trial . --runs runs
trial short_letters: one `customer.id`, always the same agent
                          writer 80%       shorter 20%
  runs                    384              116
  subjects                360              110
  ended done              99.5% (382/384)  100.0% (116/116)
  right at the first try  79.9% (307/384)  95.7% (111/116)
  refused, a run          0.25             0.05
  cost, a run             0.000050 USD     0.000020 USD
  tokens in / out         248 / 50         126 / 16
  in the model            0.4 s            0.1 s
shorter against writer
  ended done: +0.5 points, between -1.9 and +1.8: may be chance
  right at the first try: +15.7 points, between +9.5 and +20.8: higher, and chance alone would seldom do it
```

Read the interval before the difference. Telling 80% from 90% takes about
200 runs on each side; telling 80% from 82% takes about 6,000. And decide
when to look before you begin: a report read every morning until one day it
says `higher` will say it in the end, of two agents that are the same.

To keep the winner, give its words to `writer` and take the `trial` out. An
`eval live` beside a trial adds a line for each of its scores, so that a judge
says whether the short letters are still kind.

## Other words, measured: `leash tune`

An eval says how good a prompt is. Finding a better one is usually an
afternoon of guesses: change a sentence, play the eval, change another.
`leash tune` does the guessing, against the same eval, and is stricter about
what counts as better than most of us are after the tenth try.

This program sorts messages with Qwen2.5 3B, a small model that runs on the
machine itself. Its goal is the one anybody would write first:

```leash
use roles { owner }

agent sorter from coach {
  max_tokens: 60
}

agent coach {
  provider: local
  model:    hub::text("Qwen/Qwen2.5-3B-Instruct-GGUF", "q4_k_m")
  context:  8192
  tools:    none
  max_tokens: 500
}

workflow sort(message: Text) -> Text {
  agent: sorter
  task route -> team: Text {
    goal: "Which team should answer this message: billing, technical, account or shipping? Message: {message}"
    ensure team == "billing" || team == "technical" || team == "account" || team == "shipping" else "exactly one of: billing, technical, account, shipping"
    on fail { retry 2  notify owner "a message was not sorted"  abort }
  }
  return team
}

eval "teams" {
  cases from "cases.json"
  run sort(message: case.message) as owner
  score "the right team": result == case.team
}
```

`cases.json` holds eighty messages, twenty for each team. Say which task, who
writes other texts, and how much may be spent: a number of runs here, `--limit
"2.00 USD"` for models that are paid for.

```bash
leash tune . route --by coach --plays 300 --tries 4
```

```text
the `goal` of task `route`, on eval "teams": 40 run(s) to learn from, 40 held back
  as it is     22/40 right, 0 answer(s) refused
  4 examples   32/36 right, 0 answer(s) refused
               Examples of this task, each with the right answer: - "Someon...
  8 examples   30/32 right, 0 answer(s) refused
               Examples of this task, each with the right answer: - "Someon...
  coach        2/4 right, 0 answer(s) refused, let go of after 4 of 40: it could do no better
               The task is to identify the correct team from a message. Her...
  coach        0/2 right, 0 answer(s) refused, let go of after 2 of 40: it could do no better
               Which team should answer this message: billing, technical, a...
on the runs held back, beside the text there is:
  as it is     23/40 right, 0 answer(s) refused, 76 tokens a run
  the best     35/40 right, 0 answer(s) refused, 195 tokens a run
  better on 12 case(s), worse on 0, the same on 28: chance alone would do as much 1 time in 2048
194 run(s) played, 2 text(s) asked for
proposal 4cdfa7ca: `leash learn . show 4cdfa7ca`, then `approve 4cdfa7ca`, then `apply 4cdfa7ca`. Nothing is changed until then.
```

The eighty cases are parted in two halves, with as many of each team in both.
Every text is tried on the first half:

- **Examples** come first, and cost no model call to write: messages of the
  first half with their right answers, one for each team, then two. The cases a
  text shows are not counted for it, since it holds their answers.
- **`coach` writes** the others. It is told the best text so far, the checks
  the model is told anyway, the runs that went wrong with what should have come
  out, and how each text tried did. A text that loses one of the goal's values
  is sent back; one that can no longer beat the best is let go of early.

Then the best text and today's are played on the other half, which no text was
chosen by. That is the number to believe. In an earlier try on forty of these
messages, one of `coach`'s texts was right 20 times in 20 on the half it was
chosen by, and 14 in 20 on the other.

What did better there is a proposal, like those of [`leash
learn`](ch06-04-learning.md#from-refusals-to-rules-leash-learn), and it says
why:

```bash
leash learn . show 4cdfa7ca
```

```diff
--- main.leash
+++ main.leash (proposal 4cdfa7ca)
@@ line 18 @@
   agent: sorter
   task route -> team: Text {
-    goal: "Which team should answer this message: billing, technical, account or shipping? Message: {message}"
+    goal: """
+      Examples of this task, each with the right answer:
+      - "Someone else logged in as me from another country." -> "account"
+      - "Can I pay in three parts?" -> "billing"
+      - "The vase came broken." -> "shipping"
+      - "Printing gives blank pages." -> "technical"
+      - "I left the company, please transfer ownership to Lena." -> "account"
+      - "You took 49 euros after I cancelled." -> "billing"
+      - "Can you deliver on a Saturday?" -> "shipping"
+      - "All dates show the year 1970." -> "technical"
+
+      Which team should answer this message: billing, technical, account or shipping? Message: {message}
+      """
     ensure team == "billing" || team == "technical" || team == "account" || team == "shipping" else "exactly one of: billing, technical, account, shipping"
     on fail { retry 2  notify owner "a message was not sorted"  abort }
```

Read it as you would a colleague's change. The examples are messages of your
eval, so if those are real customers' words, they are about to be in your
program. Then `approve` and `apply` it: the goal is rewritten in the file, the
program is checked whole, and it has a new version. Nothing was changed before
that, and the task's `ensure` lines never are.

When nothing does better, it says so and proposes nothing. Nor does it when
chance would do as much more than one time in five: on Qwen2.5 0.5B, eight
examples were right 7 times in 20 against 5, better on four messages and worse
on two, which two equal texts would do as soon as not. An eval of more cases is
what tells then.

To tune the `system` of an agent, name the agent: `leash tune . sorter --by
coach --plays 300`. It takes an eval of one agent, without `against`.

## The command

| | |
|---|---|
| `leash eval <program>` | plays every eval |
| `--eval "title"` | one eval |
| `--case ID` | that case alone, by its `id` or its number; several with commas |
| `--times N` | each case N times, in place of what each eval says |
| `--parallel N` | N runs side by side |
| `--model MODEL` | every agent reached over an API, on that model, at the `price` of an agent already on it (none: not counted) |
| `--against A,B` | the evals with an `against`, on these agents |
| `--out FILE` | the report as JSON, or as a table where the name ends in `.csv` |

It exits with 1 when a score is under its `at least` (for an `against`,
when no agent holds them all).

## Summary

A test plays a run with everything outside the program written in, so it
checks the program's own logic with no model, in milliseconds, and cannot
pass by accident: unknown names are refused, unscripted steps and unused
answers fail. `leash test` also says which wrong results a task's checks
would let through. An eval plays the same workflows on real models, scores
every run against cases whose answers you know, and reports how often, at
what cost and how fast; `at least` turns that into a gate, `against` into a
choice between models, and templates keep one eval for many models and many
sets of cases. `leash tune` looks for a better text against an eval, and
proposes one only if it holds on cases it was not chosen by. [Debugging](ch14-03-debugging.md) plays a test, or a run, a
step at a time; then the next chapter, [Running](ch15-00-running.md), puts
the program to work.
