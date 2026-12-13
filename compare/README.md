# Five published workflows, written again in Spina

The five agent workflows of Anthropic's cookbook
([`patterns/agents`](https://github.com/anthropics/anthropic-cookbook/tree/main/patterns/agents),
the code behind "Building effective agents"): a chain, a parallel map, a
router, an evaluator with its optimizer, an orchestrator with its workers.
They are what people copy when they start, which is why they are the ones
compared. Each is written again in `spina/`, with a test that needs no model.

**What was played and what was not.** The Spina programs were played for
real, five times each, on a model run on this machine (Qwen2.5 3B, on a
processor). The published Python was **read, and played once for one
workflow only**: what is said of it below comes from its code, line by
line, and each claim about what a line does was checked on a line of our
own. `route` was then played once, as published, on the same model: its
three tickets went to the same three teams as in Spina (account, billing,
technical), each reply began with its team's heading, in six model calls
and 154 s (about 76 s for the Spina program, two calls a ticket as well).
One run says that the published router can be right on this model, not how
often it is. The four other workflows have not been played.

## What the published code lets through

Read from the notebooks as they are published. None of this is a reproach
to a teaching example; it is what a workflow has when nothing in the
language asks for more.

| Workflow | What the code does with a result | What gets through |
|---|---|---|
| `chain` | four model calls in a row, each fed the text of the one before | anything: a step that drops a figure, or works one out, is the next step's input |
| `parallel` | the same prompt on four inputs, the four texts returned | anything: an empty text is a result |
| `route` | `route_key = extract_xml(response, "selection").strip().lower()`, then `routes[route_key]` | a selection that is not one of the four keys ("billing team", or no tag at all) is a `KeyError`: the ticket is dropped with a stack trace. A reply that ignores its team's first rule ("Always start with…") is returned as it is |
| `evaluator` | `while True:` … `if evaluation == "PASS": return` | the loop has no end. `"<evaluation>\nPASS\n</evaluation>"` gives `"\nPASS\n"`, which is not `"PASS"`: a model that puts the word on a line of its own is never believed. Whether the code runs is never tried: a model says so |
| `orchestrator` | the plan is XML taken apart line by line (`line[12:-13]`), then one call a task | `"<description>"` is 13 characters and `"</description>"` 14: every description reaches the workers as `>…<`. A plan written on one line gives no task at all, and the function returns an empty list as its result. A worker that answers without its tag is replaced by the text `[Error: Worker … failed to generate content]`, in the result. The example's `target_audience` and `key_features` are passed to `str.format` on templates that do not name them: they never reach a model |

The last one is worth a second look: the example asks for a description for
"environmentally conscious millennials" of a bottle that is "plastic-free,
insulated, lifetime warranty", and neither the audience nor one feature is
in any prompt. Nothing fails. The newcomer below found it by reading too.

## What holds each of them in Spina

| Workflow | Asked of a model | Held by |
|---|---|---|
| [`chain`](spina/chain/main.spina) | one thing: read the figures out of the report, as a list of `Metric { name, value, unit }` | every value is a number of the report, whole; every name has a word of the report; no metric twice. Converting, sorting and the table are computed: no model is asked |
| [`parallel`](spina/parallel/main.spina) | impacts and actions for a group, as two lists | three to six of each, each a sentence, nothing said twice, sixty words in all. The layout is computed |
| [`route`](spina/route/main.spina) | the team, as one of four words; then the reply | a fifth team cannot be written. The reply begins with its team's heading, and is thirty to four hundred words |
| [`evaluator`](spina/evaluator/main.spina) | the code | a program: [`check_stack.py`](spina/evaluator/check_stack.py) runs it against a sequence of pushes and pops, and reads it for loops. Four rounds at most, each told what the last one failed |
| [`orchestrator`](spina/orchestrator/main.spina) | two or three `Approach { style, guidelines }`; then a piece for each | the count, distinct styles, bounded guidelines; each piece names every feature it was given, and is forty to three hundred words |

A task that cannot meet its checks is tried again with what was refused and
what was measured, then fails: the owner is told, and the run does not end
as if it had worked.

## Measured: the Spina side, for real

Qwen2.5 3B (`hub::text::qwen_3b`), served by the engine on four processor
cores, five runs a workflow. The marks are computed by
[`harness/score.py`](harness/score.py) from the result alone: the eight
figures and their order for `chain`; the team, and the heading of each
reply, for the cookbook's three tickets; `check_stack.py` on the code;
counts, lengths and the three features for the rest.

First pass, with the programs as first written:

| Workflow | Ended | Right on every mark | Said it had failed | Wrong, and did not say |
|---|---|---|---|---|
| `chain` | 5 | 4 | 0 | **1** |
| `route` (3 tickets a run) | 5 | 5 | 0 | 0 |
| `evaluator` | 5 | 5 | 0 | 0 |
| `orchestrator` | 3 | 3 | 2 | 0 |
| `parallel` | 0 | 0 | **5** | 0 |

Three of those lines are about checks that were not good, and they are the
useful part of this page:

- **Too loose (`chain`, one run in five wrong without a word).** The model
  handed in "Customer churn decrease: 3%": it had subtracted 5 from 8. The
  check was `report.contains("{m.value}")`, and "3" is in "Q3". The check
  read a digit, not a number. It is now
  `numbers(report).contains("{m.value}")`, a number of the report, whole.
- **Too strict (`parallel`, five runs in five failed, and said so).** The
  check asked for "sections" as line breaks (`impact.lines.len >= 4`), and
  the model writes one paragraph: forty-one of the forty-seven refusals of
  those runs were that check. Sections are a shape,
  and are now asked for as one: two lists, laid out by the engine.
- **Too strict (`chain`, before the first pass).** "Every metric is named
  as the report names it" read the last word of each name, and refused
  "Revenue growth" three times running: the report says "grew". The refusal
  did not say which metric, so the model handed in the same list. The
  engine now names the item (`it does not hold for item 2: …`), and the
  check reads any word of the name.

What a failure costs differs by the side it falls on. The strict checks
failed loudly, with the check and what it measured in the message: each
took one reading of the journal to fix. The loose one was found only
because a mark outside the program compared the table with the report.

Second pass of the two programs that changed:

| Workflow | Ended | Right on every mark | Said it had failed | Wrong, and did not say |
|---|---|---|---|---|
| `chain` | 5 | 5 | 0 | 0 |
| `parallel` | 5 | 5 | 0 | 0 |

`orchestrator` was left as it is: twice in five a piece did not name all
three features in three attempts ("plastic-free", hyphen included), the
run failed and the owner was told. A larger model, or a looser reading of a
feature, would end more runs; the published version would have ended all
five, with none of the features in any prompt.

Also seen on the way:

- **A judge that did not hold.** `ensure judge "each of these is a way to
  write a product description"` was put on the orchestrator's plan, and
  `spina test --holes ask` asked the 3B model about a plan whose guidelines
  were "I'm sorry, I can't help with that.": yes, three times in three. It
  was no check and was taken out; `spina test` still says that nothing
  reads what the guidelines say.
- **The evaluator as a program** passed the first code handed in four times
  in five, and the second once. Each run took one or two model calls and
  twenty-three seconds.

## Someone other than the author

A model that had never seen the language was given the README, the SPEC and
the examples, the orchestrator's Python, and the compiler; not this folder,
not the engine's source. It was asked to write the workflow in Spina with a
test, and to log every round trip.

- `spina check` passed the first time, and so did `spina test`: no error at
  any point, six invocations in all, four of them to tighten checks after
  `spina test` said what they let through (a style that could be the
  audience given back; an analysis whose floor was exactly the length of
  the request). It judged each of those remarks right.
- It found, by reading, that the Python never sends the audience or the
  features to a model, and that descriptions arrive as `>…<`.
- What it could not find in the documentation: how a test answers a
  `judge`; how `then returns` is counted inside a loop; a list of event
  names; a list of reserved words. The first three are now in SPEC §9.
- Its program is 106 lines with two tests, written in under four minutes.

One writer, one workflow, and a model that reads fast: it says the
documentation is enough to write a first program without the author, not
how long a person takes.

## Size

| | Published Python | Spina |
|---|---|---|
| `chain`, `parallel`, `route` | 198 lines for the three, prompts and data included | 68 + 69 + 65, a test in each |
| `evaluator` | 96 | 63, and 90 for the program that evaluates |
| `orchestrator` | 174 | 71 |

Lines say little: the Python has no test and no check, the Spina has both,
and `chain` asks a model once where the cookbook asks four times.

## What this does not show

- The Python side was played once, for `route` alone, and that run was
  right. Until all five are played as many times as the Spina programs,
  nothing here says how often the published code goes wrong on this model,
  only that nothing in it would notice.
- One model, small, on one machine, five runs: enough to find three bad
  checks, not to give a rate.
- The marks are the form of a result and what a program can compute of it.
  Whether an analysis is a good one was not judged by anyone.
- The Spina versions are not transliterations. `chain` computes what the
  cookbook asks a model for, and `evaluator` tests code where the cookbook
  has a model give an opinion. The same could be written in Python; the
  cookbook did not, and nothing asked it to.

## Run it again

```bash
cargo build --release
spina test compare/spina/route                 # each program's test: no model
python3 compare/harness/batch.py spina qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/score.py results.jsonl
```

`harness/fetch.py` fetches the notebooks and writes their code cells out,
and `harness/util.py` stands in for their `util.py`: the same two
functions, with the model call sent to a server on this machine.
`harness/run_original.py <cells directory> <workflow>` plays one published
workflow once against that server and prints what it gave as one line.
