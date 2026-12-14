# What other agent-workflow tools do well, and where Leash stands

A survey of practices, not of products: for each thing the frameworks below
do that a production agent workflow leans on, whether Leash has it, lacks it,
or has a smaller version. The yardstick is [`care/`](care/README.md): a
support desk played every morning on a mailbox, fourteen emails, a person
asked about money, a report at the end. What it needs is not what a demo
needs: it must go on when one email goes wrong, say what happened to every
email, be read in the tools a team already runs, and wait for people and for
customers in days, not seconds.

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
| Prompts tuned by a machine against a metric | DSPy optimisers (MIPRO, bootstrap few-shot) | **lacks**: `eval` scores a program; nothing searches prompts or examples for a better one. `care` v1 to v6 were tuned by hand against its eval |
| Checks on what the model returns, with a retry that tells it why | Pydantic AI validators, OpenAI guardrails (output), BAML asserts | **has, and it is the point**: `ensure`, refusals fed back, `fix`, `requires`, what no check read is said (§5) |
| Input guardrails that run beside the agent and stop it early | OpenAI Agents SDK | **partly**: typed inputs, `gate`, `policy`; no check that runs in parallel with the model and cancels it |
| State graph, branches, parallel fan-out, sub-workflows | LangGraph, Mastra, Semantic Kernel Process | **has**: `if`/`match`, `for ... parallel N`, `parallel {}`, `start`/`await`, nested workflows |
| Checkpoints and resume after a crash | LangGraph, Temporal, Inngest | **has**: every event is a journal line, a resumed run reads back what is done and pays for nothing twice; killed ten times in `compare/` |
| Deterministic replay, and what happens when the code changes | Temporal (replay, `patched`), Inngest (memoised steps) | **has, stricter**: a plan fingerprint, `migrate` when what was played is unchanged, `fork`. No "replay the journal on the new version and compare" |
| Human in the loop that waits days and resumes | LangGraph `interrupt`, Mastra suspend, Pydantic AI approvals, Temporal signals | **has**: `ask`, `approve`, `timeout 48h then ...`, answered from the CLI or HTTP; no model runs while it waits |
| Time travel: go back to a step and change it | LangGraph | **has**: `leash history`, `leash fork --at / --set` |
| Durable timers (sleep for days, survive restarts) | Temporal, Inngest `step.sleep`, Mastra `sleep` | **lacked** (`wait` was an hour at most). **Now has**: `wait 3d` parks the run on the journal |
| Wait for an event, with a timeout | Inngest `waitForEvent`, Temporal signals with timers | **lacks**: a run can wait for a person or a time, not for "the customer wrote back" (a signal begins a new run; it does not wake this one) |
| Schedules | Temporal, Inngest cron, Prefect, Dagster | **has**: `schedule cron/every/at`, zones, overlap policy |
| Retries with backoff, per step | Temporal, Inngest, Prefect | **partly**: attempts and `escalate to` per task; the service's own 429/5xx are retried honouring `Retry-After`; no declared backoff for a tool |
| One item failing without stopping the batch | Prefect mapped tasks, Inngest per-step errors, Temporal try/catch around a child | **lacked** (the first failure ended the loop and the run; `care` worked around it with a value). **Now has**: `for ... isolated as lost` |
| Traces in OpenTelemetry | Pydantic AI + Logfire, OpenAI Agents tracing, Mastra, Prefect | **lacked** (the journal was readable only by Leash's own tools). **Now has**: `leash trace`, OTLP/JSON with `gen_ai.*` attributes |
| A live view of a run | Prefect and Dagster UIs, LangGraph Studio, Temporal UI | **has, smaller**: the tree in the terminal, `leash status --watch`, the server's SSE feed, `GET /runs`. No web UI |
| Cost, tokens and limits per run | Logfire, Prefect, OpenAI usage | **has**: per run in `status`, `limit money/turns`, `budget` |
| Data-quality checks on what a step produced | Dagster asset checks | **has**: `ensure`, and `leash test` says which wrong results the checks let through |
| Cross-run memory (what was said to this customer before) | LangGraph store, Mastra memory, OpenAI sessions, MCP resources | **lacks**: a run starts from what its inputs and tools give; `care` left "memory between runs" out for this reason |
| Caching a step's result across runs | Prefect cache keys, Dagster assets, Temporal activity results (within a run only) | **lacks** across runs; within a run, the journal is the cache |
| Dependency injection of services, for tests | Pydantic AI `deps`, Semantic Kernel plugins | **has, another way**: `tool x returns ...` and `task t returns ...` in a `test`; agents take inputs; handlers are the application's |
| Evals over datasets, scored | Pydantic Evals, Mastra scorers, DSPy metrics | **has**: `eval` with `cases from file`, `score ... at least 90%`, exit code 1 when under |
| Tools from MCP servers | all of them | **has, held**: contracts, `tools.lock` (a changed tool stops the run), call keys as idempotency |
| A workflow offered as an MCP server (tools, and resources, prompts) | MCP spec; Mastra, Pydantic AI can serve agents | **lacks**: `expose` publishes an HTTP endpoint with its own schema; no MCP `tools/list` and `tools/call`, no resources or prompts |
| Handoffs between agents | OpenAI Agents SDK, Semantic Kernel | **has**: agents are values, `escalate to`, remote agents (a task handed to another program) |
| Versioned prompts, rollout, A/B | Prompty, LangSmith hub, BAML clients | **partly**: a prompt in a file is part of the plan fingerprint and `service.version` of a trace carries it; no named versions, no traffic split |
| Context compaction for long agent loops | Anthropic's long-running agent guidance, LangGraph summarisation | **lacks**: `.pieces`, `previous(...)`, and tasks that read only what they name keep contexts small, but nothing compacts a long tool loop |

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

1. **`wait for signal x timeout 3d`**: a run parked until a named event (a
   customer's reply, a webhook) or a time, whichever comes first. The timer is
   now there; the wake-up by an event needs a signal addressed to a run (by a
   correlation key) instead of to the workflows that listen.
2. **Cross-run memory**: a keyed store a workflow reads and writes
   (`remember customer(c.email) = ...`), journalled, with the same replay
   guarantees. Without it `care` cannot say "third time this customer writes".
3. **A workflow as an MCP server**: `expose ... as mcp` giving `tools/list`
   and `tools/call` over the same runs, so that an assistant can start the
   desk; resources for reports and prompts for the entry points would follow.
4. **Replay a journal against a new version**: play a recorded run's inputs and
   tool answers through a changed program, and say where the results differ
   (Temporal's replayer, as a regression test made from real mornings).
5. **A prompt optimiser**: search a task's examples and wording against an
   `eval`, as DSPy does, writing the winner back as a diff.
6. **Declared backoff and a deadline**: `retry 3 backoff 10s` for a task or a
   tool, and `within 48h` for a step or a run as a deadline that fails it.
7. **Result caching across runs**, keyed by a step's inputs and the program's
   fingerprint, for steps that cost money and read unchanging inputs.
8. **A web view** of runs, on the server's own feed and now the trace.
9. **Context compaction** for long tool loops.
10. **Input guardrails** that run beside the model and stop it early.
