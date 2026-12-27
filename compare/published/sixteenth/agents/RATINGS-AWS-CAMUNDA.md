# Ratings of r5: A1-A21, C1-C8

How things were tried: `leash test` on every program; "for real" = `leash run`/`leash serve` with `standin.py` (a
small model/MCP/API stand-in on port 215xx) in the `*live` folders (same program, agents switched to `provider: http` by `live.sh`).

## A1 Basic reasoning agents: +
Asks: input from a person, a system or another agent, free text or structured; prompt template kept as code; answer with
reasoning steps, final answer or ranked options; post-processing; stateless; embedded in API / UI / CLI / pipeline;
labelling and scoring. Agent RAG: concepts and intent; semantic or keyword search in a store with metadata filter;
augmented prompt; wrapped output; logging/scoring/keeping the answer for later queries.
Shown: `a01/main.leash` (3 tests); `a01/live` served for real: POST /reason answered in one call, the same from the command line.
The vector store is an api of its own; `knowledge … index: bm25 | meaning by embedder` and `recall … similar` were used beside it.

## A2 Tool-based agents, functions: +
Asks: NL question; tools and schemas found in internal metadata or a registry; the model picks tool and arguments; a
runner calls it; the answer returns to the loop, calls chained; NL answer; stateless or with a session; authorisation.
Shown: `a02/main.leash` (3 tests: api + workflow + MCP registry in one task, chained; a tool that acts waits for a person; a no).
For real (`a02live`): a tool the registry server had just added (`opening-hours`) was offered to the model, and asked about first.

## A3 Tool-based agents, servers: +
Asks: agent interprets, sends task + structured parameters to an external tool server with its own runtime, subagent, retries and
steps; the result comes back when complete; the model words the answer from the question and the result; optional memory or audit log;
decoupled messaging; isolation.
Shown: `a03/server/main.leash` (1 test) and `a03/primary/main.leash` (3 tests). For real (`a03live`): two servers; the first asked over MCP
and waited; `ask_later` handed the job in, was stopped (process killed) while the subagent computed in its sandbox, was started again and
went on when the server called back.

## A4 Computer-use agents: +
Asks: a request; short- and long-term memory; a vision model looks at the screen; the next action is reasoned from request, memory and
the tools' answers; tools on a server (browser, shell, editors); the screen is read again after a change; memory is updated; a final
answer with its explanation; several steps by itself.
Shown: `a04/main.leash` (2 tests). For real (`a04live`): an MCP server answers PNGs; each reached the model as a picture with the tool's
answer, turn after turn; the second run read what the first had kept.
Cost of it: the screen is untrusted text beside tools that act, so the compiler wants a rule that asks a person in some case for EACH acting
tool ("a rule that asks nobody cannot say it"), even for typing.

## A5 Coding agents: +
Asks: a wish in words; context of the editor (open file, cursor, code marked, symbols), errors, test results, what other agents found; the
model reasons what to change; optionally plans first and acts after; edits code, writes comments, starts build/tests/lint; goes on from what
they say; synchronous or not; sandbox for the tests; prompts, answers and revisions kept.
Shown: `a05/main.leash` (2 tests). For real (`a05live`, a git repository with a unittest): the first edit made the tests fail, the check
(`ensure check run_shell(...)`) sent it back, the second edit passed, the revision was committed.
Seen: the agent is told "the tests do not pass", not what the tests printed; it has to run them again to know.

## A6 Speech and voice agents: +/-
Asks: a voice query, speech to text; "a streaming interface to manage audio I/O in real time"; telephony: session routing, DTMF (menu,
digits and PINs, state transitions, back from speech to keypad), media transport; the model gets the turn with caller id, prior context and
the memory of the call; the answer spoken on the voice channel; several languages; memory handed on between turns; optional RAG, tracing.
Shown: `a06/main.leash` (2 tests: menu, account number, fallback to keys, a key that stops the answer). For real (`a06live`): a stand-in
gateway and STT/TTS server; menu, digits, one utterance sent as a file, the answer spoken sentence by sentence as it was written.
Decided: "manage audio I/O in real time" and "Real-time speech understanding and generation" are not met. A recording is heard when it is
whole (one file in), a sentence spoken when its file is whole; no partial transcript, no audio stream in or out, no realtime model. The book
says so (app. 6: "No realtime voice"). Everything beside the sound (DTMF, session, memory, barge-in by a key) was written directly.

## A7 Workflow orchestration agents: +
Asks: a trigger from UI, API or an event; knowledge base and agent registry asked for the right worker by metadata, domain and prior success
rate; the model plans and words each worker's prompt; delegates; follows state, retries, passes intermediate results; event-driven or
scheduled; state over time; hierarchical or parallel, synchronous or not; dynamic choice and chaining; people and bots in one flow.
Shown: `a07/main.leash` (1 test: a plan with a domain nobody has is refused; the worker with the best record is asked first; it fails, the next
takes over; both tallies move; a person does a step in between). For real (`a07live`): begun by a signal over HTTP, server killed with -9 while a
worker worked, started again, went on, waited for the person, second worker took over from the first.
The success rate is a tally kept in a `memory` by six lines of the program; the registry itself is the list of agents with their `can:`.

## A8 Memory-augmented agents: +
Asks: a message or an event; short-term memory (recent talk, task context); long-term memory (preferences, past decisions and how they
turned out, summaries) from key-value and vector stores; all of it in the prompt; a personal answer; memory updated with goals, success and
failure signals; continuity, goals that persist.
Shown: `a08/main.leash` (2 tests). For real (`a08live`, a stand-in for embeddings): nine runs of one person; the advice that failed was
recalled by meaning when the knee came up again; turns that left the window were summed up into the story the next answer read.

## A9 Simulation and test-bed agents: +
Asks: the agent begins a simulated world (3D, physics, CLI sandbox, stream) with a task, goal or policy; perceives its telemetry; recalls
goal, strategies, maps, past successes; plans and acts; the outcome is evaluated, then RL, or logs for a fine-tuning, or a strategy adapted
at once ("may"); closed loop and a person in it; several agents in one world; repeatable; rewards tracked.
Shown: `a09/main.leash` (2 tests). For real (`a09live`, a grid world behind HTTP): three episodes with two bodies side by side, tips and walls
kept between runs, reward 12 before the tips and 14 after; the world was stopped by the `undo` when a run failed.
The loop perceive-plan-act carries its state with `previous(...)`. No RL of its own: outcomes are logged (`append_file`) and lessons are text.

## A10 Observer and monitoring agents: +
Asks: telemetry from several sources (logs, metrics, events); parsed and enriched (time, actor, state, trace id); a model or logic finds
anomalies and trends, correlates across traces and windows of time; classified: alert or escalation, report or dashboard, response
(remediation); events and decisions kept; passive, asynchronous, scalable; feeds other agents and people.
Shown: `a10/main.leash` (3 tests). For real (`a10live`): a batch pushed over HTTP and a metric fetched on a clock were gathered into one window;
a denied login began its own run at once; the dashboard page showed it; the restart waited for a person and was made after the yes.
Seen: two windows that end together write the same note, and the second run FAILED until I wrote `note board.last = ... anyway`.

## A11 Multi-agent collaboration: +
Asks: a goal from a person, system or manager; agents take or are given roles (planner, researcher, executor, critic, explainer); they speak
through shared memory, queues or prompt chaining; debate, ask, propose subtasks, negotiate, bid; each its own model and logic; side by side,
no central coordinator; a synthesis; optionally a supervisor that validates.
Shown: `a11/main.leash` (1 test: three peer runs that hear each other; one that hands in work nobody awarded it is refused). For real
(`a11live`): writer opened a subtask, scout and critic bid, the best bid was awarded, the result challenged, redone, all agreed, the chair
summed up under a judge. Nobody was scheduled by the program.
Cost of it: a peer is a `repeat` around `wait for signal` that I wrote (hearing, transcript in `previous(all)`, "everybody agreed"): there is no
construct for a talk among agents, but signals carry it whole.
Seen: the judge is sent the criterion and the result alone (`bugs/`): "the answer keeps to what the talk says" was judged blind until `with [...]`.

## A12 Workflow for prompt chaining: +
Asks: a sequence of model calls, each on the output of the one before; linear or branching; intermediate results as structured input and
auditable; validation, filtering or enrichment from outside between steps; summarize-critique-rewrite, search-extract-answer.
Shown: `a12-prompt-chaining.leash` (3 tests: a source not found is refused, a claim the outside service rejects goes no further, three branches).
Tests only.

## A13 Workflow for routing: +
Asks: a model reads intent or domain and routes to a specialised task, agent, tool or workflow; preprocessing; pictures vs text, structured vs
free; routes start other workflows; a conversational switchboard; easy to extend.
Shown: `a13-routing.leash` (4 tests: two routes at once, a person when unsure, a booking with a yes and a no, a record computed and a picture
read without the sorter). Tests only.

## A14 Workflow for parallelization: +
Asks: independent subtasks at the same time over many items or perspectives; aggregated by program and synthesised; lined up, validated, freed
of doubles; several drafts for diversity.
Shown: `a14-parallel.leash` (1 test, with time: four reads of 60 s, one of them twice, end within 125 s). For real (`a14live`): 12 reads, 3 drafts and a merge of 1 s
each took about 3 s.

## A15 Workflow for orchestration: +
Asks: a central model plans, decomposes and delegates to specialised workers (tools, memory, their own prompts), watches progress, puts results
together; several levels of delegation; roles.
Shown: `a15-orchestration.leash` (3 tests: a lead whose tools are workflows, one of them a lead with workflows of its own, a worker with a memory,
one with a sandbox; a failed worker is read and another way found; a result nobody reviewed is refused). For real (`a15live`): a stand-in
lead called two workflows at once, the research lead two more; the program of the engineer was run.

## A16 Workflow for evaluators and reflect-refine loops: +
Asks: one model writes, another (a different one) evaluates by subjective or objective criteria; structured feedback prompts the revision;
several rounds or a convergence threshold; no person needed.
Shown: `a16-evaluator.leash` (2 tests: marks as numbers and a list of what to mend; stops at the threshold; stops when a round is no longer
better and keeps the better one). For real: `a16live`, one round of mending. The built-in `ensure judge by other` gives only yes or no; the
marks are a task of their own in a `repeat`.

## A17 Prompt chaining saga patterns: +
Asks: a saga with no coordinator: each step an event, taken by its own agent, with contextual metadata; reserve, authorize, ship; when shipping
fails the payment is cancelled and the stock released; partial failure, consistency. For agents: interpret and form a hypothesis, plan, execute
with tool or knowledge, refine or revisit an earlier step; when flawed, one of: another way, back to a former prompt and a new plan, an
evaluator loop; memory across steps; a tool that fails leads to a new plan.
Shown: `a17/main.leash` (3 tests), `a17c-revisit.leash` and `a17b-replan.leash` (1 test: a step fails, a new plan; the hypothesis falls, a new reading). For real
(`a17live`): two orders by signals, server killed with -9 while the agent chose a carrier, one shipped, the other undone in order (cancel was
tried again after a 503).
The way back to an earlier thought was written twice: by the thinker itself, with interpret, plan and execute as workflows among its tools and a session
as memory (`a17c-revisit.leash`, 1 test, nothing carried by hand), and by the program, as a `repeat` with a state record in `previous(...)` (`a17b`).
A workflow of fixed steps has no "back to step 2".

## A18 Routing dynamic dispatch patterns: +
Asks: an event with attributes (type, priority, source) evaluated at runtime against rules and sent to a high-priority, a standard or an update
processor; loose coupling, extension without touching the sender; free words read by a model and routed to one or more of a prompt template,
a legal subagent, a document tool; fallback.
Shown: `a18-dispatch.leash` (4 tests): each processor holds its own rule (`on signal … skip x when …`), the sender knows none of them; a
fallback listener; two or three ways at once; an agent picked by a model among those that `can:`; a person when unsure. For real (`a18live`): four events over HTTP, each to its one processor; a
contract question to three ways, another to its specialist.
A new processor is a new version of the program (or a new member of a workspace), not a rule added to a running bus.

## A19 Parallelization and scatter-gather patterns: +
Asks: a coordinator publishes parallel messages with metadata and a correlation id; each worker works alone (an API, a document); results go to
a common store; the aggregator waits for all, merges or picks the best, answers or starts what follows; "Summarize insights across these 10
reports": ten at once, one briefing, themes and contradictions; fault tolerance, trace, weighting or selection.
Shown: `a19/main.leash` (3 tests: answers of another case are not taken, one shop is silent, the best by weight; ten reports with one lost).
For real (`a19live`): messages emitted, server killed with -9, started again; two workers inside and one outside (POST /signals) answered; best chosen.

## A20 Saga orchestration patterns: +
Asks: one central workflow for create order, update inventory, make payment; retries, parallel branches, timeouts, failures (the way back);
visibility. For agents: a supervisor that takes "Create a project brief and summarize the top 5 competitors", assigns research, summary and
brief-writing to workers with their own prompts and tools, structured results, evaluates and puts together.
Shown: `a20/main.leash` (4 tests: paid at the third try; card refused, all put back last first; only what was taken is put back; the supervisor).
For real (`a20live`): two orders, kill -9 in the middle of the parallel branches, one paid at the third try, one undone. After the crash the
unfinished calls were sent again (same key), so the services must honour `Idempotency-Key`.

## A21 Evaluator reflect-refine loop patterns: +
Asks: a pipeline emits buildComplete; a job validates it; on failure an event, a log or notice, a remedy (roll back, patch, retry); round it goes
until good, escalated or out of time. For agents: a draft, a second agent that rates (coverage/clarity, tone, legal), below a threshold the
generator again with the critique or a refiner of its own; until good, approved or out of tries; a fallback.
Shown: `a21/main.leash` (6 tests: good; failing tests; a security hole rolled back; three rounds or two hours: a person; the refiner; not
converging). For real (`a21live`): three builds by signals: one good after two patches, one rolled back, one with a person after three rounds.
A loop through signals must be given a `depth:`; one without end is refused.

# Camunda, "BPMN Examples"

## C1 Business rules (and BPMN): +
Asks: a bill in two steps, compute the discount, create the bill; the discount from the sum of the order and the type of customer; the rules
kept apart from the process (a decision table, not a tree of branches).
Shown: `c01/` (2 tests): the table is `discounts.json`, read as a list of a type and held to it by the compiler; the first line that fits is one
line of code (`find`); the process has two steps. There is no word for a decision table; a list and `find` are one.

## C2 Dependent instances: +
Asks: no second credit check of the same customer while one runs; each new instance looks for concurrent ones at the level of the data; ways:
a signal, a message to the one that waits, a timer with a loop.
Shown: `c02-dependent.leash` (2 tests: waits for the first, another customer does not; or says that one is running), with `lock checking(customer)`. For real (`c02live`):
three checks of one customer one after another, another customer beside them, server killed with -9 in the middle.

## C3 Four eyes principle: +
Asks: two approvals of two different people before a request is approved, ensured by the engine; variants: approver found in a directory (LDAP).
Shown: `c03-four-eyes.leash` (4 tests: the starter, and the first approver a second time, are refused; one yes is not enough; a no; both asked at once,
named by a directory). For real (`c03live`): the same refusals over HTTP. The directory was an HTTP service: Leash speaks no LDAP itself.

## C4 Monthly invoicing: +
Asks: legal advice whenever a customer asks, many times a month; invoicing once a month, a process of its own; related by the data only.
Shown: `c04/main.leash` (2 tests: one invoice for each customer for the month before, nothing billed twice, one that fails is left for the next). For real
(`c04live`, with `every 1m` in place of the month): two pieces of advice, one invoice of 24000, none in the runs after it.

## C5 Additional information required after a user task: +
Asks: a user does a task in a portal; afterwards more may be needed: from another user, or from a technical service.
Shown: `c05-more-info.leash` (3 tests: enough; the registry does not know: the broker is asked; the registry is down and the broker slow).
Tests only.

## C6 Processing a batch of orders from a marketplace: +
Asks: at intervals the marketplace's orders are fetched as a batch; one import makes many single instances of the ERP's process.
Shown: `c06-batch.leash` (2 tests: two pages, an order known already begins nothing). For real (`c06live`, `every 1m`): server killed with -9 between two
pages; 25 orders, 25 processes, each waiting for its own packer, none twice.

## C7 Reassigning user tasks: +
Asks: the assignee is unavailable; a message to the open task takes it from them; the new one is found by a service, a rule engine, or an
expression.
Shown: `c07-reassign.leash` (4 tests, one for each way, one with nobody away; the first may no longer answer). For real (`c07live`): the message after a kill -9, the
service asked, the old one refused, then a manager passes it on by hand.
Written as a `race` of the question and the signal inside a `repeat`: the question is put anew, so a draft kept with it is gone. (`pass`, by a person, keeps it.)

## C8 Two step escalation: +
Asks: a pizza ordered; not there after 30 minutes: step one (complain); after a further time: step two (cancel); it may come at any time; one wait
with timers beside it, or two waits.
Shown: `c08-escalation.leash` (5 tests, both ways). For real (`c08live`, seconds in place of minutes): three orders over a kill -9: two cancelled after both steps, one eaten late.

Totals: 28 `+`, 1 `+/-` (A6), 0 `-`.
