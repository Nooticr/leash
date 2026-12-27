# Five published workflows, written again in Leash

(What other agent-workflow tools do well that a production run asks for, and where Leash stands: [`PRACTICES.md`](PRACTICES.md).)

(What a run costs in Leash, Python and LangGraph under the same settings: [`fair/`](fair/README.md).)

(A hundred and one workflows of Temporal, LangGraph, Inngest and others, written by readers who had only the book, and what they could not write: [`published/`](published/README.md).)

The five agent workflows of Anthropic's cookbook
([`patterns/agents`](https://github.com/anthropics/anthropic-cookbook/tree/main/patterns/agents),
the code behind "Building effective agents"): a chain, a parallel map, a
router, an evaluator with its optimizer, an orchestrator with its workers.
They are what people copy when they start, which is why they are the ones
compared. Each is written again in `leash/`, with a test that needs no model.

**What was played.** Each workflow in several versions, each five times or
more, for real, on two models: a small one run on this machine (Qwen2.5 3B,
on a processor), then Claude Haiku 5.5 through Anthropic's API.

- the **published Python**, its code cells run unchanged, with the model
  call sent to the model played ([`harness/util.py`](harness/util.py));
- the same notebooks **in Leash's short forms** (`leash-short/`): the same
  prompts and no check added, which is what the language gives before
  anyone thinks about checks;
- the Leash programs **that hold their results** (`leash/`);
- on the second model, **the same checks written in Python**
  (`python-held/`): the face-off the first three columns do not give,
  since they compare a language that checks with code that does not.

The marks are computed from each result by one program for every version
([`harness/score.py`](harness/score.py)); no model is asked and nobody's
taste is.

**On the small model:**

| | Published Python | Leash, short forms | Leash, held |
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

- **A chain nobody checks is as wrong in Leash as in Python.** Four calls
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
  same answers. (On the larger model below it sorts every ticket right.)
- **Only the held versions say when they fail.** The Python was played 35
  times and missed a mark 23 times; the short forms 30 times, 21 misses
  (the orchestrator's five included, which cannot name features nobody
  sends). Not one of those sixty-five runs said it had failed.

**On Claude Haiku 5.5**, with the checks written in Python too (five runs a
cell; "right" is every mark at once):

| | Published Python | Leash, short forms | Python, held | Leash, held |
|---|---|---|---|---|
| `chain` | 5 in 5 | 5 in 5 | 5 in 5 | 5 in 5 |
| `parallel` | 5 in 5 | 5 in 5 | 5 in 5 | 5 in 5 |
| `route` | 3 in 5, 2 wrong without a word | 5 in 5 | 2 in 5 as first written, then 4 in 5; **the others said they had failed** | 5 in 5 |
| `evaluator` | 5 in 5, in six to twelve calls | 5 in 5 | 5 in 5, in one call | 5 in 5, in one call |
| `orchestrator` | 0 in 5: never the three features, **5 wrong without a word** | 0 in 5, for the same reason | 5 in 5 | 5 in 5 |
| a run of each, in all | 26 calls, 117 s | 22 calls, 72 s | 17 calls, 60 s | 17 calls, 48 s |

What the larger model changes, in short (the section
[on Claude Haiku 5.5](#measured-on-a-larger-model-with-the-checks-written-in-python-too)
has the detail):

- **Most of what the small model got wrong, this one gets right with no
  check at all.** The chain is sorted, the tags are written, every ticket
  goes to its team. What is left is what no model can mend: the published
  orchestrator still sends no feature to anyone, and nothing notices.
- **With the same checks, Python does about as well as Leash.** 24 runs
  right in 25 against 25 in 25, and the one that was not right said so. The
  five workflows are the same size in both (171 lines against 161); the
  Python adds a helper of 58 lines, which a team writes once.
- **What the helper cost to get right is what the engine already does.**
  As first written it told the model its checks only after a refusal, and
  the router failed three runs in five on a limit of four hundred words.
  Saying the checks before the first answer, as the engine does, mended
  most of it. It was found by playing it for real, not by reading it.
- **The file alone was not enough to read a Leash program right; it now
  says the two things readers got wrong.** Readers who had never seen the
  language answered ten questions on the held versions: ten right from the
  Python, eight from the Leash file, and the two they got wrong they did
  not flag as guesses. The goals now write `{checks}` and `{rounds}` where
  the engine puts them: three new readers answered both right from the
  file, and marked as guesses only how the list is worded.
- **What a helper of 58 lines does not do** was tried ten times on a
  workflow of eight calls (`examples/brief`): each run killed at a
  different step and started again went on from its journal, ended right,
  and asked for no task already done.
- **A workflow of real size, written three ways** (`complex/`: choosing a
  supplier from eight quotes, twenty calls, a manager asked twice): Leash,
  Python and LangGraph with the same checks were right in every run that
  ended, and said so in every one that did not (three, all Python's, by
  chance: LangGraph makes the same calls). No killed run paid twice for a
  finished step. Leash's requirements took 8 lines where the others took
  about 100, and it cost 20 to 50% more tokens. One mistake of six while
  writing was silent: LangGraph's `max_concurrency` lost finished reads to
  a crash, found only by a kill test. `complex/README.md` has it all.
- **The same workflow, raced by three agents from one spec** (`race/`: each
  agent wrote it alone, in Leash, Python or LangGraph, without the answers
  or the others' code). Python was handed in first (9 minutes), LangGraph
  next (11), Leash last (14). Judged forty times each way, they were level:
  16, 17 and 16 runs right out of 20, all failing on the same thing (a
  manager's note asking for a date no program works out), and every killed
  run resumed without paying twice. Leash's runs cost two and a half times
  more, because the engine could not turn the model's thinking off; that
  is fixed, but the program its agent wrote needs the thinking (7 runs
  right out of 20 without it). After the race the language was given
  `run_python` (the model works a figure out in code it writes, run
  confined), `worked_out` (a check counts what the code printed as given),
  `.numbers` read as values, and a turn answered before a crash read back
  from the journal. The race's program, tuned with them (`race/leash-tuned/`,
  31 lines of 546 changed), was right in 20 runs out of 20 with thinking on
  and 20 out of 20 with it off, every killed run resumed without paying
  twice. That is a tuned program, not a race result. `race/README.md` has
  it all.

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

## Measured: the published Python, for real (small model)

`harness/run_original.py` executes the notebooks' code cells as they are
published; `util.py` is the only stand-in (the same two functions, the model
call sent to the local server, 700 tokens an answer as for the Leash agents).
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

## What holds each of them in Leash

| Workflow | Asked of a model | Held by |
|---|---|---|
| [`chain`](leash/chain/main.leash) | one thing: read the figures out of the report, as a list of `Metric { name, value, unit }` | every value is a number of the report, whole; every name has a word of the report; no metric twice. Converting, sorting and the table are computed: no model is asked |
| [`parallel`](leash/parallel/main.leash) | impacts and actions for a group, as two lists | three to six of each, each a sentence, nothing said twice, sixty words in all. The layout is computed |
| [`route`](leash/route/main.leash) | the team, as one of four words; then the reply | a fifth team cannot be written. The reply begins with its team's heading, and is thirty to four hundred words |
| [`evaluator`](leash/evaluator/main.leash) | the code | a program: [`check_stack.py`](leash/evaluator/check_stack.py) runs it against a sequence of pushes and pops, and reads it for loops. Four rounds at most, each told what the last one failed |
| [`orchestrator`](leash/orchestrator/main.leash) | two or three `Approach { style, guidelines }`; then a piece for each | the count, distinct styles, bounded guidelines; each piece names every feature it was given, and is forty to three hundred words |

A task that cannot meet its checks is tried again with what was refused and
what was measured, then fails: the owner is told, and the run does not end
as if it had worked.

## Measured: the Leash side, for real (small model)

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
  `leash test --holes ask` asked the 3B model about a plan whose guidelines
  were "I'm sorry, I can't help with that.": yes, three times in three. It
  was no check and was taken out; `leash test` still says that nothing
  reads what the guidelines say.
- **The evaluator as a program** passed the first code handed in four times
  in five, and the second once. Each run took one or two model calls and
  twenty-three seconds.

## Measured: the same notebooks in the short forms (small model)

`leash-short/` holds the three notebooks as they are published: the same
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

## Measured on a larger model, with the checks written in Python too

Claude Haiku 5.5 through Anthropic's API, five runs a workflow and a
version. The published code calls it as its own `util.py` does
(`client.messages.create`, 4096 tokens an answer), less the
`temperature=0.1` the current models refuse; the Leash programs are given an
agent of `provider: anthropic` with the same model and the same room. The
model thinks as much as it chooses to on both sides. `harness/batch.py`
does both from the model's name.

### The published Python and the short forms

| Workflow | Published Python: right, of 5 | Short forms: right, of 5 |
|---|---|---|
| `chain` | 5 | 5 |
| `parallel` | 5 | 5 |
| `route` (3 tickets a run) | 3, **2 wrong without a word** | 5 |
| `evaluator` | 5 | 5 |
| `orchestrator` | 0, **5 wrong without a word** | 0, **5 wrong without a word** |

- **`route`**: every ticket to the right team in both. Three replies in
  fifteen of the Python open with `**Account Support Response:**`, in bold,
  where the team's first rule gives the words to begin with; the short
  forms' replies come back as a value, not as a page of chat, and all
  fifteen open as asked.
- **`evaluator`**: right five times in five, at a price. Three of the five
  runs began on an answer the API's safeguard declined (the prompt asks the
  model for its `<thoughts>`); the code reads the text of an answer and
  nothing else, took the empty text as the code, and had it judged: FAIL,
  on to the next round. Where the first code was right (it passes
  `check_stack.py`), the judging call asked for improvements two times,
  then four, before it said PASS. Six to twelve calls and 33 seconds a
  run; in the two runs that began on code, that code was already right.
- **`orchestrator`**: three pieces every time, each description still
  reaching its worker as `>Write a precise, technical version…<`, and not
  one piece in fifteen with the three features, which no prompt holds. One
  piece is 35 words long. Nothing fails. The short form has the same prompts
  and the same result.

So on this model the first two columns differ by the bold headings alone.
Seven runs in twenty-five of the Python miss a mark and five of the short
forms; not one says so.

### The same checks, written in Python

[`python-held/`](python-held/) is the five workflows with what the held
Leash programs have: a type for each result (pydantic), the same checks
with the same words, three attempts, the reason given back after a
refusal, the owner told and an exception raised when nothing passes, the
parallel map three at a time, the evaluator a program in a loop of four
rounds that is told what the tests said. One helper carries it
([`held.py`](python-held/held.py), `ask`); the tests of the Leash programs
are written again with scripted answers
([`test_held.py`](python-held/test_held.py)). It was written in one go from
the Leash programs, which is the easy direction: every check was already
known to be worth having.

| Workflow | Python held, as first written | Python held, corrected | Leash held |
|---|---|---|---|
| `chain` | 5 | 5 | 5 |
| `parallel` | 5 | 5 | 5 |
| `route` | 2, **3 said they had failed** | 4, **1 said it had failed** | 5 |
| `evaluator` | 5 | 5 | 5 |
| `orchestrator` | 5 | 5 | 5 |

- **Neither held version was ever wrong without saying.** That is the
  whole difference with the first two columns, and it does not depend on
  the language.
- **The first Python helper told the model its checks only after a
  refusal.** The reply to the login ticket came back 427 words long for a
  limit of four hundred; told "refused: at most four hundred words", the
  model wrote 448, then 377. Three runs in five used their three attempts
  on it and failed. The engine says every check before the first answer
  (SPEC §11): the held Leash router was refused nothing in fifteen tickets,
  twice over. The helper now does the same (six lines); a reply was then
  too long four times, three of them on one ticket, and that run in five
  still failed.
- **A typed answer read out of a text can be misread.** One team came back
  as JSON with something after it, and was refused and asked again. The
  engine asks for a result under its shape and has nothing to parse.
- **The held Leash programs refused nine answers in fifty runs** (a piece
  that did not name the three features five times, guidelines of the wrong
  length twice, an analysis handed in without its actions twice) and every
  one was mended within the attempts allowed. The corrected Python refused
  eight in twenty-five.

### Size, at equal guarantees

Lines of code, comments and blank lines left out:

| | Python, held | Leash, held |
|---|---|---|
| the five workflows | 171 | 161 |
| the helper that asks, checks, asks again and fails aloud | 58 | none: the engine |
| their tests, no model asked | 80 | 74 |
| in all | 309 | 235 |

The workflows are the same size. A check is a line in both, a type three or
four. What the Leash programs do not have is the helper, and the helper is
where the first version was wrong.

### What a run costs

One run of each of the five workflows, averaged over the five runs of each:

| | Calls | Tokens sent | Tokens answered | Seconds |
|---|---|---|---|---|
| Published Python | 26.0 | 10,318 | 27,434 | 117 |
| Leash, short forms | 22.0 | 13,822 | 11,001 | 72 |
| Python, held | 17.4 | 4,187 | 12,073 | 60 |
| Leash, held | 17.0 | 10,253 | 8,534 | 48 |

- **Holding the results is cheaper than not holding them**, in either
  language: a third of the calls go, and more than half the tokens
  answered. `chain` asks one question where the notebook asks four, and
  the evaluator's program says OK to the first code where a model asks for
  improvements.
- **Leash sends more tokens than Python for the same call**: 250 to 400
  more. A result is asked for under its shape, which the API charges about
  190 tokens for, and the task is worded with what it can read and what it
  is held to. Before this page the engine handed a result in through a
  tool, which cost 375 tokens a call on this model: the short chain sent
  2,977 tokens for the Python's 717, and sends 1,801 now. On the answers
  it is the other way round: a value handed in is shorter than a page of
  chat.

Three things were changed in the engine on the way, each with a test:

- A task with no tool of its own is asked of an Anthropic model **under
  its shape** (a structured answer), not through a tool to hand it in.
- Where the model **declines to answer under a shape**, the engine asks
  again through the tool, and keeps to it for that task. Found at once: the
  short evaluator's result has a field named `thoughts`, and the API's
  safeguard declined it three runs in five as "reasoning_extraction". The
  runs said so and failed, which is how it was seen. Through the tool: none
  declined in ten runs.
- A text of more than twenty words that a task's goal writes out whole is
  **sent once**, not twice, to a model paid by the token.

### Read at equal guarantees

Three readers a version (Claude Haiku 5.5, which had seen none of the
files and no documentation) answered ten questions on what the held
versions do, and were asked to mark each answer they could not read in the
files as a guess ([`harness/questions.json`](harness/questions.json), with
the key; [`harness/readers.py`](harness/readers.py)). The answers were
marked by the author against the key.

| Given | Right, of 10 | Wrong |
|---|---|---|
| the held Python, helper and tests included | 10, 10, 10 | |
| the held Leash, the files alone | 8, 8 and 7 with one left half open; three to six of each reader's marked as guesses | the same two for the three, **not marked as guesses** |
| the held Leash and what `leash explain --unsaid yes` prints | 10, 10, 10 | |
| the held Leash once its goals write `{checks}` and `{rounds}`, the files alone | 10, 10 and 9½ (one half open, marked as a guess); how `{checks}` and `{rounds}` are worded marked as a guess by each | none |

The two the Leash readers got wrong are both things the engine does and
the file does not say: that the model is told its checks before its first
answer ("No: the limit appears only in the `ensure`, which runs after the
answer is written"), and that a round of a `repeat` is told what the round
before handed in and what was said of it ("Nothing: the header's 'written
again with the evaluation' is not implemented in the code"). Both readers
were sure. The Python has the same two behaviours in the helper, where a
reader can see them.

What the engine tells a task beside its goal, the goal may now say
itself: `{checks}` is the list its result is held to, and in a `repeat`
`{rounds}` is what the earlier rounds handed in. The five held programs
write both, and were read again by three new readers: both questions were
answered right from the file. What a reader still cannot see is how the
engine words the list; asked, they said so.

This is the price of what the size table shows: the 58 lines the Leash
programs do not have are 58 lines their reader does not see. The listing
`leash explain --unsaid yes` prints is made from the program and the
engine, so it cannot say something the engine does not do; a helper can be
read wrong too, but it is there.

### Stopped halfway, and started again

What the helper does not do, tried once. The held orchestrator was started
with a journal (`leash run … --journal run.jsonl`) and its process killed
(`kill -9`) once the plan and the first piece were done, while the second
piece was being written. Started again with the same line, it wrote the
two pieces left: two calls before the stop, two after, four tasks, and the
plan and the first piece neither asked for nor paid for again. `leash audit`
on the journal: `6 of 6 planned step(s) played`.

The held Python killed at the same point keeps nothing: started again, it
plans again (other approaches, so the piece already written is for
nothing) and pays for a whole run, 4.6 calls on average. Keeping each
step's result and reading it back is more Python to write and to get
right; it was not written here, and its size is not known.

### Ten runs a cell, a workflow of real size, ten crashes

The engine as it stands, and the two held versions, played ten more times
each on Claude Haiku 5.5, and scored as above:

| | Right on every mark | Said it had failed | Wrong without a word | Tokens sent | Tokens answered | Cost of a run of the five |
|---|---|---|---|---|---|---|
| Python, held | 50 in 50 | 0 | 0 | 4,246 | 12,582 | 0.0067 dollar |
| Leash, held | 50 in 50 | 0 | 0 | 9,716 | 10,470 | 0.0062 dollar |

Leash still reads twice as much and answers less; the two cost about the
same. Three ways of sending less were tried on the way, and measured: each
read less and cost more, or let wrong results through (SPEC §11 has the
table). None was kept.

**A workflow of real size.** [`examples/brief`](../examples/brief/main.leash)
writes a brief from a page of notes: the facts are read (each figure held
to the notes, word for word), the brief is planned, its sections written
three at a time, then a lead and a title; eight calls, five kinds of task,
every number of the brief held to the notes. Played by
[`harness/brief.py`](harness/brief.py), which marks the result with no
model (a title, three or four sections, no number the notes do not give):

| | Runs | Right on every mark | Calls | Refused and asked again | Seconds |
|---|---|---|---|---|---|
| played to its end | 10 | 10 | 8.1 | 1 | 31 |
| killed (`SIGKILL`) after 1 to 6 tasks, then the same line again | 10 | 10 | 8.3 | 4 | 34 |

After each kill the same command went on from the journal: no task done
before the kill was started again (counted from the journal), `leash
audit` said `10 of 10 planned step(s) played` every time, and the calls
of a killed run were those of a whole one. What a kill cut short in the
middle of a call (a section being written when the process died) was
asked again: it had not been handed in.

**What a run says it took unread.** No run of the held programs or of the
brief ended with a text no check of its task read: every task there holds
its texts. The short forms, which hold nothing but a type, were played ten
times each again (50 runs): 39 right on every mark, 11 wrong (the
orchestrator's ten, which cannot name features nobody sends, and one chain
that dropped a metric). Before this page those eleven ended `done` and said
nothing more. Now each of the fifty says at its end which texts no check
read (`chain/values`, `main/plan`, `main/content[]`…), and with
`--unchecked fail` each ends in failure.

That is all it says: the right runs said it too. The engine cannot tell a
wrong text from a right one; nothing but a check can. What it no longer
does is let `done` stand for "looked at": a run that took a text on trust
says so, in the journal, on the screen and in its exit code when asked,
and the line goes away only when a check is written or `unchecked: ok`
says, in the file, that it is meant.

### What the two models say together

- The gap between the published Python and the held Leash **is the
  checks, not the language**. On a small model it is wide (0 right in 5
  against 5 in 5 on the chain); on a larger one it narrows to what the
  notebook never sends and to form. Python with the same checks closes it
  to one run in twenty-five.
- What the language adds to "Python with checks" on these five workflows
  is that the checking is **not written**, and was right the first time
  where a first helper was not: three runs in twenty-five failed with the
  first helper and one with the corrected one, none in Leash, and all four
  said so.
- What it costs is **tokens sent** (250 to 400 a call) and **a language to
  know**: two answers in ten read wrong from the file.
- What it adds beyond these five workflows (a run that survives its
  process, a person asked in the middle, a tool held to its contract) is
  **not measured by them**: none of the five needs it. One trial of the
  first is above.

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
| the short Leash, the file alone (3 readers) | 3 whole and 2 in part, the same for the three | guesses, the same four for the three |
| the short Leash and what `leash explain --unsaid yes` prints (3 readers) | 7, 7, 7 | |

The Python says everything it does, the wrong included: its readers found
the `KeyError`, the loop with no end, the empty text passed on. The short
Leash is half its length because it does not say what the engine does, and
its readers could not know. All three read questions 1, 4 and 5 in the
file, and guessed the same four things: the order a parallel loop gives
its results back in (guessed right); what becomes of a team outside the
type (refused, they supposed, without being able to say what follows);
what the second round is told (nothing they could see, though the prompt
speaks of feedback); what becomes of an empty answer (passed on, they
supposed, as in Python: wrong, it is refused and asked for again).

`leash explain` now begins with those rules, for the program at hand: who
does a task when no agent is written, what a result is held to with no
`ensure`, what happens with no `on fail`, what each loop keeps and tells
(SPEC §11). With it beside the file, the three readers read all seven.

So: shorter, yes. Easier to understand from the file alone, no, and it
should not be claimed. The rules are few and the tool prints them; someone
who knows them reads a workflow as its steps.

## Someone other than the author

A model that had never seen the language was given the README, the SPEC and
the examples, the orchestrator's Python, and the compiler; not this folder,
not the engine's source. It was asked to write the workflow in Leash with a
test, and to log every round trip.

- `leash check` passed the first time, and so did `leash test`: no error at
  any point, six invocations in all, four of them to tighten checks after
  `leash test` said what they let through (a style that could be the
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

Lines as they stand in the files, comments and prompts included (the
held Python and the held Leash are counted line for line
[above](#size-at-equal-guarantees)):

| | Published Python | Leash, short forms | Leash, held |
|---|---|---|---|
| `chain`, `parallel`, `route` | 198 lines for the three, prompts and data included | 141, and 24 of tests | 68 + 69 + 65, a test in each |
| `evaluator` | 96 | 53, and 22 of tests | 63, and 90 for the program that evaluates |
| `orchestrator` | 174 | 47, and 14 of tests | 71 |
| all five | 468, no test | 241, and 60 of tests | 426 with the evaluating program, tests included |

The short forms are the like-for-like column: the same prompts and the same
examples as the Python, and about half the lines. Most of what is left is
the prompts themselves. Three calls in a row, with nothing else, are six
lines ([`examples/chain`](../examples/chain/main.leash) has them, with one
check on the last).

## What this does not show

- Two models, five runs a version on each (ten for two of the Python
  workflows on the small one, and ten more for the two held versions on
  the larger): enough to see what kind of thing goes wrong, not to give a
  rate. The published orchestrator gave nothing five times and two
  pieces five times, on the same model and the same prompt: five runs are
  few. One run in five is the whole difference between the held Python and
  the held Leash.
- The workflows were chosen, the held versions written (both of them: the
  Python from the Leash, in an hour) and the readers' answers marked by
  the author of the language. Nobody else has written a workflow of their
  own in it and said what it cost them. That is the trial still owed, and
  nothing on this machine can stand in for it.
- Times on the small model are not compared: the Python runs shared the
  processor with other work. On the larger one they are what the API took
  that day.
- The marks are the form of a result and what a program can compute of it.
  Whether an analysis is a good one was not judged by anyone.
- The held versions are not transliterations. `chain` computes what the
  cookbook asks a model for, and `evaluator` tests code where the cookbook
  has a model give an opinion. The held Python does the same.
- The readers are models. They read Python better than most people and had
  never seen Leash, which is the hard case for it; it is not a study of
  people.
- The tokens answered include what the model thought before answering,
  which it chose itself on every side.

## Run it again

```bash
cargo build --release
leash test compare/leash/route                 # each program's test: no model
python3 -m pytest compare/python-held          # the same tests of the held Python: no model
leash explain compare/leash-short/basic        # what the short forms leave to the engine, and send
python3 compare/harness/batch.py leash qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/batch.py short qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/score.py results.jsonl
```

The published side needs the notebooks: `harness/fetch.py` fetches them
and writes their code cells out under `.work/orig`, and `harness/util.py`
stands in for their `util.py`. On a model of this machine the call is sent
to `http://127.0.0.1:18700/v1`, where a `llama-server` has to be serving it:

```bash
python3 compare/harness/batch.py original qwen_3b 5 results.jsonl chain route evaluator orchestrator parallel
```

On one of Anthropic's models, every side takes the model's name, and the
key is read from `ANTHROPIC_API_KEY` (the Python sides need
`pip install anthropic`):

```bash
python3 compare/harness/batch.py original claude-haiku-5-5 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/batch.py short    claude-haiku-5-5 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/batch.py held     claude-haiku-5-5 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/batch.py leash    claude-haiku-5-5 5 results.jsonl chain route evaluator orchestrator parallel
python3 compare/harness/readers.py unsaid claude-haiku-5-5 3 answers.jsonl   # or `python`, `leash`
```

Everything played on that model for this page (180 runs, the first
versions of the helper and of the engine included, and the nine readers)
took about a million tokens: thirty-two cents. The ten-run series, the
cuts that were tried, the forty runs of the brief and three more readers
took 1.4 million more: about fifty cents.

```bash
python3 compare/harness/brief.py target/release/leash plain  10 brief.jsonl
python3 compare/harness/brief.py target/release/leash killed 10 brief.jsonl
```

`harness/run_original.py <cells directory> <workflow>` plays one published
workflow once and prints what it gave as one line, each raw answer of the
model included; `harness/run_held.py <workflow>` does the same for the held
Python.
