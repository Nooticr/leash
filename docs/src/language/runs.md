# How a run is played

<!-- spec:begin "11. How a task runs" level=2 -->

## 11. How a task runs

**The agent never owns the control flow.** The engine drives its loop, one
model turn at a time.

1. The engine sends the model the system prompt, the goal, what the task may
   read, every `ensure` the result will be held to, and the task's tools only,
   plus `submit` to hand in the result. A check that has a value written into
   a text is shown with the value in place (`note.contains("60 errors")`),
   quoted as one text whatever it holds; a refusal names the check as it is
   written and says what the text was. Braces alone say nothing to a model.
   What a type lists is said in words beside the checks (`choice.team` is
   one of these, written exactly: billing, technical, account, product),
   for the result, its fields and the items of its lists: the shape alone
   reaches a small model late.
   **The goal may say what the engine adds after it.** `{checks}` is the
   list of what the result is held to, each check as it is written with
   its words beside it; and, inside a `repeat`, `{rounds}` is what the
   loop aims for with what the earlier rounds handed in ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)). Each is put
   where the goal names it, and not a second time: a reader of the file
   alone then knows that the model is told its checks before its first
   answer, and what a second round is told of the first.

   ```
   goal: "Write this in Python, as a class named Stack: {job}\n{rounds}\nIt is accepted only if:\n{checks}"
   ```

   A value of the program by one of these names is the program's, and
   read as such. `leash analyze` gives `hint[unsaid-rounds]` on a task in
   a `repeat` whose goal does not name `{rounds}`: it is told them all the
   same, and no line of the file says so.
2. The model asks for a tool. The engine reads the placeholders it wrote back
   as the values they stand for ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *Data in flight*), checks the allowlist
   (`tool.denied`), the contract, where the call goes and what it is given
   (`egress` and `deny ... to tool`, `tool.denied`) and the gates
   (`gate.blocked`), then calls the tool itself (`tool.called`,
   `tool.returned`) and gives the result back to the model.
3. The model calls `submit`. The engine compares the output with its type (a
   text with nothing in it is not a result, whatever the checks say, and
   neither is the task said again: [§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)), then evaluates each `ensure`. All that fails is reported at once, with what was
   measured (`line.words is 7`, `tag is "Founded"`), and for a check over a
   list (`metrics.all(m => ...)`) with the first item it does not hold for;
   once one has failed, a `check` or a `judge` is no longer paid for.
4. Everything passes: `task.done`. Otherwise `task.attempt_failed`: the next
   attempt is given every refusal so far, not the last alone, then the failure
   policy applies. Where no `on fail` says, on the task, its agent or a
   workflow above, it is `retry 2` then `abort`: three attempts, then the
   run fails with the reason, and the role it was started as is told when
   nobody else was.
   Every refused attempt has a kind ([§7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks), failure kinds): a failure of a tool
   or a model is read into `transient`, `auth`, `quota`, `validation`,
   `capability` or `unavailable`; a result that did not pass is `output`.
   An `on fail` that names the kind says what happens; the others are as
   they were.

**How the result comes back.** A model with tool calls of its own hands
its result in by calling `submit`, whose argument has the result's shape.
For `provider: anthropic` and a task with no tool of its own, there is
nothing to call: the answer is asked for under the result's shape (a
structured answer), and what comes back is the result. Measured on Claude
Haiku 5.5, a tool to hand in through costs 375 tokens a call before a word
of the task, a shape 188. The shape sent is the type; the bounds the API
does not take (a length, a range, a count) are left out of it and held by
the engine on what comes back, as they always are. The tool is used as
before where a type has no such shape (a tuple, a type that holds itself),
where a server behind `url` refuses the request, and for a task whose
shape the model declines to answer under: a result with a field named
`thoughts` was declined by that API as "reasoning_extraction" three runs
in five, and handed in through the tool every time.

**What a call costs to read, and what was tried to send less.** On Claude
Haiku 5.5 a run of the five held programs of `compare/` reads about 9,700
tokens where the same workflows written in Python with the same checks
read 4,200 (ten runs of each). Three cuts were made and measured on that model, and none was
kept:

| Cut | What a call read | What came of it |
|---|---|---|
| no shape: one text asked for as the answer itself, a record as one JSON object whose form is said in the task | 190 to 340 tokens less | ten runs of each program: two in ten handed in a text inside a code fence, three in ten a list one item short, **none refused by a check** |
| a check told in its words alone, its condition left out | 150 tokens less | twelve calls of one task: the model reasoned for 120 tokens more |
| a value the goal writes out whole not given again under its name | 70 tokens less | the same twelve calls: 220 tokens more of reasoning |

Reasoning is paid as output, five times the price of what is read: with
the last two cuts together a call read 220 tokens less and cost a third
more. Over ten runs of the five programs, the run read 7,800 tokens with
the cuts and 9,700 without, and cost 0.0067 dollar with them and 0.0062
without. What is said twice is what the model does not have to work out.
The same run in Python with the same checks reads less and costs as much
as the cuts (0.0067 dollar), for the same reason. So the engine sends what
it sent: the shape, each value under its name, each check as it is
written.

**What is the same from one call to the next is kept.** Over Anthropic's
API, the start of every call (the tools, the system text and the result's
shape) is marked for the provider to keep, and read back at a tenth of the
price (a twentieth on Claude Opus 5.5 and Sonnet 5.5, a fortieth on Fable
5.1 and 5.2); writing it the first time costs a quarter more. A task's
checks follow the system text there, instead of closing the message, when
they read the same for every item the task is played on; checks written
with the item's values stay in the message, where no other item would read
them back. What changes stays in the message: the task, what it reads, and
every refusal so far. A run's `cost` counts what was read back
(`cache_read`) and written (`cache_write`) apart, and its money prices
them as the provider does. Measured on the fourth race (`compare/race4`,
Claude Haiku 5.5, five runs to the end, every mark right): a run sent
55,000 tokens afresh and read 65,000 back, where it had sent 121,000, and
cost 0.0148 dollar where it had cost 0.021; the same workflow by hand in
Python cost 0.019, in LangGraph 0.016. Under the provider's least length
(512 tokens on the current models), nothing is kept and nothing more is
paid.

The other providers keep the start of a prompt they have seen without
being asked, so what they need is a start that does not change: the checks
follow the system text over the `openai` door too, to OpenAI and to any
server of its shape. OpenAI is also told which calls belong together (one
key for an agent on a task, which says nothing of either), so that they go
where their start is held. What each server held is read in its own words
(`prompt_tokens_details` for OpenAI, vLLM and most others,
`prompt_cache_hit_tokens` for DeepSeek, `timings.cache_n` for llama.cpp's
server, which serves the models on this machine) and counted as
`cache_read`. A Claude model's share of the input price is known; another
provider's changes from one model to the next, so a program says it in the
agent's price, `cached: "0.125"`, and where it does not, a token read back
is counted at the whole input price, which is never less than it cost.
Measured on this machine, with Qwen 2.5 1.5B sorting four messages: from
the second message on, 140 of each call's 190 tokens were read back, and a
call took 0.64 second instead of 1.56 (the first call also warmed the
model up). A model asked for one JSON object (`tool_calls: json`, and the
models on this machine) keeps its checks in the message, where it was
taught to read them.

None of this has to be taken on trust. `leash explain <program>` plays the
program's tests and prints each turn as the engine made it: the system
text, the message word for word, the shape the model is held to, the tools
it may call, and, for an attempt that follows a refusal, what was added:

```
main/answer  (agent desk, attempt 1)
  system
    | You are a billing support specialist. ...
  sent
    | What you can read:
    | { "team": "billing", "ticket": "Subject: Unexpected charge ..." }
    |
    | `reply` is accepted only if every one of these holds:
    | - the reply begins with "Billing Support Response:"
    | - a reply, not a heading
    |
    | Your task: Answer this support ticket. Begin with "Billing Support Response:"
  to hand in (the shape the model is held to)
    | {"reply":{"type":"string","minLength":1}}
  the test has the agent answer
    | submit({"reply":"Thanks for writing in, we will look into the charge."})

main/answer  (agent desk, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: reply.starts_with(opening(team)) ...: the reply begins with "Billing Support Response:"
    | The result must get past all of these at once.
```

`--test NAME` and `--task NAME` show one test or one task.

Before the turns, it says what the program leaves to the engine: what no
line of the file says, and a reader of the file alone would have to guess.
Who does a task when no agent is written, what a result is held to when no
`ensure` is, what happens when it fails and no `on fail` says, how a loop
keeps what its items yield, what a `repeat` tells each of its tasks.
`--unsaid yes` prints that part alone, and needs no test:

```
$ leash explain compare/leash-short/evaluator --unsaid yes
what this program leaves to the engine: no line of it says these

  every task
      the model is sent the task's goal, the values the goal names, the checks in words
      and the shape of what to hand in (below, word for word, as the tests play it)
      an answer is refused when it is not of the task's type (another shape, a value its
      type does not list, a text with nothing in it) or when an `ensure` does not hold
      a refused answer is said back to the model with the reason, and that attempt is over

  workflow main: no `agent:` written, its tasks are done by `model`, the program's only agent
    repeat up to 4 until verdict.evaluation == "PASS"
        the condition is read at the end of each round; when it does not hold after
        round 4, the workflow fails
        `attempt` is told the condition, the round it is, and what every earlier round
        yielded with what was said of it (`verdict`, whole)
        `verdict` measures the round's work (the condition reads it, the round does not
        yield it): told nothing of the loop, so that it says what is so
      attempt
          no `ensure` written: any `Attempt` is accepted, provided something is handed in
          no `on fail` written: 3 attempts in all, then the run fails with the last reason and whoever began it is told
      ...
```

Three readers who had never seen the language were given the short programs
of `compare/leash-short` and seven questions on what they do; three others
the same questions on the published Python. The Python was read whole in
its own lines. Of the Leash, three questions in seven were answered from
the file, two in part, and the rest were guesses, the same for every
reader: the order a parallel loop gives its results back in, what becomes
of an answer outside its type or with nothing in it, and what the second
round of a loop knows of the first. They are what this listing says: three
more readers, given it beside the file, answered all seven from what they
read (compare/README.md has the questions and the figures).

The same was tried on programs that write their checks and their `on fail`
(`compare/leash`), against the same checks written in Python with a helper
of 58 lines, ten questions, three readers a version. The Python: ten in
ten. The Leash files alone: eight, and the two wrong answers were given as
read, not as guesses. That the model is told its checks before its first
answer, and that a round of a `repeat` is told what the round before
handed in, are in no line of a program; a reader who does not know the
language concludes they do not happen. With this listing beside the
files: ten in ten. Whoever reads a program without knowing the language
needs it.

The contract is told, not discovered. Run on fourteen Claude models, from Haiku
4.5 to the largest, a task whose rules had to be found one refusal at a time
failed on every one of them; told its checks, what it measured and all it had
been refused for, the same program finished on all of them.

Every tool call an agent makes carries a key that names it: this run, this
step, this tool, these arguments. Replayed after a crash or tried again, it is
the same key (sent as `_meta.idempotencyKey` to an MCP server), so a tool that
writes can do the thing once. The order in which the arguments are written
does not change the key; the same call made again within one attempt is
another call, with a key of its own. A call that failed, or whose answer was
lost, may have done its work: asked again, it carries the same key.

A `budget` credit is one model turn, paid before it is taken: even with several
side by side, the last credit is spent only once. `time` counts the time spent
in model turns and tool calls, not the wait for a person. A passing error from
the service (429, 5xx, a dropped connection) is retried by the engine before it
counts as a failed attempt, waiting as its `Retry-After` says, at most 20
seconds a try. What is still failing then is a failure of a kind (`transient`
for a 5xx or a dropped connection, `quota` for a 429), and a program with an
`on fail` for that kind handles it: a `Retry-After` past 20 seconds is then
the program's to wait out ([§7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks), failure kinds).

A tool that may give nothing, `tool company(...) -> Company? get
"/companies/{country}/{number}"`, reads a 404 (or 410) as none: "there is no
such company" is an answer to look at, not a failure of the run. A tool whose
answer is not optional fails on it, with what the service said.

### One process plays a run

While a process plays a run it holds a mark beside the journal
(`run.jsonl.playing`, with its process number and its machine's name). A
second process that tries to play the same run is refused and told who holds
it; a mark whose process is gone is taken over, by one taker only. A mark from
another machine counts while it is fresh: the run renews it each time it
writes. Reading a run changes nothing in it, and an event is written in one
piece, so a reader never sees half of one. Answers to a run's questions are
taken one at a time: of two people answering the same question at once, one
is recorded and the other is told it is no longer open. Without it, a run killed right after a `spawn` began its child a second
time, on a journal the first was still writing.

### Stopping a run

A run is told to stop from outside whoever plays it:

```
leash cancel my-program/ runs/r1.jsonl --as owner --reason "wrong customer"
POST /runs/{id}/cancel          {as, reason, spawned}     the owner's server (§12)
POST /sdr/runs/{id}/cancel      {reason}                  the caller that began it (§12)
```

The word is a small file beside the journal (`run.jsonl.stop`: who, why,
when), so it reaches the run whoever plays it: this process, the server,
another machine on the same disk. The first word stands; a second changes
nothing.

- **Who may.** Whoever began the run, a role that may run the workflow
  (`access.run`) or one that decides in it (`access.decide`); any role
  where the workflow says neither. Anyone else is refused and told who may.
- **What stops.** Nothing new begins: no task, no attempt, no turn of a
  model, no tool call, no question to a person, no `emit`, no `spawn`. A
  `wait` is let go of at once, as is a task that waits on a remote agent.
  What is already under way on the outside (a model answering, a tool
  called) is let to finish, because a call that left cannot be unmade; what
  it gives is put on record and nothing follows it. A model that hands in a
  good result as the word comes has its task kept `done`.
- **What does not happen.** A stopped task is not a failed one: nothing is
  tried again, no `on fail` is played, nobody is asked what to do and
  nobody is told an agent failed.
- **What is played.** Every workflow under way plays its `on cancel`, then
  its `on finalize`, once each, the innermost first, whether it was
  working, waiting on a person or beside a branch that was. The journal
  ends with `workflow.cancelled` for each and one `run.cancelled`, with who
  and why.
- **What it is afterwards.** `cancelled`: not `done`, not `failed`. No
  question is open in it, an answer to one is refused, and it is not played
  again: `leash run` on its journal says who stopped it and exits with `3`.
  It is not undone. A run that had already ended is not stopped either: the
  one who asks is told how it ended.
- **While it is being stopped.** If another process plays the run, it stops
  before its next step, within half a second when it waits, after the turn
  or the call it is in the middle of otherwise. Until then the run's status
  says `cancelling`. If nobody plays it (it waited on a person), whoever
  told it to stop winds it up there and then.
- **The runs it began.** A run begun with `spawn` or by a signal is a run
  of its own and goes on, unless it is asked for: `--spawned yes`, or
  `"spawned": true`, stops those the run began, and those they began.
- **The program changed since.** The run is wound up on the version it
  began on ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs), "A run finishes on its own version"), so its hooks are the
  ones it was begun with. Only a run whose version was not kept (it began on
  an engine that kept none) cannot play its hooks; it is still stopped, and
  its record says the hooks were not played.

An application that embeds the engine gives it a `Stopper` and calls
`stop(by, reason)`; a host that waits long on something of its own reads
`halt` on the turn it is given.

### The plan and the journal

At compile time each step gets a stable address (`1.2.1[3].2`), and each block
(`for`, `if`, `repeat`, a workflow's own `ensure`) a number within its
workflow. The address of a step inside a round is the round's: `[3]` is the
fourth, whether the loop had an `up to` or not. The program has a fingerprint; a run carries it and refuses to resume
under another: it finishes on the plan it started with. The engine keeps
that program for it (next section).

### A run finishes on its own version

A run may park for ninety days (`wait`), for a question, for a signal. The
program may be edited, and the server started again, meanwhile. The run goes
on under the program it began with. The program is not looked up by its name
or its path: the engine keeps it.

- **What is kept.** When a run is played for the first time on a version of
  the program, the engine copies that version beside the run's journal, in
  `.versions/<plan>/`: the `.leash` files, the texts they import, the folders
  of its skills ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)), and the
  `tools.lock` and `models.lock` that were beside them, laid out as they were,
  with a checksum for each. A version is named by its plan ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)): the hash of
  its words, imported texts and skill files, blind to comments and layout, so two runs of
  the same program share one copy. Nothing of the data a program works on
  is kept (the files its tools read and write): those stay where they are.
  A run that cannot have its version kept is not begun.
- **Read back.** A kept version is compiled as any program is, by the engine
  that reads it, and must come out as the plan it is kept under. A copy whose
  files do not match their checksums, or that this engine no longer reads as
  it did, is refused, and the run stays as it is.
- **Which version a run is on.** The one it began on; or the one a person
  carried it to (below). The journal says: the plan on its first line, and
  one `run.migrated` for each move.
- **Playing.** `leash run <program> --journal RUN.jsonl`, `leash serve`,
  `leash cancel`, `leash audit`, `leash status` and `leash fork` read the
  version of the run, whatever the program is now. A parked run resumes on
  it, hooks (`on finalize`, `on error`, `on cancel`) included; a run that is
  stopped is wound up on it; replay and audit use its plan, its steps and its
  tools. The proof that every step was played (below) is made against it.
  Nothing of this calls a model or a tool that the run had not already
  called: a run goes on from its journal as ever.
- **New runs.** A new run (from `leash run`, `POST /runs`, an endpoint, a
  schedule, a signal, a `spawn` or an `emit`) begins on the newest version:
  the program as it is when the command or the server starts. A `spawn` or
  an `emit` of a run on an earlier version begins its run on the newest, by
  the workflow's name; if the newest has no such workflow, the step fails and
  says so (under `leash serve`; from the command line the new process says so
  in its log).
- **Schedules, signals, endpoints.** Only the newest version starts runs:
  its `schedule`s fire, its `on signal` workflows listen, its `expose`d paths
  are served. A `schedule` removed from the newest stops, and one changed
  takes its new time; a run an older version's schedule began goes on to its
  end on that version, and counts, as ever, as "the last run has not ended"
  for the schedule's `overlap`. A run begun through an endpoint the newest no
  longer has goes on, and is answered and watched through the owner's routes
  (`/runs/{id}`); through its endpoint's own routes while the newest has
  that endpoint for the same workflow.
- **Seeing it.** `leash status RUN.jsonl <program>` says whether the run is on
  the newest version or an earlier one. `GET /runs/{id}` gives `plan`,
  `newest` (true or false) and `newest_plan`, `GET /runs` the same for each
  run, and `GET /versions` and `leash versions <program> [--runs DIR]` list
  the versions kept, newest first, with how many runs not ended and how many
  that ended are on each, and whether it can be pruned. When the server
  starts it says how many runs still finish on an earlier version.
- **Pruning.** A version is removed with `leash versions prune <program>
  [--runs DIR] [--dry-run yes] [--ended yes]` and by `leash prune` and the
  server's hourly sweep, after the policy's `keep journals` has deleted what
  it deletes. The newest is never removed. A version a run not ended is on is
  never removed. By default a version that runs which ended are on is kept,
  since those are read, audited and replayed on it; `--ended yes` removes it
  all the same, and those journals are then read as far as the journal goes,
  but not audited. With `keep journals 90d`, a version goes with its last
  journal.
- **A version that was never kept.** A run begun by an engine that kept no
  versions, whose program has changed since, is as it was: it is refused
  with the two plans, and `leash migrate` is what can carry it over.
- **Locks.** A version holds the locks it was last played with: the lock
  written beside the program is copied to its version each time a run is
  played on the newest. A tool that changed on its server holds back a run
  of an earlier version as it does any run (`held`); it is locked again for
  that version with `leash tools lock .versions/<plan>/tree`, which is a
  program like any other.

### The proof that everything was played

Before writing `run.done`, the engine walks the plan (loops unfolded) and
requires in the journal, for each step, the record of its end: `task.done`,
`ask.done`, `workflow.done`, and one `ensure.passed` per workflow `ensure`. It
also refuses a step that finished before the one ahead of it, or a finished
step that is not in the plan. If anything is missing the run ends `failed` with
the list. `leash audit <program> <journal>` runs the same check at any time
and, for a run in progress, lists what is left to play.

`leash audit` also lists every call the run made to a tool that acts ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)),
in order, with its arguments and, when the policy asked a person, who said
yes: what a run did to the world, on one page. A call that was refused (a
gate, a limit, a `require`, a person's no) did nothing and is not there.

Every change of state is one JSON line appended to the run's journal. The live
feed, the history, the audit and the resume all read the same lines. Resuming a
run walks the plan again: what is done is not replayed, a decision already
written (a branch taken, a round judged, an `ensure` passed) is read back and
not made again, and nothing is written twice. An attempt cut short by a dying
process is recorded (`task.attempt_interrupted`) and replayed in full, without
counting as a failure; but each model turn is recorded whole, with a
fingerprint of what it was asked, and a turn the dead process had been
answered is read back, not asked again, as long as the attempt asks the
same thing (`"replayed": true`, no tokens counted). A task that worked with
a tool over several turns pays only for the turn it was cut in. A
half-written last line is removed on resume.

No failure is silent: if nothing told anyone on the way, the run tells those
who decide as it ends, or failing that those named in its `on fail`.

**What a run cost** is read from its journal: `leash status` and
`GET /runs/{id}` give the model turns, the tokens in and out, the tool calls,
the refused attempts and the busy time, and the money spent, per currency, by
the agents that have a `price`. A `judge` is a model turn like any other: it
is on record as one and counted in all of these.

**Carrying a parked run to the newest version.** A run finishes on its own
version unless a person moves it. `leash migrate <program> <journal> [--as
ROLE] [--dry-run yes]` and `POST /runs/{id}/migrate {as, dry_run}` carry it to
the program as it is now, on conditions the compiler checks and says; it is
never done by itself, at a restart or otherwise. `--dry-run` says whether it
can be, and writes nothing.

1. **What was played is the same.** What has already been played is still in
   the program, at the same place, written the same way, fed the same way and
   framed the same way: a loop or a `repeat` that has begun, the branch an
   `if` took, a workflow's own `ensure` that passed, the type of an output, the
   settings and hooks of every workflow the run has entered, and everything
   declared outside workflows (agents, tools, handlers, types, imported
   texts). Everything not reached yet is free to change.
2. **What it waits for is there, and compatible.** The run is at a waiting
   point: a question not answered, or answered and not yet read back, or a
   `wait` begun and not over. The new program must have, at the same address,
   the same kind of step. For a question, compatible is: the same role
   asked, the same name for the answer (steps after it read it by that name),
   the same kind of answer (an `Approval`, or a value) and, for a value, the
   same type, spelled out down to its fields: a type that only gained a field
   is another type, and an answer given to the one is not always an answer to
   the other. For a `wait`: nothing more. Its moment is on record and stays,
   the time written in the new program being for a `wait` not begun yet. The
   engine compares with the version the run is on, which it has; with none
   kept it holds an answer already on record to the new type and the question
   to what the journal says of it. Where the waiting point is gone, or is
   another kind of step, or is not compatible, the move is refused with the
   reason; so too if no step of a loop has the address, or if the waiting
   point is inside a workflow the new program no longer has.
3. **Whoever asks may.** With `--as`, and always over HTTP (a call with no `as`
   is refused), the workflow's `access` rule is the one for stopping a run:
   whoever began it, a role that may run the workflow or one that decides in
   it. The move is on record: `run.migrated` says from which plan to which,
   by whom and when.
4. **Nobody is playing it.** A run being played is refused (`409`); it is
   moved when it waits.

A move can be made again, to another version or back; each is its own. A run
that has ended is not moved. A run refused finishes on its own version.

**Waiting runs move by themselves when it is provably safe.** The program
says what is done with the runs that wait on an earlier version when a new
one is deployed, in its `policy`:

```
policy {
  migrate waiting runs auto
  migrate waiting runs ask for refund, intake
}
```

- **`auto`**: every waiting run the compiler proves can go on in the new
  version is moved; the others stay on theirs. **`ask`**: the same runs are
  proposed to the owner and nothing moves until they approve, run by run
  (`leash versions migrate <program> --run ID`) or all at once (`--approve
  yes`). **`never`**: nothing moves; a run finishes on its version, and only
  `leash migrate` moves it. `for a, b` limits a line to those workflows; a
  line that names a workflow beats one that names none, and of several of
  one kind the most cautious holds. Nothing said is `never`: a program
  written before this existed behaves as it did, and a run is never moved to
  code its owner did not allow to be moved to. The line is not part of what
  a run is carried over on (it says how a move is decided, not what a run
  does): a program may adopt it and move its runs in the same deployment.
- **The proof** is the one `leash migrate` makes, run by run, and nothing
  weaker: what was played or decided is still in the program, at the same
  place, written the same way, fed the same way, framed the same way; what
  the run waits for is there and compatible. In addition, a run is moved by
  itself only if it waits at a question or a `wait` (a run cut short, or
  held, goes on from where it is, on its version) and only if its own
  version is kept, so that what it waits for is compared with what it was.
  A run that fails the proof stays, and the reason is the compiler's own:
  ``step `refund` (1.2) was played, and has changed since``.
- **When.** When `leash serve` starts, before any run is played, so a run
  whose moment has come is played on the new version; every hour, for runs
  that reached a place they can be moved from since; and when `leash
  versions migrate <program> [--runs DIR] [--dry-run yes] [--approve yes]
  [--run ID] [--as WHO]` is run. There is no hot reload: deploying is
  starting the server on the new program.
- **How a move is made.** Under the mark that says a process plays the run
  (a run being played is not moved), the new version is kept beside the
  journals, and then one line is written: `run.migrated`, with `from`, `to`,
  `by` (`auto`, or the person), `policy` (`auto` or `approved`) and `proof`
  (how many steps were played and compared, which, and where the run waits).
  The line is the commit: a crash before it leaves the run on its version,
  whole; a crash in the middle of it leaves a half line that is cut off when
  the run is next played; a version kept and not written to is a version no
  run is on, which pruning removes. Replay, `leash audit` and the chain of
  hashes read a moved run as they read any other.
- **Before deploying.** `leash versions plan <program> [--runs DIR] [--json
  yes] [--check yes]` says, for each run not ended that is on an earlier
  version, whether it would move and, if not, why, and what the policy would
  do with it. Nothing is written. With `--check yes` it exits `1` if any run
  would be left on an earlier version, for a deployment pipeline.
- **`version_deployed`.** A deployment is the first start on a plan other
  than the one the last start saw, or, in a folder with no record yet, than
  a version kept there (the first start of a program in a folder is none, and
  leaves nothing behind). It is written down in `.versions/deployments.jsonl`
  (`deploying`, `deployed` with what was found, `delivered`), and the
  engine says the signal `version_deployed` once for it, however often the
  server is started or killed after: a start that finds it said does not say
  it again, one that finds it found but not delivered delivers it again
  under the same id, which is taken once. A program that names the signal
  (`on signal version_deployed as owner`, `wait for signal version_deployed`)
  has it declared, with the type

  ```
  type VersionDeployed {
    member: Text, plan: Text, previous: Text, policy: Text,
    moved: Int, stayed: Int, proposed: Int, reasons: [Text]
  }
  ```

  where `moved` counts the runs this deployment moved, `stayed` those still
  on an earlier version, `proposed` those waiting for the owner, and
  `reasons` says (a line each, twenty at most) why a run stayed. It goes to
  the member that deployed, to the members of the same process that hear it,
  and, over a transport (`leash org --transport`), to the workspace: every
  member that hears it takes it from its durable consumer, once. A workflow
  that listens can tell the owner (`notify owner "{d.member}: {d.moved}
  moved, {d.stayed} stayed"`). Neither the signal nor its type is part of
  what a run is carried over on.
- **Pruning.** A version no run is on any more goes at once after the runs
  that were on it moved, as it does at the hourly sweep, under the same
  rules ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs), *Pruning*).

**Resuming a run.** A run belongs to what it was started with: resuming it with
other inputs or another role is refused. A run that has ended stays ended:
looking at it again changes nothing. What it spent is counted from its journal,
so a budget holds across pauses. Reading or answering a run that does
not exist does not create it.

### A journal that shows when it was edited

Each line the engine writes carries the hash of the line before it (`prev`) and
its own (`h`): SHA-256 over the text of the line up to its `h`. The first
line's `prev` is made from the plan's fingerprint, so a journal is bound to the
program it was played on, and every line is bound to every line before it.
A line that is edited, removed, added or moved no longer fits the one after it,
and the chain breaks there:

```
leash audit my-program/ runs/r1.jsonl --verify
chain: BROKEN at line 6 (event 6, said 1.3): its hash does not match what it says: the line was edited
  the 5 event(s) before it hold; nothing from it on can be trusted
```

`leash audit` always says how the chain stands, in one line; with `--verify` it
is held to it: exit 1 on the first line that does not hold (the file's line
number, its event, and what was wrong: a line that was edited; one that does
not follow the line before it, because a line was removed, inserted or moved
there; one with no hash among lines that have), and on a journal with no chain
at all. `--format json` gives the same as data. The head, the hash of the last
line, is printed on an intact journal: written down elsewhere (a ticket, a
timestamping service), it is what shows a journal cut short at its end, which a
chain cannot show alone.

- *Signing.* With `sign journals with JOURNAL_KEY` in the policy ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)), each
  line also carries `sig`, an Ed25519 signature of its hash, made with the
  key in that variable (a 32-byte seed as 64 hexadecimal characters:
  `openssl rand -hex 32`). A chain alone shows an edit to whoever checks it;
  it cannot show a whole journal rewritten and chained again. A signature
  can, to whoever holds the public key. A run is refused where the variable is
  not set, and the first line says the journal is signed, with which variable
  and which public key; a line added to it later (an answer, a stop, a
  migration) is signed too, and refused where the key is not held. `--verify`
  checks the signatures against the public key of the key in the variable, or
  against one given with `--pubkey HEX`: the one the auditor trusts, since a
  key a journal names itself proves nothing. A signed journal whose signatures
  cannot be checked fails `--verify`, and says which variable or `--pubkey` to
  give.
- *Older journals.* A journal written before chaining has no hashes. It is read,
  played on, and audited as it was, and `leash audit` says it is *unchained*:
  nothing in it can be checked. When such a run is played on, the lines
  written from then on are chained from a hash of the lines before them, and
  the journal reads as unchained up to there and chained from there.
- *Crashes.* A half-written last line was never recorded and is cut off when
  the run is played again, as before; the chain goes on from the last whole
  line. A half line that a later writer left behind is not an event and is not
  part of the chain: it is counted and said, and the chain holds around it.
  Another process adding a line while the run is played (an answer) takes the
  file's lock for the length of its write, and each writer chains to what the
  file really ends on.
- *Changing a journal on purpose.* `leash prune` taking personal data out of
  a finished run (`redact`) writes the journal again with the chain made anew;
  the first line then says (`resealed`, in its data) what was done and the
  head the journal had before, and `leash audit` says so (it is refused for a
  signed journal where the key is not held).
  `leash fork` writes a journal of its own, chained from its first line, and its
  `run.forked` line says the hash of the line of the old run it went on from.
  A journal changed any other way breaks.

What this does not do: it does not keep anyone from editing a file; it makes
the edit show. Nor does it say the engine told the truth about the world: a
tool's answer is on record as it was given.

### A run as a trace

```
leash trace runs/r1.jsonl                          # OTLP/JSON on the output
leash trace runs/r1.jsonl --out r1.otlp.json
leash trace runs/r1.jsonl --to http://localhost:4318 --service support-desk
leash run . --journal runs/r1.jsonl --trace http://localhost:4318
```

The journal says when every step began and ended, what each model turn
cost and what failed; `leash trace` writes it as the spans an OpenTelemetry
collector takes (OTLP over HTTP, JSON; `OTEL_EXPORTER_OTLP_HEADERS` adds
headers, as for any exporter), so that a run is read in Jaeger, Grafana
Tempo, Honeycomb, Logfire or Datadog beside the rest of a service.

| Span | From | Attributes |
|---|---|---|
| `run <workflow>` | the whole run | `leash.run.id`, `leash.run.status` (`done`, `failed`, `cancelled`, `waiting`), `gen_ai.usage.input_tokens` and `output_tokens` summed |
| `workflow <name>` | a workflow, nested under its parent | `leash.addr`; the events below |
| `invoke_agent <task>` | a task, from its first attempt to its end | `gen_ai.operation.name`, `gen_ai.agent.name`, `gen_ai.request.model`, `leash.item` (`[2]`, the third item of a loop) |
| `attempt N` | each attempt of a task | the reason it was refused, as the span's error |
| `chat <model>` | each model turn, a judge's too | `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`, `leash.cache_read_tokens`, `leash.money`, `leash.replayed` |
| `execute_tool <tool>` | each tool call, `ensure`'s checks too | `gen_ai.tool.name`; an error when the tool failed |
| `ask <role>` | a question to a person, from asked to answered | `leash.ask.message`, `leash.ask.answer`, `leash.ask.by`: how long people take is the span's length |
| `wait <time>` | a `wait`, parked or not | |

A task, a workflow or the run that failed has status error with the reason;
a refused check, a notification, a blocked tool, a set-aside item
(`leash.item.failed`) and a branch taken are events on the span they
happened in. A step still open (a run waiting on a person, a process
killed) ends where the journal does and is marked `leash.open`. The
resource carries `service.name`, and `service.version`: the first twelve
characters of the program's fingerprint, so that a trace says which version
of the program played it. Span and trace ids are made from the run's id and
the events' keys, so exporting a journal again gives the same trace.

What a model was sent and what it answered is not exported: a trace goes to
other systems than the journal does. The prompts are in the journal and in
`leash explain`.

### Going back: a run's history, and a run forked from it

```
leash history runs/r1.jsonl
leash fork my-program/ runs/r1.jsonl --to runs/r2.jsonl --at 57
leash fork my-program/ runs/r1.jsonl --to runs/r2.jsonl --set 1.11.1[0]='"A memo written by hand"'
leash run my-program/ --journal runs/r2.jsonl
```

The run as it stood after any event is its journal cut there: resumed, it
plays what is not on record and reads back what is. `leash history` lists
the points worth going back to (each step that ended and what it gave, each
question and its answer, each branch taken and round played, how the run
ended), numbered by their place in the journal. `leash fork` writes a new
run, from one of these:

- **`--at N`**: the run as it stood after event N. Played on, it does again
  everything after that point: what a model wrote then is asked again, a
  question answered after it is open again (`leash answer` answers it
  anew), a branch is decided again.
- **`--set STEP=JSON`**: the run as it stood when that step ended, with its
  result replaced by this one. The value is held to the step's type first,
  and refused if it is not one. Everything after the step is played again,
  on the new value.

The fork is a run of its own: a new file (one that exists is never written
over), a new id (what it asks of a tool goes under keys of its own), the
same inputs, role and plan, and an event `run.forked` that says where it
came from, at which event, by whom, and what a step was and is now. The run
it came from is not touched, and is not forked while a process plays it.

<!-- spec:end -->
