# Ratings (r6)

## Data
8 Environment Data: + 08-environment-data.leash "the task reads the sensor, a file and a program"; run for real against standin.py. "direct support ... both from files and via external applications or APIs" (api, tools, programs of the machine, read_file, MCP). A database is reached by one of these, not by SQL of its own.
15 Task to Environment Push: + 15-task-to-environment-push.leash both tests; real POST seen. "Direct workflow support for task-initiated data passing": `call`, and `tools:`+`requires:` of a task.
20 Environment to Case Pull: + 20-environment-to-case-pull.leash; "at any time": `follow` in a branch `while` the work goes on, into per-run notes.
21 Environment to Case Push: + 21-environment-to-case-push.leash; for real with POST /signals on 21611. "accept externally generated data at any time during execution": signals to a run, kept from its beginning, taken in a branch beside the work. (A data element of a case cannot be set from outside directly, as shared notes can: the case has to say that it listens.)
23 Workflow to Environment Push: + 23-25-workflow-environment.leash test 1; real: the change of the note was POSTed by the server. "engine to initiate data passing": `on change notes.x` begins the pushing workflow.
25 Environment to Workflow Push: + same file, test 2; real: PUT /notes/leases/permits, checked against its type (400 for rubbish), and an `expose` that writes it.
27 By Value Incoming: + 27-28-by-value.leash; explicit, typed (x-value-wrong.leash is refused).
28 By Value Outgoing: + same.
29 Copy In/Copy Out: +/- 29-copy-in-copy-out.leash. `reads: [m(k)]` + `remembers: m(k) {..}` copies in at the task's start and back once it ended well, but only for a task of an agent and only for a memory/session of the program: "limitation on the data source", "only in specific situations". Outside source, person, whole workflow: the program's own two calls.
31 By Reference With Lock: + 31-by-reference-with-lock.leash, x-31-nolock.leash (refused); real on 21612: second run waited. `holds client(number)` [shared] at the head of the receiver, keyed by the reference it is given; `guards` makes the compiler demand it; hold handed on through `run`.
32 Data Transformation Input: + 32-transformation-input.leash; `fn` in any argument (workflow, tool, question).
39 Data-Based Task Trigger: + 39-data-based-task-trigger.leash; `wait until <cond>` in a branch for case data, `when <cond> as role` for process data.

## Resource
1 Direct Distribution: + R01-04-06-07-people.leash "R1 only Fred"; people from staff.json (`people:`), `ask mechanic("fred")`. "allocated to a specific resource identified in the organisational model".
4 Authorization: +/- same file "R4 ...". Held: only the three roles may finalise, also after a `pass`; only a senior manager may suspend (`access { suspend: [...] }`); pass, release, view offers, view allocations likewise. Not met: "a distinct security framework ... independent of the routing mechanism": who may do an item is said only in the `ask` that hands it out ("authorisation is incorporated in the work distribution"); a role cannot be authorised without being offered; choose, concurrent, reorder, skip, chained, piled execution have no word; `access` is per workflow and role, so a task gets its own only by being a workflow.
6 Case Handling: + same file "R6 ..."; `person: advisor(who)` once in the workflow, also for the workflows it runs. "Allocations implied/specified at process level".
7 Retain Familiar: + same file "R7 ..."; `ask umpire(work(score).who)`.
18 Early Distribution: + R18-early.leash; real on 21616 (on the captain's worklist with "early": true, claimed). "commit to executing potential work items ahead of the time". Restrictions met: not in `if`/loop/parallel branch, no clock on it (x-18-if.leash), and it can be answered, not only booked, before its turn.
22 Resource-Initiated Execution (Allocated): + R22-23-28-32-41-items.leash "R22 ..." (2 tests); `begin`.
23 Resource-Initiated Execution (Offered): + same, "R23 ..."; real on 21613: gone from the other's list.
28 Escalation: + same, "R28 ..." (3 tests): `pass to cfo after 3d` from a begun item; by hand by a manager (`access { pass: [manager] }`) in all three states. "either manually or automatically", "in any state". (By hand only to people of the roles the question names; an item of a queue is passed only by its holder, x-28-queue.leash.)
32 Suspension/Resumption: + same, "R32 ..." (2 tests); real: stays on her list. With a clock the program says `suspend up to` or `access { suspend: [secretary] }`.
41 Allocated Work Item Visibility: + same; real on 21613: `access { taken: [worker, foreman] }` shows it to both, without it only to its holder.

## Exceptions (E-exceptions.leash)
Deadline expiry: + "deadline, OFF", "a start deadline"; `timeout .. then abort|notify`, `due`, `else .. after`, `pass to .. after`, `within:`. A deadline for the start only for an item of a queue (`wait until jobs.status(id).state != "ready" timeout 1d`), not for an `ask`.
OFF: + "deadline, OFF", "OFF-RCC", "a start deadline". BUG: after `timeout .. then abort` in a workflow run with `on fail { skip }`, the offer is not withdrawn (b1.leash, b1-real.leash); `race { ask } or { wait 2d  fail }` withdraws it (b2-real.leash).
OFC: + "OFC at the deadline", "OFC at a word from outside": `race`, the steps after go on; withdrawn for real on 21615.
SFF: + three tests: `timeout .. then abort` of a begun question, `within:` of an agent's task, `stop` + `fail` at a signal.
NIL: + "NIL ..."; `on fail { skip }`, `isolated as _lost`; x-nil.leash: an agent's task too.

## Agents
Each: what the page asks for; rating; file and tests; what decided.

G1 Single-agent system: one model, a set of tools, a full system prompt; it reads the request, plans, chooses its tools itself, several steps; told when to use each tool; answers from what it found (order status).
  + G1-single-agent.leash, 3 tests (several calls of its own choice; a call the policy forbids; an answer without looking, refused twice, the owner told); real run against my stand-in.
G4 Loop: a fixed sequence of agents repeated; exit by a number of rounds or a state of one's own, asked at the end or at any point of the round; writer and critic; no endless loop.
  + G4-loop.leash, 3 tests (content after a round; never good: ends after five; out in the middle by `break`). Tests only.
G7 Coordinator: a model takes the request apart, sends each part to an expert agent, dynamic routing; customer service (status, return, refund); brings it together.
  + G7-coordinator.leash, 3 tests (two parts to two experts; one fails and the other goes on, refund asks the owner; nobody's part goes to a person); real run.
M10 Cost optimization: a model to fit each agent's work; tokens watched per agent and per run; compaction between agents.
  + M10-cost.leash, 2 tests; two real runs, `leash costs --by agent|step` and per run. Compaction is a task of a small model that reads `work(dig).log` (or `take_last`, `session .. summarized`); nothing is compacted unless the program says so.
M12 Human participation: observer, reviewer, escalation target; optional or mandatory; approval that advances or feedback that loops; state persisted at the gate, no replay; gates scoped to single tool calls.
  + M12-human.leash, 3 tests; real on 21617: server stopped and started again at the gate, no model turn repeated.
A6 Speech and voice: voice query by phone/microphone; STT; a streaming interface for audio in and out in real time; telephony: routing of the call, DTMF (menu, digits, back from speech to keys), media transport; caller ID and prior context to the model; several turns; TTS; multilingual.
  +/- A6-voice.leash, 4 tests (menu, digits up to #, speech turn with history and caller ID, not understood -> keys, put through, silence, hang-up); real on 21618 with an OpenAI-like stand-in: each sentence was spoken and played while the model still wrote (the first about 2.4 s before its end). A6b-barge-in.leash, real on 21619: spoken over, the model's stream is cut, `work(answer).so_far` says how far it got.
  Not met: "uses a streaming interface to manage audio I/O in real time", "Real-time speech understanding": STT is given a finished recording, a clip is played whole; no audio stream, no realtime model, no telephone connection. A gateway of one's own in front holds the call, cuts the turns and speaks HTTP signals.
A11 Multi-agent collaboration: a goal from a user; roles taken by the agents themselves or given; shared memory, queues or chaining; debate, ask, propose parts to each other; own model and prompt each; parallel; synthesis; optional validator; kick-off, timeout, fallback, retry; boundaries by role; emergent routing.
  + A11-collaboration.leash, 2 tests (blackboard; one proposes, two reach for it, one gets it; question to a peer; validator says no once; a peer down; never agreed: ends after 8 rounds); A11b-peers.leash, 1 test and a real run: no rounds and no one in the middle, peers write to each other by signals, the addressee chosen by the model as an `Agent`. The moves (Say/Ask/Propose/Take) are a type of the program's own.
A12 Prompt chaining: discrete calls in a row, each on the last one's output; linear or branching; structured intermediates; on record; validation, filter, enrichment from outside in between; plan -> code -> test -> explain.
  + A12-prompt-chaining.leash, 3 tests (tests send it back; refused branch; never passes). Tests only.
A13 Routing: a first model sorts; inputs made ready first; images, text, structured each in their way; route to an agent, a tool, a workflow, another pattern; easy to extend; dynamic tool choice.
  + A13-routing.leash, 5 tests; real runs with an image and with words.
A15 Orchestration: a model plans, takes apart, hands to workers with tools, memory, prompts of their own; watches progress; puts together; several levels; project manager with researchers, writers, quality.
  + A15-orchestration.leash, 2 tests (order between parts, a part handed on by a worker with `new_task`, second plan, a failing worker taken over, one part lost); real run: independent parts at once, the dependent one after. Tasks made by agents go two deep at most.
C1 Business rules: discount from sum and customer type, rules apart from the process, then the bill.
  + C1-business-rules.leash, 2 tests; `fn` as a table or as `match`; a customer type left out is refused (x-c1-missing.leash).
C5 Additional information after a user task: form in a portal; then another person, or a service.
  + C5-additional-information.leash, 3 tests; real on 21621: page at /claim, form, the specialist's worklist, answer.
C6 Batch of marketplace orders: at intervals, a batch fetched, one instance of another process for each order.
  + C6-batch.leash, 3 tests; real on 21620 (C6-real.leash): the schedule fired by itself, 3 runs begun, a second and third import booked nothing twice (`one per`, `once by`). In `leash test` a spawned run is only recorded, not played.
