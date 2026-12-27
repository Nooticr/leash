# Reader r2: ratings

Rule: BRIEF.md. Each item: what the page asks for, the file and test, the rating, what decided.

## C16 Deferred Choice: +
Asks: several branches stand open; the surroundings (message, person, data, resource, timeout) choose one, by the start of its first task, as late as possible; the others are withdrawn; one instance of the choice at a time. Criterion: full = a construct that does it; partial = a restriction on which branches can be chosen or withdrawn.
Shown: `c16/main.leash` (13 tests): `race { ask .. } or { wait 48h }`, `listen { on a {..} on b {..} }`, a race of a person, a message, a value kept, a moment; the late answer refused. Real: `real/c16` on a server, postman and courier at the same instant (one winner, the other withdrawn).
Decided: `race` and `listen` are the construct (the same as BPEL's pick, which the page calls full). Limit, noted: a way is chosen when it ENDS; a person who has *begun* a question loses it to a clock beside it (test "begun is not chosen"), so the choice by starting is a question "do you start?" before the work, or a queue item that `expires`.

## C25 Cancel Region: +/-
Asks: disable any set of tasks of a process, running or not begun, not connected; the cancelling task may be of the region (it ends, then is cancelled last). Criterion: partial when the model must be changed in any way to accommodate the region.
Shown: `c25/main.leash` (5 tests): `stop search, dna, exhibits` over named branches scattered over a graph, one waiting, one not begun, one far off; the cancelling branch itself; `race` for "all that comes after". Real: `real/c25b` (a read under way is let go of after 1.5 s of 8, a write is let finish and what follows it never begins), `real/c25` on the command line.
Decided: `stop` names BRANCHES of a `parallel` around it, not tasks. `refused/c25-sequence.leash`: a task inside a sequence, in an inner `parallel`, in a loop or in a workflow that is `run` cannot be named ("no `parallel` around this step has a branch of that name"), so the model is redrawn as one flat graph of branches ("the process model must be changed in any way"). And the arrows must be changed too: what comes `after` a stopped branch that had not begun begins at once, before the branch's own predecessors have ended (real/c25: "The day in court?" asked before "The charge?"), and the run may then fail: `bugs/stop-whole-plan`.

## C38 General Synchronizing Merge: +/-
Asks: a merge that fires when every active incoming branch has come, or it is certain that the others never will; in non-structured, concurrent processes with arbitrary loops (Figure 56: a way back from the end of one branch to the start of another). Criterion: full = a construct that satisfies the description.
Shown: `c38/main.leash` (7 tests), `real/c38` (Figure 56 answered over HTTP, the server killed in the middle: E asked once, after the token sent back had been dealt with).
Decided: `parallel .. and e after b, c` is such a merge for branches that are left out, stopped, or loop within themselves. "arbitrary looping structures" are not met: no branch can go back into another (`refused/c38-back.leash`: `go to` is refused in a `parallel`). It can be had by re-coding the graph as tokens: `for t in start and each signal token parallel 10 { match t.at { .. emit token(..) } }`, whose end ("no item is under way and none has come") is the merge: the program rebuilds places and arrows by its own `match` and `emit`, and has one such merge per loop.

## D22 Case to Environment, Pull: +
Asks: a running case answers requests for its data elements that come from outside, at any time. Criterion `+`: direct support to respond to external requests for data at any time.
Shown: `d22/main.leash` (3 tests); real `real/d22`: a department asks `GET /visas/V-1` (a `route` over `visa.status(id)`, `shows`/`show`) and the server's own `GET /runs/visa("V-1")?values=yes` while the case is in the middle of a call (answered in 58 ms), waits for a person, and does not exist (404).

## D29 Copy In/Copy Out: +/-
Asks: a component copies data from an external source (inside or outside the process) when it begins, works on its copy, and copies the final values back when it is done. Criterion: partial with any limitation on the source, or when usable only in specific situations.
Shown: `d29/main.leash` (4 tests): a task's `reads: [cases(id)]` / `remembers: cases(id) { statements }` copies in at the start, back at the end, only when its checks hold; the same by hand over a file for a person's task. Real: `real/d29` (a stand-in model; a second run changes the record while the copy is out: the copy back is refused and nothing written over).
Decided: `reads`/`remembers` belong to an agent's task and to the program's own `memory` alone: "limitation on the data source that can be accessed" and "only in specific situations". A question to a person takes neither (`refused/d29.leash`), nor does a workflow; from a file, a service or a database the program writes the read, the check for changes and the write itself.

## R2 Role-Based Distribution: +
Asks: name one or more roles at design time; the item goes to all members, one executes it; who is in the role is known at run time. Criterion `+`: an integrated organisational model that supports roles, and the item directed to one resource of the role.
Shown: `r02-27/main.leash`: `ask manager`, `ask manager, chief`, `ask manager(least_busy(..))`, `people: staff` (staff.json: roles and who is under whom); a clerk refused, a claim keeps the others out. Real `real/r27`: each manager's `GET /worklist`, a manager added to staff.json, who then answers the older run too.
Noted (bug, small): `GET /worklist?as=manager&who=cy` lists the managers' questions with `"yours": true` for a clerk, and for a name that is on no list; the answer itself is refused.

## R27 Delegation: +
Asks: a resource hands an item allocated to it and not begun to another named resource, by hand or automatically (criterion `+`); all of them before a leave; what if the other may not do it.
Shown: `r02-27/main.leash`: `answer total with pass "abe"` with no claim before; refused to one who is not of the role or not known, or by one who has nothing to do with it; `away eva for 14d cover abe`. Real `real/r27`: one passed over HTTP, then `POST /worklist/away` moves the other, and one that is put to her during the leave goes to him.

## NIL no action: +
Shown: `recovery/main.leash`, test "NIL": `on fail { skip }`: tried once, nobody told, nothing undone, the case goes on.

## RBK rollback: +
Asks: reverse the state to a stated point (by default the current item, any preceding one possible) by undoing what was done since, from the log.
Shown: `recovery/main.leash`, two tests "RBK": the point is where a `try` begins; `undo { call void_label }` beside each step, `undo` alone for what the engine keeps; played last first, then on again from the point (`retry`), and all of it when it fails for good. Real `real/rbk`: `POST /runs/{id}/fork {"before": "address", "instead": true}` on a waiting run: the label voided, the note put back, the reservation kept, the question asked again, and `not_undone` names the call that nothing takes back.
Noted: `not_undone` does not name a `note` changed with no `undo` beside it, which stays changed (real/rbk, `plain`).

## COM compensate: +
Asks: a compensation process, an entire process if need be, attached to the exception.
Shown: `recovery/main.leash`, tests "COM": `undo { run let_go(..) }` beside a step, on failure and on cancel; `try .. on fail { skip }` then `run make_up(..)` that asks a person and waits.

## E51 Message History: +
Asks: a list, in the header and apart from the body, of every component a message has passed through, the originator included, each adding its line; for an aggregator a tree, or the history of one of the messages.
Shown: `e51/` (tests of `desk`), real `real/e51` through mosquitto: a Leash shop, a Python program between (which adds its own line), a Leash desk of three components whose `book` joins two messages, back to the shop: `received(b).trail` reads seven lines in order, each with its `source`, and `after` ["c-A7","p-A7"] makes the tree; the body is untouched (`real/e51/billed.json`, `checker.out`).

## M3 Group chat (Microsoft): +
Asks: one accumulating thread; a manager that says who speaks next, with new instructions from what was said; modes from brainstorming to gates; agents each with its model and knowledge, reading only; a person as participant, observer or manager, answering in real time; a result or consensus; no endless loop. Maker-checker: criteria, feedback, cap, and at the cap a person or the best with a warning. Example: the park proposal.
Shown: `m3/main.leash` (5 tests): `speakers: [community, nature, budget, employee] up to 8`, `knows:` and `tools:` of each agent, the employee changes the proposal and it is talked over again; `led by employee`; `repeat up to 3` with a checker's marks and the best with a warning; `ensure judge by checker rubric` with `retry 2` and then a person. Real `real/m3` (a stand-in model for the four agents): the thread as each agent read it (`llm.log`), the employee's remark in the middle (`POST /runs/{id}/tell`) read by the one who speaks and by the chair, their answer when given the floor, the live feed (`feed.txt`), and the cap: after the 8th floor the chair has no `hand_over` left and must finish.
Noted: a chair that gives the floor to two in one turn: the second is dropped, and the chair is not told.

## A6 Speech and voice agents (AWS): +/-
Asks: a voice query heard by a speech-to-text module; "a streaming interface to manage audio I/O in real time"; telephony: session routing, keys (menu, numbers keyed in, transitions, back from speech to keys), media transport; a model with the session's data (caller, what went before) and memory over the turns; the answer spoken and returned; several languages; memory between turns.
Shown: `a6/main.leash` (3 tests) and real `real/a6` with stand-ins for the three models: `does: speech_to_text`, `does: text_to_speech`, a `route` a telephone service calls with a form (keys or a recording) and that answers with a sound (`content-type: audio/wav`), a menu, a card number, the state of the call and the caller kept in `memory`, `session` of 20 turns (the second question goes with the first), a voice for each language, back to the keys after two that were not understood.
Decided: not met: "The agent uses a streaming interface to manage audio I/O in real time" and "Real-time speech understanding and generation": a recording is heard whole and an answer spoken whole. `refused/a6-live.leash`: "`streams` names `speak`, whose result holds a file: a caller is given a file once the run is over". The book says it itself (No realtime voice): a realtime service must stand in front and hold the stream.

## O17 Fork: +
Asks: named branches at once; the output of all, or `compete`: one winner whose output is the task's; and what every task has (`if`, input, output, timeout, then, metadata).
Shown: `o17/main.leash` (6 tests): `parallel nurse {..} and doctor {..} and porter if night {..}` in a `try within 10s`; `race`, and `race isolated as lost` for a branch that fails. Real `real/o17`: two calls of 1 s and 2 s done in 2.0 s; the race over in 1.1 s and the slower read let go of; the timeout at 10.2 s.

## O18 Emit: +
Asks: publish an event to a broker with id, source (made when not given, else the author's), type, time, subject, datacontenttype, dataschema, data, and any other attribute; values worked out at run time.
Shown: `o18/main.leash` (2 tests), real `real/o18/heard.txt`: three events as mosquitto gave them: one with every property said, one with id, source, type and time made by the engine, one of `application/xml` with its schema.

## O24 Shell: +
Asks: a shell command with arguments, input, folder and environment; await or not; what comes back: stdout, stderr, code, all, none.
Shown: `o24/main.leash` (3 tests), real `real/o24`: `call sh(args: ["-c", command, "sh"] + args, stdin:, env:) -> r: ProcessReply` in `root: "work"`, each of the five returns, arguments not read as commands, code 3 an answer and no failure; `run_shell` the same, shut in; not awaited: `spawn` of a workflow (done 3 s after the one that began it had ended); stopped at its 20 s.

## O30 Retry policy: +
Asks: when and when not to try again (by a condition), a delay, constant, linear or exponential backoff, a limit of number, of the time of one try and of all, jitter from..to, by name.
Shown: `o30/main.leash` (5 tests), real `real/o30` (`log`): constant 0.4 0.4 0.4; linear 0.3 0.6 0.9; exponential 0.2 0.6 1.0 1.0 (`by 3 up to 1s`); jitter 100 to 600 ms added, other pauses in each run; `retry unlimited for 2s`; `within: 500ms` for one try; `when` / not when over status and words, a 404 tried again; the same for a block (`try`); all as `failures <name>` and `on fail as <name>`.

## O32 Flow directives: +
Asks: after any task: go on, leave this block, end the workflow, or go to a task by its name (also from a choice and from a failure).
Shown: `o32/main.leash` (11 tests): `stages` and `go to wrap(..)`, forwards and back, from a `match`, after a `try .. on fail { skip }`, within a loop's item and within a branch; `return` from a stage, a loop and a branch; `continue` and `break` in a loop; the last step of a stage leaves the block. Real `real/o32` on the command line.
Noted: a step that is jumped to must be a stage, and says itself where to go next; `break` leaves loops alone, so a branch or a `try` is left in its middle by a `go to` its last stage. The refusal in a branch is wrong in its reason (`refused/o32-branch.leash`: "its steps are played side by side, in no order to stop in", where the steps of a branch follow one another).

# Totals: 14 +, 4 +/-, 0 -

# Bugs
- `bugs/stop-whole-plan`: a branch stopped before it had begun lets the branch `after` it begin at once; when that one ends before the ones ahead, the run fails with all its work done: "the run did not play its whole plan". Real: `real/c25/r2.jsonl`.
- `bugs/same-task-name`: two workflows with a task `talk`: a test of one is held to the `led by` of the other.
- `real/r27`: `GET /worklist?as=manager&who=cy` gives the managers' questions, `"yours": true`, to a clerk, or to a name on no list.
- `real/m3/llm.log`: two `hand_over` in one turn of the leader: the second is dropped and nobody is told.
