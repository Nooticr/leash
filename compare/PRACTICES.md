# What other agent-workflow tools do well, and where Leash stands

A survey of practices, not of products: for each thing the frameworks below
do that a production agent workflow leans on, whether Leash has it, lacks it,
or has a smaller version. The yardstick is [`care/`](care/README.md): a
support desk played every morning on a mailbox, fourteen emails, a person
asked about money, a report at the end. What it needs is not what a demo
needs: it must go on when one email goes wrong, say what happened to every
email, be read in the tools a team already runs, and wait for people and for
customers in days, not seconds.

**Gone over again on 2026-12-22**, on this branch: the rows below say what the
language does now. What a row says of the other tools is as it was first read.

**Sources.** Read from the current documentation for the OpenAI Agents SDK,
Pydantic AI, LangGraph, Temporal, Inngest and the Model Context Protocol
(server primitives: prompts, resources, tools); BAML's documentation site was
not published when this was written, and DSPy, Prefect, Dagster, Prompty,
Semantic Kernel, Mastra and Anthropic's "Building effective agents" are from
their well-known designs, not re-read: where a claim about them matters it is
worded as what they are known for.

## The comparison

| Practice | Where it is done well | Leash |
|---|---|---|
| A typed function around a prompt: inputs, a result type, the call parsed into it | BAML, DSPy signatures, Pydantic AI, Prompty | **has**: `task name(inputs) -> out: Type`, prompts in imported files with their inputs checked (§1), a result refused until it has the type and every `ensure` holds |
| A place to try a prompt before shipping it | BAML playground, Prompty, DSPy | **has, smaller**: `leash test` (no model), `leash explain` (the prompt as sent, word for word), `eval` (real models, scored). No browser playground |
| Prompts tuned by a machine against a metric | DSPy optimisers (MIPRO, bootstrap few-shot) | **has, smaller**: `leash tune` tries examples and texts another agent writes for a `goal` or a `system` against an `eval`, chooses on half the cases, judges on the other half, and proposes a diff the owner approves and applies. One text at a time: DSPy's optimisers also search the prompts of several steps together, which this does not. `leash learn` proposes an `ensure` or a criterion from what keeps being refused; `lessons` show an agent what was refused before |
| Checks on what the model returns, with a retry that tells it why | Pydantic AI validators, OpenAI guardrails (output), BAML asserts | **has, and it is the point**: `ensure`, refusals fed back, `fix`, `requires`, what no check read is said (§5) |
| Input guardrails that run beside the agent and stop it early | OpenAI Agents SDK | **has**: the ways of a `race` run side by side and the first to end stops the others, so a check can stop the work it runs beside (`examples/patterns`); typed inputs, `gate` and `policy` before the call. The check is written by the program: no kind of guardrail comes ready made for it |
| State graph, branches, parallel fan-out, sub-workflows | LangGraph, Mastra, Semantic Kernel Process | **has**: `if`/`match`, `for ... parallel N`, `parallel {}`, `start`/`await`, nested workflows |
| Checkpoints and resume after a crash | LangGraph, Temporal, Inngest | **has**: every event is a journal line, a resumed run reads back what is done and pays for nothing twice; killed ten times in `compare/` |
| Deterministic replay, and what happens when the code changes | Temporal (replay, `patched`), Inngest (memoised steps) | **has, stricter**: a plan fingerprint, `migrate` when what was played is unchanged, `fork`; and `leash test --from RUN.jsonl` plays a recorded run on the program as it is now, says where it does not go the same way, and keeps it as a test when it does |
| Human in the loop that waits days and resumes | LangGraph `interrupt`, Mastra suspend, Pydantic AI approvals, Temporal signals | **has**: `ask`, `approve`, `timeout 48h then ...`, answered from the CLI or HTTP; no model runs while it waits |
| Time travel: go back to a step and change it | LangGraph | **has**: `leash history`, `leash fork --at / --set` |
| Durable timers (sleep for days, survive restarts) | Temporal, Inngest `step.sleep`, Mastra `sleep` | **lacked** (`wait` was an hour at most). **Now has**: `wait 3d` parks the run on the journal |
| Wait for an event, with a timeout | Inngest `waitForEvent`, Temporal signals with timers | **has**: `wait for signal replied ... timeout 3d` parks the run until the event that is for it, or the time |
| Schedules | Temporal, Inngest cron, Prefect, Dagster | **has**: `schedule cron/every/at`, zones, overlap policy |
| Retries with backoff, per step | Temporal, Inngest, Prefect | **has, for tasks**: `on fail transient { retry 3 backoff 2s ... }`, a section for each kind of failure, `escalate to`; the service's own 429 and 5xx are retried honouring `Retry-After`. A plain `call` step has the engine's retries only: a tool to be tried again under a policy is given to a task |
| One item failing without stopping the batch | Prefect mapped tasks, Inngest per-step errors, Temporal try/catch around a child | **lacked** (the first failure ended the loop and the run; `care` worked around it with a value). **Now has**: `for ... isolated as lost` |
| Traces in OpenTelemetry | Pydantic AI + Logfire, OpenAI Agents tracing, Mastra, Prefect | **lacked** (the journal was readable only by Leash's own tools). **Now has**: `leash trace`, OTLP/JSON with `gen_ai.*` attributes |
| A live view of a run | Prefect and Dagster UIs, LangGraph Studio, Temporal UI | **has, smaller**: the tree in the terminal, `leash status --watch`, the server's SSE feed, `GET /runs`, and a page served by `leash serve --view yes`: the runs, each step as it goes, the questions answered there, its agent told something, a run started, paused or stopped. `leash runs` lists them in the terminal. No graph of the program, and no figures over many runs |
| Cost, tokens and limits per run | Logfire, Prefect, OpenAI usage | **has**: per run in `status`, `limit money/turns`, `budget` |
| Data-quality checks on what a step produced | Dagster asset checks | **has**: `ensure`, and `leash test` says which wrong results the checks let through |
| Cross-run memory (what was said to this customer before) | LangGraph store, Mastra memory, OpenAI sessions, MCP resources | **has**: `memory` and `session`, by subject, read and written on the journal, erased on request; notes a workflow keeps between runs |
| Caching a step's result across runs | Prefect cache keys, Dagster assets, Temporal activity results (within a run only) | **has**: a tool done `once by` an input is not done again for that value by any run, and gives its answer; a note keeps a value between runs. a task's result is given again by `reuse: 30d` when its agent, its words and all it reads are the same (`leash reuse`) |
| Dependency injection of services, for tests | Pydantic AI `deps`, Semantic Kernel plugins | **has, another way**: `tool x returns ...` and `task t returns ...` in a `test`; agents take inputs; handlers are the application's |
| Evals over datasets, scored | Pydantic Evals, Mastra scorers, DSPy metrics | **has**: `eval` with `cases from file`, `score ... at least 90%`, exit code 1 when under |
| Tools from MCP servers | all of them | **has, held**: contracts, `tools.lock` (a changed tool stops the run), call keys as idempotency |
| One run, or every agent at once, held and let go on by a person | Restate, Temporal (pause a workflow, an activity) | **lacked** (a run could only be stopped, for good). **Now has**: `leash pause` and `leash resume`, and the same over HTTP and on the page: a run, a workflow, a program, a workspace; what comes meanwhile is taken and waits; an agent goes on from the turn it was in |
| A word to an agent while it works | Claude Agent SDK (messages sent while it runs), LangGraph (state updates), Temporal (signals) | **lacked** (a run could be answered, or stopped). **Now has**: `leash tell`: read before the next turn and before a result is taken, the checks and approvals as they were, said again at the same turn when the run is played again |
| What an agent did before it waited for a person, kept when it goes on | Temporal and Restate (steps are recorded); in LangGraph the node is played again from its start | **lacked, and it was a fault**: the turns and the calls before an approval were asked and made again. **Now has**: both are read back from the journal, after an approval, a pause or a crash |
| A run begun by another service's call (GitHub, Stripe, Slack) | Restate, Inngest; 12-factor agents, factor 11 ("trigger from anywhere") | **lacked** (somebody's own server had to check the call and say the signal). **Now has**: `webhook "/github" from github key ...`: the signature checked, the body read as a type, one call sent twice taken once, what a stranger wrote in it kept from what acts |
| A workflow offered as an MCP server (tools, and resources, prompts) | MCP spec; Mastra, Pydantic AI can serve agents | **has**: `expose ... mcp: yes`, over HTTP or started by an assistant on the same machine (`leash mcp`), in the old and the new version of the protocol, with the questions to a person asked at the other end; each workflow is a prompt its user can fill, and each run a resource to read again. The other way, a tool reads a server's resource by its address. No subscription to a change |
| Handoffs between agents | OpenAI Agents SDK, Semantic Kernel | **has**: agents are values, `escalate to`, remote agents (a task handed to another program), and agents of other frameworks both ways, over Agent2Agent |
| Versioned prompts, rollout, A/B | Prompty, LangSmith hub, BAML clients | **has**: every version runs are on is kept, `leash versions` says which runs move to a new one; variants of an agent in one line, an `eval ... against` that sets them side by side, and a `trial` that gives a share of the real runs one of them and says what each gave |
| Context compaction for long agent loops | Anthropic's long-running agent guidance, LangGraph summarisation | **has, by leaving out**: when the answers of its tools outgrow the model, the oldest it has read are replaced by a note, and one too long by itself is cut and says so; then up to an agent with more room. Nothing is summarised by a model |

## What matters most for a run like `care`

In the order the mailbox run feels it:

1. **One email must not stop thirteen.** An email whose reply the checks
   refuse three times, or a refund the owner turns down, failed the whole
   run. Every orchestrator in the table isolates the failure of one mapped
   item; Leash did not.
2. **The run must be readable where the team already looks.** A journal is
   complete and no one else reads it. Every framework with a production story
   exports OpenTelemetry; "which email took four minutes, and was it the model
   or the owner?" is a question for a trace.
3. **Waiting in days.** The owner is asked about money and has 48 hours; the
   customer is given three days. Both are durable in Temporal and Inngest.
   Leash had the first (`ask ... timeout`) and not the second.
4. **A customer's reply should wake the run that is waiting for it**, not
   begin another. Inngest's `waitForEvent` and Temporal's signals do this.
5. **Memory across mornings** (the customer wrote on Monday and again today).
6. Everything else: an optimiser for the prompts, an MCP door, replaying
   history against a new version.

## What was built from this

Three practices, each with SPEC text, tests (`tests/practices.rs`, plus a
test of `compare/care`) and an example (`examples/desk`):

- **`for ... isolated as lost`** (SPEC §6). An item that fails is set aside:
  its own `on fail` plays, the others go on, the owner is told how many and
  why, the journal says `item.failed`, the audit does not owe what the item
  did not do, and `lost` gives the program `(position, reason)` to report.
  The run's own limits (`limit money`, spent credits, a stop) are not an
  item's failure and still end the run. `care` now uses it: a thread whose
  reply never passes is under "Not answered yet", and the thirteen others are
  answered.
- **`leash trace`** (SPEC §11) and `leash run --trace URL`. The journal as
  OTLP/JSON: run, workflow, task (`invoke_agent`), attempt, model turn
  (`chat`, tokens), tool call (`execute_tool`), question to a person (its
  length is the owner's latency) and `wait`, with errors, refused checks,
  notifications and set-aside items as events. `service.version` is the
  program's fingerprint. Ids are derived from the run, so exporting twice
  gives the same trace. No prompt or answer leaves.
- **`wait 3d`** (SPEC §6). A wait over an hour, up to 90 days, parks the run:
  `status` says `waiting` with `wakes_at`, no process sleeps, `leash serve`
  picks it up within half a minute of its moment (`leash run` by hand does the
  same), and what came before is read back, not done again. In a test,
  `later 3d` brings the moment on.

## What is left, ranked

All ten things this list first held are in the language now: a wait for an
event, memory across runs, a workflow as an MCP server, a recorded run played on
a new version, a declared backoff, long tool loops, a result used again across
runs, a check that stops the work it runs beside, a search over prompts, and a web
view of runs (`leash serve --view yes`). So are the resources and prompts of MCP,
added to it since. What is left is in the rows above that say **smaller**, and
what follows.

Three things others list are left out on purpose, or for now:

- **Records encrypted by the engine** (Temporal's payload codecs). They hide what
  runs hold from whoever runs the server. A Leash server is your own: an encrypted
  disk covers all it keeps, and the engine promises nothing about it.
- **Searching among very many tools** (tool search in the Claude API). A task names
  the tools it may call, so that a person can read what an agent may do; a model
  that looked for its own would undo that.
- **Speaking with an agent in real time**, by voice. An agent hears and speaks files
  (`does: speech_to_text`, `text_to_speech`); there is no live line.

What has not been tried on the real thing is not on this list but matters as
much: see [Project status](../docs/src/appendix-06-status.md).
