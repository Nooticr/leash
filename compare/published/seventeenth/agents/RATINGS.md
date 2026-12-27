# Ratings, r1

## G9 Swarm (google.txt)
Asks for:
- a dispatcher agent that reads the request and determines which specialist begins; it does not orchestrate
- specialists (market researcher, engineer, financial modeller), each able to reach every other: share findings, critique, build on each other's work
- any of them hands the task to a better suited one, or gives the final response to the user through the dispatcher
- no central supervisor
- an explicit exit: a maximum of iterations, a time limit, or a goal such as consensus
- worked example: initial ideas shared, trade-offs debated, converge on one final design specification
- logic against unproductive loops / no convergence; cost and latency held

**G9 Swarm: `+`**. File `g9/main.leash`, tests "each hands to any other, and the design comes back through the dispatcher", "an objection opens another round, and it is told",
"no consensus after three rounds...", "it changes hands nine times and no more", "after half an hour it is over...". Played for real on a stand-in (leash run): each member is offered `hand_over` to all others, dispatcher
included, and reads the whole talk so far. What decided: `handoffs: [a, b, c] up to N` is all-to-all with no supervisor; consensus as `repeat up to 3 until votes.all(...)`; time by `within` and `race`.
Note: that the last word comes from the dispatcher is asked of the models (any member may hand in), not held; a test shows it in the case scripted.

## M3 Group chat (azure.txt)
Asks for:
- several agents in one shared thread, a chat manager that decides who answers next and drives modes from free brainstorming to a quality gate
- agents that read each other, challenge, defend; each with its own model and knowledge; typically read-only
- people in the thread, in real time: an observer/participant who adds insight, answers agents' knowledge requests, updates the proposal; optionally a person IS the chat manager
- all agents and humans emit into a single accumulating thread (transparency, audit)
- an end: an objective way to know it is complete; no infinite loop
- example: park proposal; community, environmental, budget agents; an employee who takes part; ends in a consensus

**M3 Group chat: `+/-`**. Files `m3/main.leash` (4 tests), `m3b/main.leash` (1 test). Real run with `leash serve`: `POST /runs/{id}/tell` put the employee's words before every agent that spoke after; a workflow
offered as a tool (`desk`) had an agent ask the employee in the middle of the talk, and the talk went on with the answer.
What decided (not met directly):
- "humans can optionally take on dynamic chat manager responsibilities": `speakers` is led by the task's agent only (`by: employee` -> "agent `employee` is not declared"); with a person who gives the floor, the round, the floor and the thread are a loop and a list made by hand (`m3b`).
- "all agents and humans in the loop emit output into a single accumulating thread": a person is no speaker. What the employee answers one agent (its tool) is not read by the next speakers, only by that agent; what is `tell`ed is read by all but is missing from `work(debate).log`.

## M5 Handoff (azure.txt)
Asks for:
- a first agent that answers what it can, and passes what it cannot to the specialist it judges best; the specialists pass on in turn; order and number not known beforehand
- one agent at a time, full control goes over; each may finish; one single result
- each agent its own model, knowledge, tools (billing API, infrastructure)
- a human support employee as a target of some agents, when no agent can
- signals fixed beforehand that say when an agent is at its limit and who is next
- no endless handing round
- example: telecom support portal: triage -> infrastructure -> financial -> human support

**M5 Handoff: `+`**. File `m5/main.leash`, 5 tests ("triage, infrastructure, finance, then the employee, who keeps the customer", "whoever has the customer answers the next message", "it is handed round four times and no more",
"no agent answers: the employee does", "triage answers what it can"). Real run with `leash serve`, killed with -9 while finance had the task: it went on with finance, no tool called twice, the employee read why and the whole log.
What decided: `handoffs: [...] up to 4`, `work(reply).by` for the next message, agents with `tools`/`knows` of their own.
Note: a person cannot stand among the `handoffs` (`handoffs: [env, employee]` -> "agent `employee` is not declared"): the agent says it by a shape of its result (`ToSupport(why)`) and a `match` puts an `ask support`. Taken as direct, since `ask` is what the language has for a person and nothing is rebuilt.

## M8 Reliability (azure.txt, "Implementation considerations")
Asks for: (1) timeouts and retries; (2) graceful degradation when one or more agents fault; (3) errors surfaced, not hidden, so downstream can respond; (4) output validated before it is passed on (low confidence, malformed, off topic):
retry, ask for clarification, or halt; (5) circuit breakers for agent dependencies; (6) agents isolated from each other: compute, no shared single point of failure, rate limits of one endpoint used in parallel;
(7) checkpoints: go on after a fault or a new deployment.

**M8 Reliability: `+/-`**. Files `m8/main.leash` (7 tests), `m8iso/` (a `remote` agent in a process of its own, killed), `m8rate/main.leash` (1 test; for real: four turns side by side went out at 0.0, 0.0, 3.15, 3.15 s under `limit turns 2 per sliding 3s else wait`).
Real run: reader silent -> given up after `quiet: 3s`, retried after 2 s, rested, the spare took over; the second run did not ask the reader at all; `legal` answered 503 and was named in the result; `kill -9` in the middle and a changed
program at the restart: the run finished on its own version, the task done before was not asked again.
Held: 1 (`within`, `quiet`, `timeout`, `retry`/`backoff`), 2 (`isolated as lost with kind`, `escalate to`), 3 (`lost`, `on error`, `notify`), 4 (types, `ensure`, an `ask` when not sure, a failing `ensure` halts), 6 (`remote`, a url for each agent, `limit turns ... else wait`), 7 (journal, versions).
What decided: "Consider circuit breaker patterns for agent dependencies". `rest: 10m after 2 failures` is one, for an agent's model over all runs. For the service behind a tool there is none over runs: `rest` in an `api` or `tools` is refused
("an api holds `url`, `key` ... and its `tool`s"), and the engine's own `tool.broken` holds for one run, for "not connected" only (book ch10-02: "This holds for one run: another tries the tool at once"). In `m8/main.leash` it is made by hand with `notes` and the clock (`worth`).
Bug found on 7: `bugs/migrate-failed-item`.

## A6 Speech and voice agents (aws-speech-and-voice-agents.txt)
Asks for:
- a spoken request; a speech-to-text module makes text of it; the answer goes through text-to-speech and back as audio over a voice channel
- a streaming interface that manages audio in and out in real time; telephony: session routing, DTMF (menu choice, account number/PIN, start of workflows and changes of state, falling back from speech to keys), media transport
- the query with session metadata (caller id, prior context) to an LLM, streamed; multi-turn memory; several languages; memory handed on between turns

**A6 Speech and voice agents: `+/-`**. Files `a6/main.leash` (4 tests: words, menu, account number, hang-up; the next call remembers; the caller talks over it; transfer and silence), `a6b/main.leash` (1 test: recording in, recording out).
Real runs. a6: a stand-in telephone gateway that says utterances and keys as signals and takes sentences to speak, a stand-in model that streams a word every 150 ms: a word of the caller reached the model in about 10 ms, the first
sentence was spoken while the third was not written, keys 4 2 # became account 42. a6b: a WAV posted to the program's door went through STT, LLM and TTS stand-ins and came back as a WAV in 60 ms.
What decided:
- "The agent uses a streaming interface to manage audio I/O in real time" / "Real-time speech understanding and generation": no sound comes in or goes out while it is being said (the book says so too); a gateway of one's own must hold the audio and turn it into signals.
- even with that gateway: what the caller says or presses while an answer is being written is looked at every 2 s (`bugs/race-signal`): spoken over at 4.21 s, hushed at 5.77 s, one more sentence said in between. With a short answer the signal is not heard before the answer ends.

## A11 Multi-agent collaboration (aws-multi-agent-collaboration.txt)
Asks for:
- a user, system or "manager" sets a goal; agents take roles themselves or are given them (planner, researcher, executor, critic, explainer), no central coordinator, flexible distribution
- they talk through shared memory, message queues or prompt chaining; debate, query, propose subtasks to one another
- each its own model, prompt, tools, memory; parallel; negotiation and bidding
- the contributions made into one final answer; optionally a supervisor validates or summarises
- timeouts, fallback, retry; dynamic routing or escalation; boundary of what each may call

**A11 Multi-agent collaboration: `+`**. Files `a11/main.leash` (5 tests: bids decide who begins, an objection sends work back, a cap on what they write, one who does not answer, out of time and judged), `a11b/main.leash` (1 test: one workflow for all members, begun by a message that names its reader).
Real run: `leash serve`, stand-ins that write to one another through the tool `write_to`; a queue's item began the run of the one it was for; coder -> tester -> coder -> researcher, two 503s retried, `kill -9` of the server in the middle and it went on;
the supervisor refused the first answer and the second passed.
What decided: each thing asked for has a construct of its own: `queue` + `on ready` (inbox), shared `notes` (blackboard, `+=` by several at once), workflows as tools (propose), `parallel` + `isolated` (bids), `speakers` (debate), `wait until` over the queues' figures (all have settled), `ensure judge by` (supervisor).
Small: a workflow offered as a tool may take no `Agent` ("who works is the program's to say, not a model's"), so a peer names a peer by a choice that the program turns into the agent.

## A17 Prompt chaining saga patterns (aws-prompt-chaining-saga-patterns.txt)
Asks for:
- choreography without a coordinator: each step publishes an event that triggers the next; events carry contextual metadata; each is consumed by a dedicated agent or service
- worked example: reserve inventory -> authorize payment -> create shipping order; if step 3 fails, compensating actions (cancel the payment, release the inventory); consistent in spite of partial failure
- agent choreography: interpret/hypothesis -> plan -> a subtask by tool or knowledge -> refine or go back to an earlier step
- a flawed intermediate result: retry in a different way, revert to a previous prompt and replan, or an evaluator loop; a tool that fails or gives too little -> replan or rephrase; state kept across steps; partial progress, recoverable

**A17 Prompt chaining saga patterns: `+`**. Files `a17/main.leash` (4 tests: the chain of events, step 3 fails, both compensations, a refused payment), `a17b/main.leash` (4 tests: a failing tool is a lesson, back to the first prompt, back to the planner only, the bound on going round).
Real runs under `leash serve`. a17: three orders at once; o1 shipped, o2 (no carrier) had its payment cancelled (a 503 first, tried again after 2 s) and its stock released, o3 (card refused) had only its stock released.
a17b: interpret -> plan -> execute -> refine, rethink, replan, answer; the server was killed (`kill -9`) in the middle of a tool call and the chain went on where it was, with no prompt answered twice.
What decided: `signal`/`emit`/`on signal` is the choreography, a record is the metadata, `depth:` allows and bounds the way back, `once by` keeps each service call single. The compensations are workflows that listen to one event; `undo { }` does the same within one workflow.

## C7 Reassigning user tasks (camunda.txt, "Reassigning User Tasks")
Asks for:
- a user task with an assignee who turns out to be unavailable; a message boundary event interrupts the task and it is reassigned, the task being there again for the new assignee
- solution 1: a service determines the new assignee; solution 2: a rule engine; solution 3: the engine itself, by an expression

**C7 Reassigning user tasks: `+`**. File `c7/main.leash` (with `staff.json`; 6 tests: the old assignee is refused and the new one answers, twice in a row and then a manager, a message about another case moves nothing, rules by amount and region, never back to one who was out, the least busy of those present).
Real run: `leash serve`, a stand-in HR service, `kill -9` while Ana had the task; the message then took it from Ana's worklist to Bo's with the reason, Ana's answer was refused, a second message took it to the manager, who decided.
What decided: `race { ask … } or { wait for signal … ; pass decision to next }` is the boundary event, `pass` the reassignment; service = `call`, rules = an `fn` (no decision table; a rule engine is reached as a service), expression = `least_busy(…)`. `away ana cover bo` does the common case with no program at all (seen in the tests only).

Totals: `+` 5 (G9, M5, A11, A17, C7), `+/-` 3 (M3, M8, A6), `-` 0.
