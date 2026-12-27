# Ratings (r4): google.txt G1-G11, azure.txt M1-M12

## G1 Single agent
Asks: one agent = a model + a set of tools + a full system prompt; the model alone plans which tools, in which order; the run ends when it answers.
Page's example: customer support (order status, delivery, returns).
Files: prog/g01-single.leash (3 tests), live/g01.py (stand-in; tools really called).
Rating: +
Decided by: live, the stand-in chose find_order, then track_parcel, then answered; with a model that loops, `max_turns` stopped it and the owner was told.

## G2 Sequential
Asks: fixed linear order, output of one = input of the next, no model orchestrates. Example: extract, clean, load.
File: prog/g02-sequential.leash (2 tests).
Rating: +
Decided by: each task reads what the one before handed in (`expect told`); a lost record stops before the load.

## G3 Parallel (concurrent)
Asks: several specialists at the same time on one input, outputs gathered to one answer, no model orchestrates. Example: sentiment, keywords, category, urgency of feedback.
File: prog/g03-parallel.leash (2 tests), live/g03.py.
Rating: +
Decided by: live, four 1.5 s turns and a fifth in 3.08 s: side by side.

## G4 Loop
Asks: a sequence of agents repeated until a termination condition (max iterations or a custom state), no model orchestrates; can exit in the middle; no infinite loop.
File: prog/g04-loop.leash (3 tests).
Rating: +
Decided by: ends on the score, on the count, and mid-round.

## G5 Review and critique
Asks: generator, critic with predefined criteria; the critic approves, rejects, or sends back with feedback; loop until approved or a limit. Example: code + security auditor.
File: prog/g05-critique.leash (3 tests).
Rating: +
Decided by: all three verdicts and the exhausted limit.

## G6 Iterative refinement
Asks: one or more agents change a result stored in session state over rounds; ends at a quality threshold or max iterations; a generator, an evaluator, a prompt enhancer that feeds the next round.
File: prog/g06-refine.leash (2 tests).
Rating: +
Decided by: the enhanced prompt reaches the next round; the best draft is kept (`previous(kept)`) when the bar is never reached.

## G7 Coordinator
Asks: a central model analyses the request, splits it into sub-tasks, sends each to the specialist agent for it (own tools), routes at run time. Example: customer service: order status / return / refund.
File: prog/g07-coordinator.leash (3 tests), live/g07.py (one turn sends two parts to two specialists, logs/g07-run.jsonl).
Rating: +
Decided by: specialists are workflows with their own agent, offered as tools (`tools: [order_status, ...]`); the model picks which and with what words; a specialist's failure comes back to it. Noted: two parts of one turn are played one after the other when one of them acts.

## G8 Hierarchical decomposition
Asks: root agent splits a complex goal, delegates parts to specialised subagents, who do it or split again, through several levels; synthesis. Example: research (gather, analyse, write).
File: prog/g08-hierarchy.leash (2 tests).
Rating: +
Decided by: a workflow that runs itself (`depth: 5`), the agent hands in `Split(parts: [{goal, who: Agent}])`; three levels played, the lowest cannot split (`without`).

## G9 Swarm
Asks: a dispatcher agent picks who begins; every agent can speak to every other (share, criticise, build on); any agent hands the task on or gives the final answer through the dispatcher; nobody above them; an explicit exit condition (max iterations, a time limit, consensus). Example: product design by market, engineering, finance. The page says the inter-agent communication and the loop are logic "you must design".
Files: prog/g09-swarm.leash (3 tests: agreement, 12 turns, time over first), prog/g09b-consult.leash (an agent turns to another in the middle of its own work, who turns to a third).
Rating: +/- (first written `+`; changed at the end, so that the same thing gets the same rating as in M5)
Decided by: "each agent can communicate with every other agent", "Any agent in the swarm can hand off the task to another agent": no agent speaks or hands over to another by itself; the program's loop carries who is next (`previous(next)`) and writes every line of the talk into a list. The page does say one "must design" this logic, so it is a near call. What is there: the next speaker is a value the agent hands in (`by: who`), what all see is `notes table per run`, `repeat up to most until table.agreed.len == 3`, `race { ... } or { wait 20m }`; and `tools: [consult]` with `depth: 4`. Noted: no message goes from agent to agent by itself: the program writes each line of the talk down, and an `Agent` cannot be a tool's argument (a choice and an `fn` stand between).

## G10 ReAct
Asks: one agent in a loop of thought (in words), action (one tool), observation kept in memory; ends on the answer, a maximum of iterations, or an error; the thoughts can be read afterwards. Example: a robot that replans its path as it finds obstacles.
Files: prog/g10-react.leash (2 tests), live/g10.py (a stand-in that plans only from the conversation; walls it finds on the way; logs/g10-run.jsonl).
Rating: +
Decided by: live, the plan changed at each wall found and the goal was reached in 7 moves; `work(drive).log` holds each thought, call and answer; `max_turns` and `on fail` end it otherwise. Not tried: a real model's own thinking transcript.

## G11 Human in the loop
Asks: at a predefined checkpoint the run pauses and sends the proposed answer to a person through an external messaging system; their evaluation comes back through it; yes: it goes out; no: a new answer, or their corrections taken in, before it goes on. Example: patient records anonymised, a compliance officer releases them.
Files: prog/g11-human.leash (3 tests: corrected then released, nobody answers, three times no), live/g11.py with `leash serve` (logs/runs-sg11).
Rating: +
Decided by: live, `call post_message` wrote to the stand-in messenger, the run parked, the officer's answer came by a `webhook` with a key (a wrong key got 401), the second round had the correction, `release` was called once, with the corrected set. (`ask officer` is the shorter form, when the application reads the server's feed.)

## M1 Sequential
Asks: agents in a fixed order, each with its own model, knowledge and tools, each works on the whole output of the one before, a common state all along. Example: contract: template, clauses (fine-tuned model), regulation, risk.
File: prog/m01-contract.leash with prog/kb (2 tests; run as `./m01-contract.leash`, see B1).
Rating: +
Decided by: `knows:` per task, `model:` per agent, `notes document per run` read by each stage; each `expect told` shows what the stage before made and only its own knowledge.

## M2 Concurrent
Asks: several agents at once on the same input, each independent; fixed set or a dynamic choice among the registered ones; one may call agents of its own; results may be kept each on its own, or put together by vote, weights, or a model's summary. Example: a stock seen by fundamental (with two under it), technical, sentiment, ESG.
File: prog/m02-concurrent.leash (2 tests), live/m02.py.
Rating: +
Decided by: `for kind in chosen parallel 4 isolated as lost`; the choice by an agent; `parallel` inside one of the four; the vote, the weights and the summary in one run. Live: 7 turns of 1 s (figures+rivals, value, 3 others, summary).

## M3 Group chat
Asks: agents in one shared thread that accumulates; a chat manager (a model) says who answers next and gives new instructions from what was said; an end (consensus, or a cap); agents only read; a person may take part or watch in real time, answer the agents' questions, change the proposal, or be the manager. Example: a park proposal, three agents with their own knowledge, an employee.
Files: prog/m03-groupchat.leash (3 tests), live/m03.py with `leash serve` (logs/runs-sm03).
Rating: +/- (first written `+`; changed at the end, for the same reason as G9)
Decided by: "a shared conversation thread" into which "all agents and humans in the loop emit output": the thread is a list to which the program adds each line, sent to each agent as data and not as a conversation, and the manager's turn-taking is a loop of the program's own. Each agent's own knowledge needs one task per agent (knowledge belongs to the task); my program has one task and shows every speaker all three bases. What is there: `notes chat per run`, the manager's `Next` (Speak / AskThem / Close), `race { wait for signal employee_said ... } or { run turn(...) }`: live, two words said in the middle of an agent's turn were in the thread at once and read by the next speaker. Noted: the thread is a list the program appends to, sent to each agent as data and not as a conversation; there is no group chat construct.

## M4 Maker-checker
Asks: maker, checker with clear acceptance criteria, turns in a fixed order, feedback back to the maker, an iteration cap, a fallback at the cap (a person, or the best result with a quality warning).
File: prog/m04-makerchecker.leash (3 tests: passed in round 2, best with a warning, a person).
Rating: +
Decided by: `repeat until passed || round == cap`, `previous(best)`, both fallbacks played.

## M5 Handoff
Asks: the agent that has the task does it, or gives it over to a better one, with full control and what it knows; each has its own knowledge and tools; one at a time; any of them may finish, or give it to a person; no endless passing round; in a conversation with a customer (web portal).
Files: prog/m05-handoff.leash (3 tests), live/m05.py with `leash serve` (two messages of one customer: the second went straight to the financial desk; logs/m05.jsonl).
Rating: +/-
Decided by: "Full control transfers from one agent to another agent". It works, but the program makes the transfer: a `repeat` that carries the next desk, the count of hands and what was said and called so far (`previous(next)`, `previous(so_far)`), a memory for who has the customer in the next message, and one task per desk with the same settings four times, since tools and knowledge belong to a task and not to an agent. Without `untold` the loop also tells each desk "No round so far met it ... Hand in something different from all of these", which is wrong for a handoff.

## M6 Magentic
Asks: no plan beforehand; a manager agent builds a ledger of goals and tasks with what the specialists find, adds, drops and reorders, has it carried out by agents that change systems, checks whether the goal is met or the work stalls; the plan can be reviewed by people before it is carried out; approval gates; guard against stalls and endless loops; escalation; a full audit trail of the plan. Example: an outage (diagnostics, infrastructure, rollback, communication).
File: prog/m06-magentic.leash (2 tests).
Rating: +
Decided by: the ledger is `notes ledger per run`, the manager hands in Do / Replan / Solved / Escalate; test 1: the plan turns from a rollback to the database, the rollback is never called, each changing step waits for a yes; test 2: a no drops the step, three stalls notify the team and end it; `limit turns 80`, `round == 30`; `ledger.trail` and the journal hold each plan. Noted: about 60 lines of the program's own; nothing in the language is a ledger.

## M7 Context and state management
Asks: decide for each agent what it is given (all of it, a compacted version, nothing but its instruction); watch the accumulated size and compact between agents (summary, pruning); for runs over several interactions or days, keep progress, results and history in a durable store and resume after interruptions; keep only the minimum.
File: prog/m07-context.leash (1 test), live/m07.py (logs/m07runs, logs/m07.jsonl).
Rating: +
Decided by: `work(read).log` / `reads: [study]` / `prompt:` with `!told` for what an agent must not see; `work().tokens_in`, a condenser when the findings pass `room`; live: killed with `kill -9` in the third file, resumed: no turn but the cut one was asked twice, no file read twice; then parked, woken by a signal in another process. `keep`, `redact`, `erase on request`, `record: result` for the minimum. Noted: a summary by a model in the middle of one agent's own conversation is not there: old tool answers are dropped.

## M8 Reliability
Asks: (1) timeouts and retries; (2) graceful degradation when one or more agents fail; (3) errors surfaced to the agents after and to the orchestrator; (4) output validated before it goes on (low confidence, malformed, off topic): retry, ask, or halt; (5) circuit breakers for agent dependencies; (6) agents isolated (compute; a shared model endpoint's rate limit; no shared single point of failure); (7) checkpoints: recovery from a fault or a new deployment.
Files: prog/m08-reliability.leash (4 tests), live/m08.py (4 runs, logs/m08live), prog/m08b-v1, m08b-v2 with live/m08b.py (server killed with -9 in the middle of a task, restarted on a new version).
Rating: +/-
Decided by: (5) "circuit breaker patterns for agent dependencies". The engine leaves a *tool* alone that says it is not connected, and only within one run; for an agent (a model, a remote agent) there is nothing. I built it: shared notes (failures in a row, open until), a lock, the clock, `skip` and an `if` before each task; live, the 4th run no longer asked the dead agent. All the rest is in the language: `within`/`timeout`/`quiet`, `retry n backoff`, `escalate to` another endpoint, `isolated as lost` and `lost` read by the next agent (seen live), `ensure`, `ensure judge`, `lock model at most 2`, versions and journals (the killed run went on in its version and moved to the new one). Compute isolation: a member or a `remote` agent per container; not tried with containers.

## M9 Security
Asks: (1) authentication and secure networking between agents; (2) privacy of what agents tell one another; (3) audit trails; (4) least privilege; (5) the user's identity across agents, security trimming in every agent; (6) content safety guardrails at the user's input, tool calls, tool responses and the final output.
Files: prog/m09-front (3 tests), prog/m09-finance, live/m09.py (a sign-in place with signed tokens, two screens, documents by person); two `leash serve`, one behind TLS (logs/runs-m09front, logs/m09.jsonl).
Rating: +
Decided by: live: (1) `provider: remote` over https with a key, a wrong key refused; `signed_in` refused no token and a token for another program; (2) `mask emails before model`: the model saw `[email#1]`; `deny cards ... to model`; (3) `sign journals with`: `leash audit --verify` checked every signature; (4) `policy for` each agent, checked by the compiler; (5) `claims: { person: "sub" }`, and `person` fixed in each agent's tool where the model cannot change it: ana and eve got their own documents and budgets; `person` given by hand refused; (6) a flagged question reached no agent, a flagged document was left out, a flagged search not made, `ensure check moderate`. Noted: the screens of tool calls and answers are a wrapper workflow one writes per tool, not one declaration; the other program is told who the person is in an input, not by their token; `knows:` takes no person, so trimmed knowledge must be a tool.

## M10 Cost optimization
Asks: (1) each agent a model that matches its task; (2) token use watched per agent and per orchestration run; (3) compaction between agents.
File: prog/m10-cost.leash (1 test), live/m10.py (5 runs, logs/m10runs).
Rating: +
Decided by: `leash costs --by agent`, by workflow (mean and p90 a run) and by step of one run gave the stand-in's tokens; `limit money "0.05" USD` stopped the run with the huge file before the dear model, `policy for thinker { limit turns 2 per hour }` the third; the large model was sent 120 tokens of facts and not the file.

## M11 Observability and testing
Asks: (1) every agent operation and handoff instrumented; (2) performance and resource metrics for each agent (baseline, bottlenecks); (3) testable interfaces for individual agents; (4) integration tests of the whole with rubrics or a model as judge, not exact matches.
Files: prog/m11-observe.leash (2 tests), live/m11.py (stand-in and trace collector); logs/m11.out (spans), logs/runs-sm11.
Rating: +
Decided by: live: `--trace` sent a span for the run, each workflow, each agent (name, model, tokens, ms) and turn: planner 406 ms, worker 146 ms; `leash costs --by agent`; the planner is played alone through its own workflow; `leash eval` played cases twice, a referee graded them on three criteria, a bar not met was reported and the runs that missed it named. Noted: `score` in an `eval` takes only conditions, so the grading model is a task in a workflow of one's own; time per agent is in the spans, not in `/metrics` nor `leash costs`. `eval live` (a judge over real runs) did not work with a judge at an address of one's own (bug B2); the page does not need it.

## M12 Human participation
Asks: (1) people as observers in a group chat, reviewers in maker-checker, escalation targets; (2) each optional or mandatory; (3) an approval that goes on, or feedback that loops back; (4) state kept at a mandatory gate, resumed without playing the agents again; (5) gates on given tool calls only, the low-risk ones going alone.
Files: prog/m12-people.leash (4 tests), live/m12.py; logs/runs-sm12, logs/m12.jsonl.
Rating: +
Decided by: live with `leash serve`: the observer saw the run and added a word (a race with ten minutes makes it optional), the 900.00 refund stopped at the owner, `kill -9`, restart: 4 model turns before and 4 after, no refund; yes: 1 refund; the reviewer sent the letter back once and then let it go: 7 turns in all, none twice. Tests: a small refund asks nobody; a no pays nothing; the desk that cannot is answered for by the expert.

