# Ratings of reader r5 (leash 2.8.0, 7d74ba222)

## Control flow
- 8 Multi-Merge: `+`. control/08-multi-merge.leash (3 tests). "each enablement of an incoming branch results in the thread of control being passed to the
  subsequent branch": `for job in jobs parallel 3 { done = match job {...}  <shared steps> }`: the list is the multi-choice, the arms are the branches, what stands after the `match` is
  the one subsequent branch, played once per thread; two that are there at once are both kept. Not with `parallel {..} and {..}`: `after each of a, b` is refused (08b).
- 10 Arbitrary Cycles: `+`. control/10-arbitrary-cycles.leash. "unstructured cycles that have more than one entry and/or exit point": `stages` and `go to`: two entries, two exits, one way back from outside.
- 25 Cancel Region: `+/-`. control/25-cancel-region.leash. `stop a, b` withdraws a set of tasks that are no connected subset, what follows them goes on. But "It rates as partial support if the process model must
  be changed in any way": only a branch of a `parallel` around the `stop` has a name to be stopped by; a step in the middle of a sequence, a loop or an inner `parallel` has not (25b, 25d: refused), so each task of the region is made a branch `after` the one before.
- 28 Blocking Discriminator: `+`. control/28-31-blocking-joins.leash. `parallel a {..} and b {..} and check after 1 of a, b {..}` in a loop: second triggers wait (kept signals) until all have come and the block is over; threads of one case that come side by side: `hold`.
- 31 Blocking Partial Join: `+`. The same file, `after 2 of a, b, c`. Join condition is written out, no ambiguity.
- 33 Generalized AND-Join: `+`. control/33-generalized-and-join.leash. `wait for signal engine and chassis and body where ... -> e, c, b` in a loop; what comes too early is kept (`kept 30d`), used once; also with the case's own branches emitting.
- 38 General Synchronizing Merge: `+/-`. control/38-general-sync-merge.leash, 38c-cross-branches.leash, real38 (for real). The page's own figure works directly (`parallel x if c1 {stages..} and y if c2 {..} and e after x, y`).
  But a way that goes back into another branch: `go to` may not leave a branch (38b, refused). It needs the graph played as data, a loop `for t in .. and each signal enabled` whose end is the OR-join: an indirect way.

## Data
- 29 Copy In/Copy Out: `+/-`. data/29-copy-in-copy-out.leash, data/29c-notes.leash. For an agent's task it is there: `reads: [witness(id)]` copies in as the task begins, `remembers: witness(id) {..}` copies back once its checks have passed,
  held to the version read; a task that fails copies nothing back. The criterion's partial words decide: "any limitation on the data source" (only a `memory` or a `session` of the engine; a service or database outside is a `call` before and a `call` after)
  and "only in specific situations" (a person's `ask` takes no `reads`/`remembers`: 29b refused). A workflow gets its shared `notes` copied in as it begins, but writes back by a step of its own.

## Exceptions
- Recovery action "rollback": `+/-`. exception/rollback.leash (3 tests), exception/instead (for real, `leash fork --before address --instead yes`). In the program `try {..} on fail { retry }` goes back to the start of the block and plays the `undo`s; from outside a person goes back to any
  step of a run. But "reversing the preceding process execution events recorded in the execution log" is only as far as the program wrote an `undo` for each: the engine's own effects, all on the journal (shared and per-run notes, items added to a queue), stand and are counted twice.

## Agent patterns
### M3 Group chat: what it asks for
- several agents, each with its own model and knowledge, in one shared, accumulating thread that all of them read; they challenge and defend; agents only read (no acting tools)
- a chat manager that says who speaks next, from what has been said, and that can run another mode: free talk, or a formal turn-based sequence with a gate (maker-checker)
- people in the thread: an employee adds insight and answers the agents' requests as it goes on; optionally a person is the manager
- an end: consensus / checker approves, or a cap on rounds; what then (a person, or the best result with a warning)
- a result made of the talk; the whole talk kept for audit
Rating M3: `+/-`. agents/M3-group-chat.leash (4 tests: the park example with a request to the employee, no consensus, maker-checker with cap and a person), agents/M3-order.leash (the cap), real-m3 (for real with `serve`: what each speaker is sent, an answer to an agent's
request, `tell` in the middle: the employee's words reach every later speaker). What decided: "humans can optionally take on dynamic chat manager responsibilities", and "all agents and humans in the loop emit output into a single accumulating thread": `speakers`
takes agents only, and only an agent leads (M3b: `agent parks_employee is not declared`). With a person who leads or has the floor, the loop, the turns and the thread are the program's own (agents/M3c-person-leads.leash, 20 lines).
What the employee answers through a tool is read by the agent that asked alone; what is said by `tell` is read by all, but is not in `work(debate).log`.

### A6 Speech and voice agents: what it asks for
- a voice query from a phone/microphone; speech to text
- a streaming interface for sound in and out in real time; telephony: session routing, media transport
- DTMF: menu choices, numbers typed (account, PIN), transitions of the call by a key, from speech back to keys
- the words go to an LLM with the session's data (caller id, what was said before), over several turns
- the answer is spoken (TTS), through the voice channel
- real-time understanding and generation; several languages; telephony or streaming APIs; memory between turns
Rating A6: `+/-`. real-voice/main.leash (5 tests; for real against stand-ins of a telephony service, an LLM that streams, STT and TTS: real-voice/standins.log). Works: call started/keys/speech/barge-in/hang-up as signals of a `webhook`, menu and stages, keys collected with `listen quiet 5s until "#"`,
routing to a person, caller's memory and session, each sentence spoken (as text to the line, or by the program's own TTS) while the next is written (`as it comes`), the talk stopped when the caller breaks in and what was heard remembered.
What decided: "The agent uses a streaming interface to manage audio I/O in real time" and "Real-time speech understanding": a model that hears is given a finished recording, one that speaks gives a finished file, no tool call or socket carries sound as it comes;
so the streaming has to be done by a service in front that turns speech into web calls. (The book says so itself, appendix-06: "No realtime voice".)

## Enterprise Integration Patterns
### E08 Messaging Bridge. Asks for: messages on one system available on the other; pairs of adapters, each for a pair of channels; a map from one set of channels to the other; the format of one turned into that of the other.
Rating: `+`. integration/bridge (2 tests; for real between MQTT and NATS, both ways, with a changed format, a topic made of the value, an unreadable message set aside, one that came while the bridge was down), integration/bridge2 (the same channel both ways, no echo). Two `events` blocks and a
workflow of three lines for each pair (a signal that a `hear` says is not sent on by another block's `send`, and nothing says so: bugs/hear-to-send).

### E21 Dynamic Router. Asks for: an input, outputs, and a control channel; each participant announces itself there with the conditions under which it takes a message; a rule base; a message evaluated against all rules and routed; no change in the router when a participant comes or goes.
Rating: `+`. integration/router/main.leash (2 tests; for real on NATS: go.sh, again.sh). The control channel is two `hear`s, the rule base a `memory … by place { keep 7d }` (kept over a restart, one that is silent for a week is dropped), all rules evaluated by one step `recall rules where …`, the place chosen by the value
(`send routed r to "r5.to.{r.to}"`). No table by hand, no loop. Limits: the shape of a condition (kinds, least, most) is the router's, a participant fills it in and cannot send an expression; its place is one word below a prefix the router names ("x.y" and ">" refused, only in the server's log).

### E51 Message History. Asks for: a list attached to the message of all applications/components it passed through since its origin, the originator included; in the header, apart from the body; every component adds one entry; where one message comes of several, a tree (or one of the histories).
Rating: `+/-`. integration/history: `.trail` is kept by the engine, apart from the body, each run adds its line and none can forget to; a tree by `after` (dia: "b-1 after s-1+k-1"); over a workspace of three programs (ws). For real over NATS between two Leash servers (go.sh): the trail does not go out with the event, and what comes in begins anew
("came by bus"), also between two Leash programs; the list of applications had to be written into a header by hand and passed on by hand (`attributes: Map { "history": … }`). Decides: "a list of all applications that the message passed through since its origination", "part of the message header".
In a workspace a run begun by two signals of two members loses one branch of the tree (bugs/workspace-joined).

(A6, added: from speech back to the keys by `*`, a test of real-voice; 6 tests. By a looser reading, a telephony service that turns sound into web calls and back is what the page takes for granted, and then A6 is `+`; I keep `+/-` because "a streaming interface" itself, a socket that carries sound as it comes, cannot be used by a program.)

Totals: `+` 7 (8, 10, 28, 31, 33, E08, E21); `+/-` 7 (25, 38, data 29, rollback, M3, A6, E51); `-` 0.
