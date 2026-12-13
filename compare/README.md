# Five published workflows, written again in Spina

The five agent workflows of Anthropic's cookbook
([`patterns/agents`](https://github.com/anthropics/anthropic-cookbook/tree/main/patterns/agents),
the code behind "Building effective agents"): a chain, a parallel map, a
router, an evaluator with its optimizer, an orchestrator with its workers.
They are what people copy when they start, which is why they are the ones
compared. Each is written again in `spina/`, with a test that needs no model.

**What was played.** Three versions of each workflow, each five times or
more, for real, on the same model run on this machine (Qwen2.5 3B, on a processor):

- the **published Python**, its code cells run unchanged, with the model
  call sent to that model ([`harness/util.py`](harness/util.py));
- the same notebooks **in Spina's short forms** (`spina-short/`): the same
  prompts and no check added, which is what the language gives before
  anyone thinks about checks;
- the Spina programs **that hold their results** (`spina/`).

The marks are computed from each result by one program for the three
([`harness/score.py`](harness/score.py)); no model is asked and nobody's
taste is.

| | Published Python | Spina, short forms | Spina, held |
|---|---|---|---|
| `chain` | 0 right in 5, **5 wrong without a word** | 0 in 5, **5 wrong without a word** | 5 in 5 |
| `parallel` | 5 in 5 | 4 in 5, 1 wrong without a word | 5 in 5 |
| `route` | 5 in 5 | 0 in 5, then 1 in 5 once the engine said the teams in words: **9 wrong without a word** | 5 in 5 |
| `evaluator` | 2 in 10, **8 wrong without a word** (7 times nothing at all, returned as passed) | 4 in 5, 1 wrong without a word | 5 in 5 |
| `orchestrator` | 0 in 10: five times no piece at all, five times two pieces written from garbled guidelines; never the three features | pieces whole 5 in 5; never the three features (the notebook does not send them) | 3 in 5, **2 said they had failed** |

"Right" is every mark of the workflow at once. "Held" figures are those of
the second pass below, after two checks were mended; the first pass is
there too. The held router was played five more times on the engine as it
stands after the changes this page led to: 5 in 5 again.

What the three columns say, in short:

- **A chain nobody checks is as wrong in Spina as in Python.** Four calls
  in a row drop a metric, turn "$43 per user" into "43%" or "0.43" and do
  not sort, whichever language carries the text from one call to the next. Short
  forms make it quick to write, not right.
- **A shape instead of tags is worth something by itself.** The Python
  reads the model's answer with `<tag>` patterns; this model leaves the
  tags out about one time in two, and the code goes on with an empty text.
  The same prompts with a typed result gave the code every time
  (`evaluator`) and the plan every time (`orchestrator`).
- **The short router is worse than the published one on this model, and
  it is not explained.** It sends the login problem to "technical" where
  the Python and the held version send it to "account". The engine gave the
  model the four teams as the shape of its answer only; it now says them in
  words, which mended the ticket about a wrong charge (3 in 5, then 5 in 5)
  and not the login one (0 in 5, then 1 in 5). The same prompt, carried
  another way, sorts differently: a short form is not a guarantee of the
  same answers.
- **Only the held versions say when they fail.** The Python was played 35
  times and missed a mark 23 times; the short forms 30 times, 21 misses
  (the orchestrator's five included, which cannot name features nobody
  sends). Not one of those sixty-five runs said it had failed.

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

## Measured: the published Python, for real

`harness/run_original.py` executes the notebooks' code cells as they are
published; `util.py` is the only stand-in (the same two functions, the model
call sent to the local server, 700 tokens an answer as for the Spina agents).
Five runs a workflow:

| Workflow | Ended | Right on every mark | Said it had failed | Wrong, and did not say |
|---|---|---|---|---|
| `chain` | 5 | 0 | 0 | **5** |
| `parallel` | 5 | 5 | 0 | 0 |
| `route` (3 tickets a run) | 5 | 5 | 0 | 0 |
| `evaluator` | 5 | 2 | 0 | **3** |
| `orchestrator` | 5 | 0 | 0 | **5** |

- **`chain`**: a table every time, never sorted largest first, all eight
  metrics twice in five, and "$43 per user" as "43%" in all five.
- **`evaluator`**: three runs in five returned an empty text as the code
  that passed. No `<response>…</response>` was found in the writer's
  answer, `extract_xml` gave `""`, and the evaluating call, shown nothing,
  answered PASS ("no feedback needed as the code implementation is specified and
  correct").
- **`orchestrator`**: "IDENTIFIED 0 APPROACHES" five times in five: one
  model call, an analysis, and an empty list of results returned as the
  result.

The evaluator and the orchestrator were played five more times with each
raw answer kept, to see why (`answers` in each line of the results; no
answer was cut at the token limit, every one ended by itself):

- `evaluator`, second five: one run handed in code, four nothing. Six
  writer answers in eight had no `<response>` tag; in one run the first
  answer had it, was judged not good enough, and the second, without it,
  passed as an empty text. The one code that came back is wrong (`getMin()` gives 3 after 1 was pushed) and had been judged
  PASS. Over the ten runs: 2 right, 1 wrong code passed, 7 empty texts
  passed.
- `orchestrator`, second five: the plan was parsed this time, and it is the
  prompt's own two examples, five times in five. Both
  descriptions reached the workers as `>Write a precise, technical version
  that emphasizes specifications<`, the off-by-one read from the code
  above, now seen. Two pieces were written each time; none names a feature,
  since no prompt holds one. Why the first five gave no approach at all was
  not recorded.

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

## Measured: the same notebooks in the short forms

`spina-short/` holds the three notebooks as they are published: the same
prompts, the same examples, no check added. A call is a line
(`let values = task "..."`), a long prompt stands between three quotes, the
only agent of the program does every task, and nothing is said of failures.
What the notebooks ask for with tags is a type (`Choice { reasoning, team }`,
`Verdict { evaluation, feedback }`, `Plan { analysis, tasks }`).

| Workflow | Ended | Right on every mark | Said it had failed | Wrong, and did not say |
|---|---|---|---|---|
| `chain` | 5 | 0 | 0 | **5** |
| `parallel` | 5 | 4 | 0 | 1 |
| `route` (3 tickets a run) | 5, then 5 more | 0, then 1 | 0 | **5**, then **4** |
| `evaluator` | 5 | 4 | 0 | 1 |
| `orchestrator` | 5 | 0 (pieces whole 5 times; the features are not sent) | 0 | 5 |

No answer was refused in any of these runs: nothing was there to refuse it.

- **`chain`** is the Python's chain: a table, unsorted four times in five,
  a metric missing four times in five.
- **`evaluator`**: the code came back five times in five, since the answer
  is a record with a `response` in it and not a text to search for a tag.
  It was right four times; once the judging call said PASS to a stack whose
  `getMin()` is wrong after a `pop()`. A model that judges code passes
  wrong code in both languages; the held version has a program judge it.

  Writing this loop showed a fault of the engine, mended before these runs:
  every task inside a `repeat` was told "your result must make this hold:
  `verdict.evaluation == "PASS"`", the judge included. A round yields its
  work; what the condition reads and the round does not yield measures that
  work, and whoever makes it is now told nothing of the loop.
- **`orchestrator`**: a plan every time, of two or three approaches that
  are not the prompt's examples copied, with their descriptions whole.
- **`route`: the login problem went to "technical"** five times in five,
  where the Python and the held version sent it to "account" five times in
  five, and the wrong charge went to "technical" twice in five. The
  notebook's prompt says "select the most appropriate support team from
  these options: ['billing', 'technical', 'account', 'product']". In the
  short form the options are the type, and the engine handed them to the
  model as the shape of the answer only. It now says in the task what a
  type lists (`choice.team` is one of these, written exactly: billing,
  technical, account, product), for every program. Played again, five
  runs: the wrong charge went to "billing" five times, and the login
  problem to "account" once. The reasoning of one of those runs names the
  four teams and keeps "technical" ("an 'invalid password' error … a
  technical issue related to authentication"). Why the published prompt
  and the held program, which asks for the team alone, lead this model to
  "account" and this one does not was not found. One run in five right on
  the three tickets, and nothing in the program to say so: this is what an
  unchecked router is.

## Read by someone who has never seen the language

Is the short code easier to understand? Nine readers (models that had seen
neither file; none was shown the documentation) answered the same seven
questions on what the chain, the parallel map, the router and the evaluator
loop do, and said of each answer whether they had read it in the code or
were guessing:

1. how many model calls the chain makes, and what each is given;
2. how many inputs the parallel map processes, how many at a time, and in
   what order the results come back;
3. which teams a ticket can go to, and what happens when the model names
   another;
4. what the router's second call is given;
5. when the evaluator loop ends, and what happens if it never passes;
6. what the writer knows of the first round on the second;
7. what happens when a call of the chain returns an empty text.

| Given | Questions answered from the code, of 7 | The rest |
|---|---|---|
| the published Python (3 readers) | 7, 7, 7 | |
| the short Spina, the file alone (3 readers) | 3 whole and 2 in part, the same for the three | guesses, the same four for the three |
| the short Spina and what `spina explain --unsaid yes` prints (3 readers) | 7, 7, 7 | |

The Python says everything it does, the wrong included: its readers found
the `KeyError`, the loop with no end, the empty text passed on. The short
Spina is half its length because it does not say what the engine does, and
its readers could not know. All three read questions 1, 4 and 5 in the
file, and guessed the same four things: the order a parallel loop gives
its results back in (guessed right); what becomes of a team outside the
type (refused, they supposed, without being able to say what follows);
what the second round is told (nothing they could see, though the prompt
speaks of feedback); what becomes of an empty answer (passed on, they
supposed, as in Python: wrong, it is refused and asked for again).

`spina explain` now begins with those rules, for the program at hand: who
does a task when no agent is written, what a result is held to with no
`ensure`, what happens with no `on fail`, what each loop keeps and tells
(SPEC §11). With it beside the file, the three readers read all seven.

So: shorter, yes. Easier to understand from the file alone, no, and it
should not be claimed. The rules are few and the tool prints them; someone
who knows them reads a workflow as its steps.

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

| | Published Python | Spina, short forms | Spina, held |
|---|---|---|---|
| `chain`, `parallel`, `route` | 198 lines for the three, prompts and data included | 141, and 24 of tests | 68 + 69 + 65, a test in each |
| `evaluator` | 96 | 53, and 22 of tests | 63, and 90 for the program that evaluates |
| `orchestrator` | 174 | 47, and 14 of tests | 71 |
| all five | 468, no test | 241, and 60 of tests | 426 with the evaluating program, tests included |

The short forms are the like-for-like column: the same prompts and the same
examples as the Python, and about half the lines. Most of what is left is
the prompts themselves. Three calls in a row, with nothing else, are six
lines ([`examples/chain`](../examples/chain/main.spina) has them, with one
check on the last).

## What this does not show

- One model, small, on one machine, five runs a version (ten for two of the
  Python workflows): enough to see what kind of thing goes wrong, not to
  give a rate. The published orchestrator gave nothing five times and two
  pieces five times, on the same model and the same prompt: five runs are
  few. A larger model writes its tags and sorts its table more often, and
  the first two columns would look better on it; nothing in them would
  notice the day it does not.
- Times are not compared. The Python runs shared the processor with other
  work.
- The marks are the form of a result and what a program can compute of it.
  Whether an analysis is a good one was not judged by anyone.
- The held versions are not transliterations. `chain` computes what the
  cookbook asks a model for, and `evaluator` tests code where the cookbook
  has a model give an opinion. The same could be written in Python; the
  cookbook did not, and nothing asked it to.
- The readers are models. They read Python better than most people and had
  never seen Spina, which is the hard case for it; it is not a study of
  people.

## Run it again

```bash
cargo build --release
spina test compare/spina/route                 # each program's test: no model
spina explain compare/spina-short/basic        # what the short forms leave to the engine, and send
python3 compare/harness/batch.py spina qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/batch.py short qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/score.py results.jsonl
```

The published side needs the notebooks and a model server:
`harness/fetch.py` fetches the notebooks and writes their code cells out
under `.work/orig`, and `harness/util.py` stands in for their `util.py`
(the same two functions, the model call sent to
`http://127.0.0.1:18700/v1`, where a `llama-server` has to be serving the
model). Then:

```bash
python3 compare/harness/batch.py original qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
```

`harness/run_original.py <cells directory> <workflow>` plays one published
workflow once and prints what it gave as one line, each raw answer of the
model included.
