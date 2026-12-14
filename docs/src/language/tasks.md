# Tasks and `ensure`

### Tasks and what "done" means

*SPEC [§4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task), [§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means).* A task gets a goal, the tools it
may use and its checks. A condition used in several places is named once with
`rule`. A task can be left open: several candidates, one kept.

```
rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")

task research -> fact: Text {
  goal:  "One fact about {who.company}, from https://{who.company}.example/about"
  tools: [fetch_page]
  ensure check fetch_page(url: "https://{who.company}.example/about").contains(fact)
}

task draft -> line: Text {
  goal:    "An opening line for {first}, built on this fact: {fact}"
  tools:   []
  explore: 3
  pick:    "the most specific to the company"
  ensure brief(line, 25)
  ensure line.contains(first)
}
```

## The specification: workflow and task

<!-- spec:begin "4. Workflow and task" level=3 -->

### 4. Workflow and task

- **`workflow`** is the container. It holds tasks, other workflows, `run`
  steps, human `ask` steps, loops and branches, to any depth.
- **`task`** is the unit of work, performed by an agent.

Both have a typed output. A task written out says what "ready" means with
at least one `ensure`; a workflow may add checks of its own on what its
tasks made.

```
task research -> fact: Fact {
  label:  "Research the company"               // the name shown to people
  by:     researcher                           // optional
  system: "Always quote your source."          // optional
  goal:   "One precise fact about {lead.company}"
  tools:  [fetch_page]                         // an allowlist; [] = no tool
  reads:  [segment]                            // optional: more for the agent to read
  ensure fact.source.host == lead.company_domain
}
```

| Kind of workflow | Written | What it reads |
|---|---|---|
| root | `workflow name(params) -> Type { … }` | its parameters |
| nested | `workflow name(inputs) -> output: Type { … }` inside another | what its parent reads, and what it is given |
| reused | `run name(args) -> output` | its arguments only |

What a `run`, a `start` or a `spawn` gives is written in the order of the
workflow's inputs, or by name, or the first ones in order and the rest by
name: `run welcome(name, company: "Atelier Nord")`. An input passed over
keeps its default.

A workflow written inside another is played where it stands, so nobody
hands it anything: an input of its own says its value there, read from what
its parent can read as the workflow begins, and held to its type.

```
workflow polish(text: Text = draft, limit: Int = 80, by_whom: Agent = senior(company)) -> out: Text {
  agent: by_whom
  after workflow { notify owner "Polished to {limit} words" }
  out: Text = task tidy { goal: "Bring this under {limit} words: {text}"  ensure out.words <= limit }
  ensure out.exists
}
```

The names are the nested workflow's own: its tasks, its hooks and its
agents read them, and the workflow around does not. Moved to the top of the
file, it is a workflow that a `run` gives the same inputs.

**What an agent is given to read.** The values its task mentions: the names in
its `goal`, its own `system` text and its `ensure`s. `reads:` adds others. It
is not handed everything that happens to exist around it.

**System prompt.** A task receives, in this order: its agent's, those of the
workflows around it (outermost first), its own.

Types: `Text`, `Int`, `Bool`, `Url`, `Audio` and `Image` ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)), `List<T>`, `Approval`, `Agent` ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)),
those declared with `type Name { field: Type }` or
`type Name = "one" | "other"`, an `enum` ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)), and any of them followed by
`?` when the value may not be there ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)).

```
type Kind   = "billing" | "bug" | "question"
type Ticket { id: Text, kind: Kind, urgent: Bool }
```

A type written with `=` is one of a few texts and nothing else. A result, an
input or a tool's answer holding another word is of the wrong type: refused,
with the choices. It is a text wherever a text goes (`kind.upper`,
`"{kind}"`), and the compiler knows its choices: `kind == "bugg"`, or
`Ticket { kind: "other" }`, is refused before anything runs. An agent is
shown the choices as the shape of what it hands in.

Only the type itself, or one of its choices written out, stands where it is
wanted: any other text could be anything. A text becomes one of the few
through a task, an `ask`, a tool's contract, an input, or a `let` that says
so, which holds it to the type when the run gets there:

```
let kind: Kind = row.category      // fails the run there if it is not one
```

**The result first.** A task can say what it makes before its name, as any
value is named, and lists tools only when it has some:

```
note: Text = task draft {
  goal: "A welcome note for {name}"
  ensure note.words <= 40   else "at most forty words"
}
```

**A task written as a call.** The goal stands where the name would, and the
task is named after what it makes:

```
let note = task "A welcome note for {name}"            // a Text
let kind: Kind = task "What is this message about? {message}"
let reply = task "Answer {message}" {                  // with what a task takes
  tools: [search]
  ensure reply.words <= 120   else "at most 120 words"
}
return task "A table of {sorted}"                      // a task named `answer`
```

`let note = task "..."` is `note: Text = task note { goal: "..." }`: the
same task to a test (`task note returns "..."`), to the journal and to
`leash explain`. `return task "..."` makes what the workflow hands back, in a
task named `answer` (the second in a workflow is `answer_2`). Written this
way a task needs no `ensure`: it is held to its type, to having something
in it and to not being its own task said again, which is all a bare call
to a model can be held to. `leash test` then says, task by task, that
nothing computed reads the result ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)): short to write is not the same as
held, and the braces are where the difference is written.

**What need not be said.** A program with one agent, which takes nothing,
has no need to name it: a workflow with no `agent:` whose tasks have no
`by:` is done by that agent. With no `on fail` on a task, on its agent or
on a workflow above, the engine's own holds: the task is tried again twice,
then the run fails with the reason and whoever started it is told ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)). A
program says more when it wants more: who is told and in what words, a
person asked, another agent handed the task.

`task draft -> note: Text { … }` is the same task. (The same to read and to
run: a step's fingerprint is taken from how it is written, so re-spelling a
step that a waiting run has already played is, for `migrate`, a change to
it.) `else "…"` after an
`ensure` is what the check means in plain words: the agent is told it with
the check, and it is in the reason when the check fails.

**`fix`.** What a program does exactly and an agent does not, done by the
engine on the result before it is checked:

```
task slogan -> line: Text {
  goal: "A slogan for {company}"
  tools: []
  fix: line.trim
  fix: line.first_words(5)
  ensure line.words <= 5
}
```

Each `fix` is an expression over the result that gives a value of the same
type; they are applied in turn, to a result of the right type (or, for one
of a few texts, to any text, so that ` Bug ` can be made into `bug`), and
reach no tool. A person's `provide` goes through them too. The agent is told
its result will be fixed, and when a fixed result is refused, what it had
become. What was handed in and what went on are both on record
(`output.fixed`).
A fix does not make a wrong answer right; it does what trimming, cutting and
lower-casing can do.

**`empty: ok`.** A text with nothing in it is not a result, unless the task
says it may be.

**`requires`.** Tools the agent must have called, and been answered by,
before it may hand in:

```
receipt: Text = task save {
  goal: "Save this line as a note on contact {who.id}: {line}"
  tools: [add_note]
  requires: [add_note]
}
```

Until `add_note` has answered there is no `submit` among what the agent is
offered, so a model held to the shape of its reply cannot hand in first; one
that does so all the same is told what comes first, and the attempt goes on.
A required tool marked `once` is no longer offered once it has answered:
what is left is to hand in. And it has then done its work for the task, not
for the attempt: a later attempt (after a refused hand-in, or a process that
died) does not owe the call, may not make it again, and is told what was
sent and what was answered (the first 4,000 characters; the record keeps
20,000). A call left in doubt (the process died after it left and before its
answer came; it failed; or it answered something its contract does not
allow) ends its attempt there, and is asked again by the engine itself, as it was and under the
same key: the work may be done, and only the tool can say. Until it gives
an answer that can be passed on, no agent is run for the task, since an
agent would ask for something else and that could do the work twice; if it
never does, the task fails and its people are told. An open task (`explore`) cannot require a tool:
each candidate would call it. Where the agent calls tools natively the list
it is offered stays the same from turn to turn, and the rule is held by the
engine alone.

`answer: [calc]` names tools whose answer may be the result. When one of
them answers with a value that, handed in, would pass the result's type and
every `ensure`, it is handed in, as if the agent had: a small model that
works a sum out with `calc` and then loses its place is done all the same.
An answer that would not pass is only an answer. Its checks are asked of
every answer, so they must cost nothing: a task with `answer` and a `check`
or a `judge` among its `ensure` is refused, and so is one with no `ensure`.

```
task compute -> total: Int {
  goal: "The total in cents: {order.quantity} times {order.unit_cents}"
  tools: [calc]
  answer: [calc]
  ensure total == order.quantity * order.unit_cents
}
```

**`example`.** One result of the right form, shown to the agent as form and
not as the answer: `example: "Tools that last!"`, or a record. It is a value
of the task's type, checked as such. A small model follows one example
better than a paragraph of rules, and sometimes copies it: give an example
that could not be the answer.

**What a check says, said in the shape.** Some of what a task's checks ask
can be said in the shape of its result, and is: a text that may not be
empty, `out.len <= N`, the bounds of a number (`y > 1900 && y < 2026`), the
size of a list (`tags.len == 3`), a type's choices, and, to a server that
writes under a shape (`tool_calls: json`), the words of each text of a list
(`tags.all(t => t.words == 1)`). And where a check says the result is found
in what a tool answers (`ensure check about().contains("{founded}")`, or
`.contains(quote)`), the tool is asked before the model writes (through the gates, on the
record, once: the check uses that answer) and the
result is offered as the whole numbers in that answer the bounds allow, or
as its sentences: a small model then takes the year on the page, not one it
remembers. A model server that
writes under the shape, and holds to all of it, cannot then hand in what
these would refuse; how much a server holds to is said below. The
checks are made all the same: the shape is a help, the check is the rule.
Nothing is derived for a task with a `fix`: its checks are about the fixed
result, not about what is written.

How much of a shape a server holds a reply to is the server's affair. The
one tried here, llama-cpp-python, holds a type's choices, the lengths of
texts and the sizes of lists; it ignores the least and the most of a number,
which is why a short range of whole numbers is also said as its values; and
and a text pattern it cannot read stops it outright (`\s` in a class
did), so the one pattern sent, for the words of a list's texts, uses a plain
class (`[^ "\\]+`). A text on its own is never held to a pattern: under one,
a small model glued its words together rather than say fewer.

**A model going round.** An agent that makes again the very call the engine
has just refused for a reason that cannot change (arguments a contract does
not take, a tool that does not exist, a sum that cannot be worked out) will
be refused again. After four in
a row the attempt ends, with its turns left for the next one. Meanwhile a
model served locally is asked with more variety, and if the call is to
`calc`, what it may write is narrowed to the sums of the numbers the task
can read, each by its name: it picks one. A tool server that says "not yet"
is not the engine refusing, and may be asked as often as the turns allow.

#### Open tasks: several candidates, one kept

```
task draft -> text: Text {
  goal:    "An opening line for {lead.name}"
  explore: 3                                  // three candidates, side by side
  pick:    "the one most specific to this company"
  ensure text.words <= 30
}
```

The engine fixes what is done and what counts as done; how a task gets there
is the model's. An open task gives it more room: `explore: N` (2 to 8) has the
same task written N times, each attempt told it is one of several and to take
an approach of its own, and `pick` says how the best is told. One more turn
sees all the candidates and hands in the number of the one it keeps.

Nothing new holds this up: it is a loop over the task, a task that picks, and
the result bound to the task's name. So every candidate is held to the task's
own `ensure`s, a pick outside the candidates is refused, and all of it is on
the plan, in the journal and in the audit. The candidates are also there as a
list, `text_candidates`. It costs N times the task, plus a turn.

#### Best of N: candidates picked by another agent

```
task hook -> h: Text {
  by:   junior
  goal: "The first line of a TikTok about {product}"
  best of 3 by expert "the strongest first line for a TikTok about {product}"
  ensure h.words <= 12
}
```

`explore` has the same model write the candidates and the same model choose.
`best of N by <agent> "…"` (N from 2 to 8) keeps the cheap model's candidates
and lets another agent, written as `by:` writes it, pick, with the reason a
judge gives:

- *Candidates.* The task's agent makes N candidates **inside one attempt**,
  one after another, each a whole attempt of its own (its tools, its turns, its
  own conversation; each is told it is one of N and to take an approach of its
  own, and none sees another). Each is held to the task's type, its `fix`, the
  engine's own refusals and **every `ensure` that is not a judge** (a computation
  or a `check`); a candidate that fails is dropped, with its reason
  (`candidate.dropped`). Nothing a judge says is asked of a candidate that was
  not picked.
- *The pick.* The candidates left go to the picker in one turn, as numbered
  candidates with the criterion in quotes (the text is a value text like a
  judge's: it reads the task's workflow, not the result). It answers with the
  number of the best (`pick(choice, why)`) and one short sentence. It is paid
  for under its own name, price, limits and policy: what its policy masks is
  masked in the candidates it reads, and a pick that its policy does not let it
  read is not asked. One left needs no picker (none is asked, none is paid:
  `why` says so). A picker that names none of the candidates, or answers
  nothing, fails the attempt. `candidate.picked` records the number of each
  candidate that passed and was dropped, the choice (counted as the candidates
  were made), the reason and the value; the pick is an `agent.turn` with `pick`
  and the picker's `agent`, journaled under the attempt like a judge's.
- *Then the judges.* The task's `ensure judge` lines are asked of the one
  picked and of it alone. A no fails the attempt, as for any task.
- *No candidate left.* When every candidate was dropped the attempt fails
  (`none of the 3 candidates passed the task's checks (…)`, with each reason),
  and the task's `on fail` plays as for any refused attempt: `retry`,
  `escalate to`, notifying. The next attempt makes N candidates again, those
  before it are told as ever of every refusal. One attempt, whatever N: the
  journal's `task.started` is written once and `task.candidate` for each.
- *Replay.* A task that is done is read back from its `task.done`. One that was
  cut between its candidates and its end finds each candidate's turns on the
  journal (each candidate has a name of its own) and the pick it was asked,
  for the same candidates and the same criterion, and calls no model for
  them: the pick it made is the pick it makes.
- *What it takes.* A task cannot rest on judges alone, and a picker is a judge:
  it needs a check the engine computes. It may not `require` a tool or take
  an `answer` from one (each candidate would call it); it may not also
  `explore`. `leash steps` counts the candidates made and dropped and the
  picks, and the picker's turns are its own in the table of money. The test
  script gives a task's candidates one line of `task` for each, over all of its
  attempts, and the picker one line `judge hook by expert picks 2 "why"`.
  It costs N times the task, plus a turn when more than one candidate is left.

<!-- spec:end -->

## The specification: `ensure`

<!-- spec:begin "5. `ensure`" intro level=3 -->

### 5. `ensure`: what "ready" means

```
ensure leads.len >= n                                          // a pure computation
ensure check fetch_page(url: fact.source).contains(fact.quote) // the engine calls the tool
ensure judge "the note promises nothing"                       // a model judges
ensure judge by expert "the note promises nothing"             // another agent judges
ensure judge by [expert, critic, checker] quorum 2 "..."       // several do
ensure judge by [haiku, sonnet] cascade "..."                  // the cheap one first
ensure judge by expert "..." sample 10%                        // once trusted, one run in ten
ensure judge by vision "..." with [frame1, frame2]             // a judge that looks
```

`judge` is the weakest: a task cannot rest on it alone, and it exists only
inside a task. `check` is a tool call like any other: gates apply to it and the
call is written to the journal. It belongs only in an `ensure`.

**Who judges.** `ensure judge "…"` asks the agent that did the task. `ensure
judge by expert "…"` asks `expert` instead: any agent of the program, written
as `by:` writes it (`expert`, `expert(kind)`), or a value that holds one
(`by: desk.worker` reads `judge by desk.worker`). The usual use is a small
cheap agent that writes and a larger one that judges, with the small one's
`on fail { retry 2  escalate to expert }` handing the task over when the judge
keeps saying no. The judge agent is a model like any other: its policy
(`mask`, `deny`), limits, egress, `price` and the day's budget apply to its
turn, not the writer's, and its cost is its own. A turn is journaled under the
judge's name (`agent.turn` with `judge: true` and `agent`). An agent may judge
its own work (`by` naming the writer is the old form said out); an agent of a
media kind (`does:`) cannot judge. A `quarantined` agent may judge, but only its
yes or no leaves it: the words of its reason are not carried back.

**A "no" says why.** A judge answers with a verdict and, for a no, one short
sentence on what to change (`verdict(pass, why)`). The agent that wrote the
result is told that sentence on its next attempt, with the `else "…"` words
when the check has them, and it is in the journal (`ensure.failed`, `why`).
`ensure judge "…" else "…"` is accepted for the same reason as any `ensure`.

**A quorum.** `judge by [expert, critic, checker] quorum 2 "…"` asks several
agents (two at least, none twice) and holds when `quorum` of them say yes. The
quorum is from 1 to the number of judges; left out, **all of them must say
yes**. `quorum` goes only with a list. The judges are asked **one after
another** and never see each other's verdicts (the runtime has no parallel
mechanism for model turns inside a check): the asking stops as soon as the
outcome is decided, either the yes needed are in or too many have said no for
the quorum to be reached, and a judge not asked is not paid for. A judge that
gives no answer, or whose model cannot be asked (a limit, a denied kind of
data), counts as a no. When the check fails, the writer is told the reasons of
the judges that said no (`critic: it never says when`), the same sentence once,
and the `else` words. One `judge.voted` event per such check says who voted
how, the quorum, who was left out and whether it passed; each asked judge's
turn is its own `agent.turn`. A turn already on the journal for the same
judge, the same question and the same result at the same step is read back,
never asked again, so a resumed or replayed run calls no model and `leash
audit` finds nothing missing.

**A rubric: criteria with a name.** What a business holds its copy to is
said once, and judged line by line:

```
rubric brand_voice {
  "speaks as 'we', never as 'I'"           // a `must`, as every line is unless it says
  must "promises nothing the product cannot do"
  should "uses at most one emoji"
}

task describe -> copy: Text {
  goal:   "Two sentences about {product}."
  ensure copy.words <= 40
  ensure judge by expert rubric brand_voice else "in the voice of the shop"
  ensure judge by [expert, critic, checker] quorum 2 rubric brand_voice
  ensure judge rubric brand_voice            // the agent that wrote it judges
}
```

A `rubric` is a list of criteria, each a text in quotes, declared at the top of
a file and named like a `rule`. `ensure judge [by …] rubric NAME` takes the
place of the question in quotes: **each criterion is put to the judge as a
question of its own** (so each is a judge turn, priced, masked, journaled and
read back on a replay as any other), and with a list of judges and a `quorum`
the quorum is read **for each criterion**, with the same early stop. A `must`
(the default) that does not hold refuses the result; a `should` is judged,
journaled and told to the writer, and refuses nothing by itself. A rubric holds
at least one `must`, and a task cannot rest on a rubric alone, as it cannot on
a `judge`.

The refusal **names the criteria that failed**: `rubric brand_voice not met:
fails "speaks as 'we', never as 'I'" (critic: it says I); should "uses at most
one emoji"`, with the reason each judge that said no gave. That is what the
writer is told, with the `else` words. The writer is also shown the criteria
before it writes, among what its result must meet (a `should` as "preferably").
One `judge.voted` event per check carries the `rubric`, each criterion with its
votes (`criteria`: `criterion`, `must`, `passed`, `votes`) and the criteria that
`failed`. In a test, a judge's lines answer in turn, one for each question it is
asked: a rubric of three criteria takes three lines for an attempt, in the
order written, and the last line answers every question after.

A rubric is a declaration like a `rule`: in any file of the program, `public`
for the members of a workspace that `use` it ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *An organization*).
House rules take `ensure judge rubric NAME` too (the agent they are written for
judges). `leash learn` ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)) proposes a criterion for a rubric when the same
refusal keeps coming back.
**A cascade.** `judge by [haiku, sonnet] cascade "…"` puts the cheap judge
first and asks the next only when the one before **said no or was not sure**;
the verdict is that of the judge asked last. A judge asked in a cascade (all
but the last) is given one more thing to say beside its verdict: `sure`, an
optional `Bool` of the `verdict` tool, false when the result could be taken
either way or the judge cannot tell from what it has. **Unsure is exactly
`sure: false`**: a judge that leaves `sure` out, or a host that cannot say, is
sure. So a sure yes ends the asking (the rest are not asked, nor paid); a no,
an unsure yes, or no answer at all (a judge that cannot be asked counts as
unsure here) goes on to the next; and the last judge asked decides, its `sure`
ignored (it is not asked for it): its yes passes the check, its no fails it,
and the reason the writer is told is its reason alone. `cascade` goes only
with a list of two or more judges, in the order they are asked, and **not with
`quorum`**: a quorum counts yes votes and a cascade lets the last word be one
judge's, and neither means anything inside the other (a program that writes
both is refused). The `judge.voted` event of a cascade says `cascade: true` and
`decided_by`, and each vote carries `sure` (when false) and `escalated` (when
the next judge was asked after it); a judge's `agent.turn` carries `sure`. The
question put to a judge in a cascade is not the question put to one alone, so
the two never read each other's verdicts back from the journal.

**Sampled judging.** `judge by expert "…" sample 10%` (or `sample every 10`)
spares a judge's turns once a step has a record that can be trusted: a share of
the runs is judged, the others pass on the checks the engine computes. A step
is *trusted* after `after N` (default 10) judged runs in a row that passed;
the first run a judge refuses ends that, and the next `back N` (default 20)
runs are judged in full, whatever the share says. Written in full:
`sample 10% after 20 back 50`, `sample every 10 after 5`. The share is 1% to
99%, or `every` 2 and more. A share is told by the run: whether a run falls in
it is a function of the run's id and the step, so the same run asked again
answers the same (and a test run's id is not chosen, which is why tests use
`every`); `every N` counts the runs that were not judged since the last that
was. What the state needs, it keeps where the engine keeps what the runs of a
program share, the team's board, under names that begin with `$judge:` (no
program can post one): per judged check, its streak, its window, and its count
of runs not judged. A step is named by its task, its fingerprint and the check,
so **a task that was changed has no record**. A run's decision is made once, at
the first attempt that reaches the check, and written on the journal before it
is acted on (`judge.sampled`: `decision` `judged` or `skipped`, `why`, and the
figures it was made from); played again, a run reads it back and never decides
anew, so replay moves no figure and calls no model. A run that was passed over
stays passed over for the later attempts of the same step (another check may
have refused it); its check is written `ensure.passed` with `sampled:
"skipped"`. A run with no board to keep the record is judged. Only the first
attempt of a run uses a slot of the window. `sample` goes only with `by` (the
judge that is not named has no record to be named by), it composes with
`cascade`, `quorum` and `with`, and it is for a check a task has other checks
beside: as always, a task cannot rest on judges alone, sampled or not.
`leash steps` says, for each step, how many runs were judged and how many were
passed over.

**A judge that looks.** `judge by vision "the first frame shows the product"
with [frame1, frame2]` shows the judge what the list names, in order, beside the
result. The names are those of the program (what the workflow reads, what an
earlier task handed in, a value of the task's own): an `Image` (the path of a
picture file, read from where the engine was started or the program's folder),
a `Url` or a text that names a picture (`https://…/shot.jpg`; the provider
fetches it), or a text that is **not** a picture, which is shown in words (a
transcript of a recording: `with [frame1, transcript]`). A recording is not
shown to a judge, only what it says: `with [memo]` where `memo` is an `Audio` is
an error, and the transcript of a task that hears is a text like another. A file
that is not there, or that is not a picture by its first bytes, is a no that says
so, and no judge is asked. What is shown goes into the question the judge reads
from the journal: a judge shown another picture is asked again. The agent must
be of the `anthropic` provider, or of the `openai` provider (any server that
takes chat completions with images) not asked for its answers as JSON text
(`tool_calls: json`): any other, and a media model (`does:`), is refused where
the program is read, and a judge held as a value, when it is asked. **A picture
cannot be masked.** What a data policy masks or denies to a model is looked for
in words, so a judge under a policy that masks or denies something to its model
is not shown pictures (refused where its agent is named, else when it is asked);
the words of the question, the result and the transcripts are masked for each
judge as ever. Whether the model the agent names can see is the program's
word: a server that answers an image with an error gives no answer, which is a
no. A judge's `agent.turn` names what it was shown (`media`, by file name).

Comparing a value that does not exist (a misspelt field) is an error, not an
equality: the `ensure` fails and says why.

**Types are checked before anything runs.** A field that does not exist
(`lead.sight`), a number compared with a text, an `ensure` that is not true or
false, a result of the wrong shape, a value built with a field missing: each is
refused at compile time, with the fields the type does have. Where a type
cannot be known before the run (a context value, the answer of a tool), nothing
is claimed and the run decides.

Expressions are pure and small. Anything heavier is a tool.

| On | What there is |
|---|---|
| anything | `==  !=`, `&& || !`, `.exists` |
| numbers | `+ - * / %` (whole numbers: `7 / 2` is 3), `< <= > >=` |
| text | `.len`, `.words`, `.lower`, `.upper`, `.trim`, `.host`, `.contains(x)`, `.contains_any(list)`, `.starts_with(x)`, `.ends_with(x)`, `.language` (`"de"`, or `"und"` when it cannot be told), `.in_language(code)`, `"… {value} …"` |
| lists | `.len`, `.first`, `.last`, `.at(n)` (from 1), `.sum`, `.contains(x)`, `.all(x => …)`, `.any(x => …)`, `.filter(x => …)`, `.map(x => …)`, `.join(", ")` |
| types | `Type { ...source, field: v }` |

Also: `range(1, 5)` (the numbers 1 to 5), `min(a, b)`, `max(a, b)`, `today`
and `started` (the day and the moment the run began, the same however often it
is played).

**Math.** Numbers in a program are whole: an amount is held in cents (or
any unit), so nothing is ever a float, and nothing is ever 0.1 short. The
functions of the language do the rest:

| Function | Gives |
|---|---|
| `abs(n)`, `pow(n, e)` | `Int` |
| `div_round(a, b)` | `Int`: a / b to the nearest, a half away from zero, as accounts round (`div_round(5, 2)` is 3) |
| `scaled(text, places)` | `Int?`: the number a text writes, times ten to the places, however it is written: `scaled("1 060,00 €", 2)`, `scaled("£1,340.00", 2)` and `scaled("CHF 1'250.50", 2)` are 106000, 134000 and 125050. Of a comma and a dot, the last is the decimal mark; one alone is, unless exactly three digits follow it and the number does not start with 0. None when there is no number, or one with more decimals than `places` |
| `decimal(n, places)`, `grouped(n, places)` | `Text`: `decimal(106050, 2)` is `"1060.50"`, `grouped(106050, 2)` is `"1,060.50"` |
| `add_days(date, n)`, `days_between(a, b)`, `weekday(date)` | on dates written `YYYY-MM-DD`: `add_days("2027-03-30", 15)` is `"2027-04-14"`, `days_between("2027-03-08", "2027-04-05")` is 28, `weekday("2027-04-05")` is `"Monday"` |
| `date_in(text)` | `Text?`: the first date a text writes, however it is written (`"8 mars 2027"`, `"March 5th, 2027"`, `"20.3.2027"`, `"03/30/2027"`, `"2027-03-08"`; month names in English, French, German, Spanish, Italian and Finnish), as `YYYY-MM-DD` |
| `padded(n, width)` | `Text`: zeros in front up to the width: `padded(7, 3)` is `"007"` |
| `json(value)` | `Text`: any value written as JSON, a text quoted and escaped |
| `json_at(text, path)` | `Text?`: what a JSON text holds at a path: `json_at(rates, "to_eur_per_100.USD")` is `"92"` |
| `csv_rows(text)`, `csv_header(text)` | `List<List<Text>>`, `List<Text>`: a CSV file's rows under its header (quoted fields read), and its header |
| `labelled(text, label)` | `Text?`: what follows a label on the first line that starts with it: `labelled("From: a\nReceived: 2027-03-09", "Received")` is `"2027-03-09"` |
| `read(path)` | `Text`: a file of the program's directory, read where it is needed: a text file as it is, a PDF by the text it shows, a Word `.docx` by its paragraphs. Kept to the program's directory, as the engine's file tools are |
| `files(pattern)`, `file_exists(path)` | `List<Text>`, `Bool`: the program's files that match a pattern (`files("data/invoices/*.pdf")`), and whether one exists |
| `T.from_csv(text)` | `List<T>`: a CSV text as records of a type, each field from the column of its name (capitals, spaces and dashes aside; other columns left out). A field is a `Text`, an `Int`, a `Bool` (yes/no, true/false), one of a few texts, or optional (an empty cell, or no column, is none). A cell that is not what its field is stops the run, naming the row and the field: `OrderLine.from_csv(read("data/orders.csv"))` |
| `T.from_json(text)` | `T`: a JSON text as a value of a type, held to it: `Rates.from_json(read("rates.json"))` |

A program's own `fn` of the same name comes first (`range`, `min` and `max`
cannot be taken).

**`.to_*` and `.is_*`.** As in Rust, what a value turns into and what can be
asked of it are written after it, with `()` or without when nothing is
given (`t.is_empty` or `t.is_empty()`). A program's own method of the same
name comes first.

| On | Asks | Turns into |
|---|---|---|
| text | `.is_empty`, `.is_blank`, `.is_digits`, `.is_decimal(places)` (`"18.50".is_decimal(2)`), `.is_int`, `.is_number` (any written number, `"1 060,00 €"`), `.is_date` (`YYYY-MM-DD`, a real day), `.is_email`, `.is_url`, `.is_upper`, `.is_lower` | `.to_int` (`Int?`), `.to_cents` (`Int?`, as `scaled(t, 2)`), `.to_scaled(places)` (`Int?`), `.to_date` (`Text?`, as `date_in`), `.to_upper`, `.to_lower`, `.to_words`, `.to_chars`, `.digits` (the digits alone), `.without(chars)` (`"1'060,00".without("',")`), `.trim_start`, `.trim_end`, `.strip_prefix(p)` / `.strip_suffix(s)` (`Text?`), `.find(t)` (`Int?`, from 1), `.count_of(t)`, `.repeat(n)`, `.labelled(label)` (`Text?`), `.currencies` (`List<Text>`: the currencies it mentions, by code: `"£1,340.00 (EUR 1,567.80)"` gives `["GBP", "EUR"]`) |
| date (a text `YYYY-MM-DD`) | | `.add_days(n)`, `.days_until(other)` (`Int`), `.weekday` |
| IBAN (a text) | `.is_iban` (its country's length and its check digits, mod 97) | `.to_iban` (`Text?`: the first IBAN a text writes, checked, compact: `"Pay to: de89 3704 0044 0532 0130 00"` is `"DE89370400440532013000"`), `.iban_country`, `.iban_printed` (in groups of four) |
| `Int` | `.is_zero`, `.is_positive`, `.is_negative`, `.is_even`, `.is_odd` | `.abs`, `.signum`, `.pow(e)`, `.div_round(b)`, `.min(b)`, `.max(b)`, `.clamp(lo, hi)`, `.to_decimal(places)`, `.to_grouped(places)`, `.to_money` (cents written `"4,920.09"`), `.padded(width)` |
| `List<Int>` | `.is_empty` (any list) | `.min`, `.max` (`Int?`) |
| anything | | `.to_text`, `.to_json` (a record as an object: `{ state: "done", ...doc, total: t.to_money }.to_json`) |

Lists also take, as Rust's iterators do: `.find(x => …)` (the first item a
condition keeps, or none), `.position(x => …)` (where it stands, from 1),
`.sum_by(x => …)`, `.max_by(x => …)`, `.min_by(x => …)` (the item that gives
the most or the least, or none) and `.sort_by(x => …)` (by a number or a text);
`.flat_map(x => [...])`, `.filter_map(x => …)` (keeps what is not none),
`.take_while(x => …)`, `.skip_while(x => …)`, `.unique_by(x => …)` (the first of
each key), `.group_by(x => key)` (`List<(K, List<T>)>`, in the order keys come)
and `.partition(x => …)` (`(kept, left)`: `let (paid, open) = xs.partition(…)`);
and without a function: `.enumerate` (`List<(Int, T)>`, counted from 1, as
lists are: `for (i, f) in files.enumerate`), `.zip(other)` (pairs, as long as the
shorter), `.flatten` (a list of lists made one) and `.chunks(n)`.

A function given to a method may be a block, as a closure is in Rust:
`lines.map(l => { let cents = l.qty * l.unit_cents  cents.to_money })`, its
`let`s then the value it gives (`(i, p) => { ... }` too). Braces that open
fields (`x => { x, double: x * 2 }`) are a record, not a block.

A record written with braces takes a name alone for a field of that name, as
Rust does: `{ rule, detail }` is `{ rule: rule, detail: detail }`, and so does a
named one (`Verdict { rule, ok: true }`). A field may also be named in
quotes, as JSON names it, key words included: `{ "for": "applicants",
state: "waiting" }` (a quoted name is still letters, digits and `_`).

In a text, `{...}` holds a value; `\{` and `\}` are braces. A brace that
cannot begin a value is a brace without the backslash: one at the end
(`text.contains("{")`), one before a `}` (`"{}"`, `"{ }"`), and one before a
JSON key (`"{\"for\": \"applicants\", \"n\": {n}}"` holds `n`'s value and
its own braces). A brace opened elsewhere and never closed is still refused.

**Files.** `read_file`, for a model as for a program, reads PDFs (the text
they show) and Word `.docx` files (their paragraphs) as it reads text. A PDF
of scanned pages has no text: that is said, and an agent that reads images
is the one to give it to.

```leash
let total = doc.stated_total.to_cents ?? 0       // "1 060,00 €" is 106000
let due   = doc.date.to_date?.add_days(doc.net_days)
let ok    = doc.number.digits.is_digits && total.is_positive
say "pay {total.to_money} EUR by {due ?? "?"}"
```

| On | More |
|---|---|
| text | `.split(", ")`, `.replace("a", "b")`, `.lines`, `.int` (the number it spells) |
| lists | `.sort`, `.unique`, `.reverse`, `.take(n)`, `.skip(n)`, `.count(x => …)`, `a + b` (end to end) |
| anything | `.or(other)`: the value, or `other` when there is none |

`text.numbers` is the list of the numbers a text holds, each as its value:
thousands commas taken out, and no zero ahead of the whole part or after
the decimal part, so that one number written two ways reads the same.
`"EUR 21,280.00 on 2027-02-09"` holds `"21280"`, `"2027"`, `"2"` and `"9"`;
`"24,200.00"` and the `"24200.0"` a Python program prints are both
`"24200"`. It is what a check that no number is made up compares. (A sign
and a decimal point with no digit before it are not read: `-5` holds `"5"`.)

In a task's own checks, `worked_out` is everything its tools answered in
the attempt being checked and the attempts before it, as one text (a number
its code printed before a refusal is no less worked out after it): a check can count as given what a
tool worked out (`worked_out.numbers.contains(n)`). The agent is told what
the name holds when a check reads it.

`.int`, `.first`, `.last` and `.sum` give no value when there is none to give
(a text that spells no number, an empty list): follow them with `.or(…)`
where that can happen. `today` and `started` are the language's own names.

A value written inside `{…}` may hold a text of its own, as long as it stays
on its line: `"note: {note ?? "none given"}"`.

<!-- spec:end -->

<!-- spec:begin "A check holds what it reads, and no more" level=3 -->

### A check holds what it reads, and no more

A check is exact about what it reads and silent about the rest.
`note.contains(name)` is passed by the name alone: a real model handed in
"Ana", and the task was done. `lead.reason.words >= 4` is passed by any four
words: another handed in one of the task's own checks as its reason. The
language makes a check easy to write. Three things are there so that it is
also a good one.

**The engine refuses what is never a result.** Before any `ensure`, in every
program, a text that is the task said again is refused: an attempt like
another (`output.rejected`), told to the next one.

| Handed in | Refused as |
|---|---|
| the task's goal, word for word, or a text that holds its first six words | its goal said again |
| one of its `ensure`, as it is written or in its `else` words | one of its checks said again |
| the `system` of its agent, or its own | what its agent is told |
| `<text>`, `<note>`, `<Ana's note>` | a place left to fill in |
| `reason`, for the field `reason` | its own name |

Each text of a record is read this way on its own. Left alone: a goal that
is only a value (`goal: "{text}"`: a task may have to give back what it
read), a goal of fewer than four words (`goal: "Welcome {name}"` has
"Welcome, Ana!" for its result), a check one word long (`"yes"`), and one of
a few texts (`"strong" | "weak"`), which is a choice and not a text someone
wrote.

**A test says what the checks would let through** ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)). Wrong results are
made from the right one a test hands in, and played against the task's
checks with no model. What gets through is said, and closing it is a line:

| So that the text | Write |
|---|---|
| is a sentence, not a word or a name | `ensure note.words >= 8` |
| stops | `ensure note.words <= 40`, or `fix: note.first_words(40)` |
| is not what the task read, given back | `ensure reply.lower != said.lower` |
| names what it must name | `ensure note.contains(name)`, with a floor on its length |
| shares a word with what it is about | `ensure summary.split(" ").any(w => w.len > 4 && notes.lower.contains(w.lower))` |
| is taken from a source | `ensure check fetch_page(url: source).contains(quote)` |
| means what it must mean | `ensure judge "the reply answers this memo: {said}"` |

**What a text means is read by a model, and that model is measured.** No
computation tells an answer from a sentence beside the point: `judge` is
there for that. A judge is a model too, and one that cannot say no is no
check. `leash test --holes ask` puts to each judge, for real, the wrong
results it alone stands against and the right one its test hands in, three
times each ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)); a judge named with `by` (one agent or a quorum) is asked
as it is in a run. Say a criterion plainly and in the positive ("the reply
answers this memo", not "the note promises nothing"), and measure it: what
was measured here, on models run on this machine, is in [§14](https://github.com/nooticr/leash/blob/main/SPEC.md#14-what-this-version-does-not-do-yet).

<!-- spec:end -->

<!-- spec:begin "What no check read is said" level=3 -->

### What no check read is said

A run that ends `done` says what it took on trust. For each result it
accepts, the engine plays against the task's own checks the two wrong
results of [§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language) that need nothing but the checks: an answer beside the point
("I'm sorry, I can't help with that.") and a text that does not stop. A
text both get through was read by no check of its task: whatever came
back would have been taken. The run goes on, and says so at its end:

```
-- taken as handed in: no check of its task read what these say, and a wrong answer there
   would have ended this run the same way
     main/plan       `plan.analysis`, `plan.tasks[].type`, `plan.tasks[].description`
     main/content[]  `content`  (3 results)
   to hold one: an `ensure` in its task (`leash test` says which wrong results get through);
   to say a text is free: `unchecked: ok` in its task; `--unchecked fail` makes this a failure
```

- It is on the record: `task.done` carries `unchecked` (the texts), and
  `run.done` the list for the run. `leash status`, the library's
  `Run.unchecked`, and what an exposed workflow answers its caller ([§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server))
  give it too. With `--quiet yes` it is printed on the error stream.
- `leash run --unchecked fail` ends with `4` when the list is not empty:
  for whoever reads the exit code and not the lines.
- `unchecked: ok`, in a task, says its text is free: taken as it comes, and
  nothing said. It is the one way to silence the line, and it is in the
  file.
- A task whose result is choices alone (`true` or `false`, one of a type's
  few texts, a record or a list of these) may go without any `ensure` when
  it says `unchecked: ok`: there is no text in it for a check to read, and a
  check that has the model agree with what the program already knows only
  costs attempts. Played with Qwen3.5 0.8B on fourteen support emails, such
  checks ended two of them: told it was refused, the model handed back the
  same reading three times. The program decides from such a reading; where
  it knows better, it says so in a `let`, not in a check. Any other task
  still says what "ready" means.
- Not listed: a result a person provided, one an agent with `does` gave
  (another program answers for it), a text a `judge` or a `check` of its
  task reads, a text bounded in length (the long text is refused: `leash
  test` still says what an answer beside the point gets through).
- `leash analyze` says it before any run: `warning[unchecked]` on a task
  that writes no check at all.

What this is, and what it is not. The engine cannot know that a text is
wrong: nothing but a check can. What it holds to is that `done` never
hides that nothing looked.

Two more things are said and not passed over. A text the program sends
(a goal, a `system`, a judge's question, a `say`, a `fail`) that names a
value which cannot be worked out is an error, with the name and the
reason; the model is never sent `{?}` in its place. And a handler of the
application that failed while the run went on (`on finalize { call … }`)
is said at the end of the run, with what it answered, though the run's
result does not rest on it.

<!-- spec:end -->

<!-- spec:begin "Rules: a condition with a name" level=3 -->

### Rules: a condition with a name

```
rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")
rule signed(t: Text) = t.ends_with("Tiphaine") && brief(t, 40)

task write -> note: Text {
  goal:   "A note to {lead.name}"
  ensure signed(note)
}
```

An `ensure` says what one result must be. A `rule` is the same kind of
condition, written once at the level of the file, given a name, and asked
wherever a condition goes: an `ensure`, an `if`, a `repeat … until`, a gate's
`require`, another rule. It adds no power, it removes the copies: the house
style, the legal limits, what "a valid lead" means are written in one place
and changed in one place.

A rule is a plain condition on the values it is given: it reads nothing around
it, calls no tool and no model (`check` and `judge` stay in `ensure`), and
cannot ask itself. Its values are typed, and its result is true or false; the
compiler checks both where it is declared and where it is asked. An agent held
to a rule is told what the rule means, before it starts and in every refusal:
a name alone would tell it nothing.

<!-- spec:end -->
