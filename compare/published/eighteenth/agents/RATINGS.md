# Ratings (Leash 2.8.0, 6361ee583)

Written item by item, in the order given. Programs and tests are in this folder; `tries/` holds what the compiler refused and the real runs.

## Patterns for systems of agents

**M3, Group chat**

What the page asks for:
- several agents with their own model and knowledge in one shared thread that accumulates; what one says the next ones read; the thread is there afterwards ("all agents and humans in the loop emit output into a single accumulating thread");
- a chat manager (a model) that decides who speaks next, gives new instructions from what was said so far, and says when it is done; free brainstorming up to a strict turn order;
- a person in the thread: observes, adds insight unasked, answers "agents' knowledge requests in real time"; and "can optionally take on dynamic chat manager responsibilities";
- no endless loop: a cap, a few agents; agents that only read;
- maker-checker: clear criteria, the feedback goes back to the maker, an iteration cap, a fallback (a person, or the best result with a warning);
- the example: community, environment and budget agents debate a park proposal, the employee takes part, the result is one proposal.

Rating: **`+/-`** - `41-group-chat/main.leash`, tests "the manager gives the floor, each reads what was said, the employee is asked, and the result is one proposal", "no consensus within the turns allowed: the employee decides",
"a person gives the floor", "the checker pushes it back with what is wrong, then approves", "at the cap a person takes over"; for real with stand-in models (`tries/go41.sh`, `tries/rules41.py.log`, `tries/run41`).
Met directly: `speakers: [community, environment, budget] up to 8` (each with its own model, `system`, `knows`; the leader gives the floor, says what it wants, hands in the result), `work(debate).log`, `ensure judge by`, `retry 2 ask employee`.
What decided, all of it the person in the thread. "All agents and humans in the loop emit output into a single accumulating thread": a person is no speaker (`tries/41a`: "agent `employee` is not declared").
What the employee answers to a question (a workflow as a tool) is read only by the agent that asked: for real the budget agent, given the floor next, was not sent "moved to 12 m". What they say unasked (`leash tell`) reaches those who speak later, but is no part of the thread:
it is not in `work().log`, and is put again to everybody at each turn as if "just told you ... newer than what your tools answered". "Humans can optionally take on dynamic chat manager responsibilities": only by the program's own loop, with the thread carried by hand (`consult_led_by_a_person`).

**M8, Reliability**

What the page asks for, point by point: (1) timeout and retry; (2) graceful degradation when one or more agents fault; (3) errors surfaced, so that the next agents and the orchestrator can respond; (4) an agent's output checked before it is passed on
(low confidence, malformed, off the point), then retry, ask for clarification or halt; (5) a circuit breaker for agent dependencies; (6) agents isolated from each other: compute, no shared single point of failure, and a shared model endpoint or knowledge store that limits its rate
when agents run in parallel; (7) checkpoints, to recover from a fault or a new code deployment. Behind it: node failures, partitions, message loss, cascading errors.

Rating: **`+`** - `42-reliability/main.leash`, eight tests, each named after its point: (1) `within: 20s`, `on fail transient { retry 2 backoff 1s by 2 up to 10s }`, `escalate to spare`; (2) `for ... parallel 5 isolated as lost with failure`;
(3) the kind of each failure is given to the next agent and to the caller, `fail ... as unavailable code`; (4) `ensure f.confidence >= 0.6 else "..."`, `ensure judge by checker`, an `enum` with `Unsure(question)` put to a person, `fail`; (5) `rest: 10m after 2 failures`, over all runs;
(6) an endpoint for each agent, a `remote` agent in a process of its own, `lock maas at most 2` over the agents of all runs.
For real (`tries/go42.sh`): one agent's endpoint not there, one answer malformed, five agents side by side with never more than two at the endpoint; the server killed with `kill -9` in the middle and started again on a changed program: the run went on by itself on the version it began on, answers already
had were not asked for again, and a new run began on the new version. (`tries/go43.sh`): an agent in another process killed at its work: two failures, `agent.rests`, the spare took over, and the next run did not ask it.
What decided: every point has a word of the language. Confidence is a field the program asks the model for; the language has no measure of its own, nor does the page ask for one.

**A6, Speech and voice agents**

What the page asks for:
- a voice query comes in by phone or microphone, speech-to-text makes it text; "a streaming interface to manage audio I/O in real time";
- telephony: session routing, keys pressed (menu choices, digits, beginning a workflow or a change of state, going back from speech to keys), media transport;
- the query goes to an LLM with the session's metadata (caller ID, what was said before), memory over several turns;
- the answer becomes speech and goes back by the voice channel; several languages in and out;
- capabilities: "real-time speech understanding and generation", telephony or streaming APIs, session awareness between turns; optional: RAG, session memory, traces.

Rating: **`+/-`** - `43-voice/main.leash`, five tests ("spoken question, spoken answer, sentence by sentence; ...", "French is answered by the French voice", "keys: one that is no choice, then 1 for billing",
"she speaks while it answers: it falls silent, and what she said is the next turn", "nobody speaks for two minutes: the call is over"); for real with a signed webhook and stand-ins for the gateway, the speech engines and a model that writes slowly (`tries/go43v.sh`, `tries/runv`).
Met: the gateway's events by `webhook "/phone" from header ... key`, one run for each call (`one per c.call_id`), keys as signals, `does: speech_to_text` / `text_to_speech` with a voice for each language, `session talk by caller`, `transfer`; for real the first sentence was spoken 1.5 s before
the model had written the last (`for s in words.sentences as it comes`), and a caller who cut in stopped the model, the voice and the line (`race`).
What decided: "The agent uses a streaming interface to manage audio I/O in real time" and "real-time speech understanding and generation". Sound goes in and out in whole files only: an utterance has to be cut out by the gateway, fetched by a `call` and written down whole, a sentence is spoken only
once its file is there; no realtime model or streamed transcript can be spoken to (`tries/43x.leash`: "`does` is `text`, `speech_to_text`, `text_to_speech`, `text_to_image`, `embedding`, not `realtime`"; the book says the same: "No realtime voice"). The media, and when somebody has finished speaking, are the gateway's.
A turn cut short is not in the `session`: the program has to `remember` it by hand.

**C7, Reassigning User Tasks**

What the page asks for: a user task whose "original assignee is unavailable"; a message (boundary event on the task) says so while the task is open; the new assignee is then found (1) by a service the engine calls, (2) by a rule engine, (3) by the engine itself, "e.g., by using an expression"; the
task goes to that person; when no message comes, the task ends as usual.

Rating: **`+`** - `44-reassign/main.leash` (with `staff.json`), tests "1: the message comes, the service names the next, and the first may not answer any more", "1: the next one falls ill too", "1: nobody is absent: it stays with the assignee",
"2: the rules say: a small one to a colleague of the region", "2: and a large one to the manager", "3: the engine finds who has the least to do", "away: nothing in the workflow, and the work goes on"; for real with `leash serve`, a stand-in service and two people (`tries/go44.sh`, `tries/run44`).
What decided: each of the three solutions is written with words of the language: the question in one way of a `race`, `wait for signal absent where ...` in the other, then `call stand_in` / an `fn` of the program / `least_busy(...)`, and `pass done to next "why"`, which moves the open question with its draft and
notes and takes it from the first. The engine also does it with nothing modelled (`leash away . ana --cover bo`). The rules of (2) are an `fn` of the program; a rule engine elsewhere is a `call` as in (1).
Limit seen: a service that names somebody unknown fails the `pass`, and with it the run, unless the two steps stand in a `try ... on fail { ... skip }` (`tries/44t.leash`).

## Totals

`+` 5 (data 6, resource 30, Resource Unavailability, M8, C7); `+/-` 4 (data 29, RBK, M3, A6); `-` 0.

## Wrong or misleading, and bugs

- `tries/47-try-message.leash`: a name made in a `try` and read after it: "`found` is given inside a loop, and stays there ... `let all = for ...`". There is no loop.
- `tries/45-enum-untrusted.leash`: `enum Turn { Spoke(words: Text untrusted), Quiet }`: "what `Spoke` carries has a name: `Spoke(reason: Text)`". It has one; what is not taken there is `untrusted`.
- `tries/44.leash`: a `remote` agent "takes `url`, `key`, `headers`, `timeout`, `max_turns`, `price` and `on fail`": it takes `rest` too, and it works (`tries/43desk`, `tries/go43.sh`).
- `tries/48-try-twice.leash`: a `note` (or `remember`) in a `try` that is retried counts twice, with no word from `leash check` (it warns of a tool that acts) nor from the section on `try`.
- `tries/46-audio-signal.leash`: an `Audio` in a signal or a webhook passes the type as an https address, then fails "there is no such file"; bytes in base64 are refused there and in `POST /runs`. Only `expose` and `route` take them.
- Bug, `tries/rules41.py.log` request 9 (made by `tries/go41.sh`): in a talk (`speakers`) one `leash tell` is put to the leader again at each of its turns as "has just told you this. It is newer than what your tools answered, and goes before it", also after an answer that came later.
