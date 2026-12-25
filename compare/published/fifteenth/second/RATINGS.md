# Ratings (38 patterns: 31 `+`, 7 `+/-`, 0 `-`)

Every file is in this folder; `leash test <file>` passes. "real" = also done against `leash serve` with my own requests.

## Control flow
- 5 Simple Merge: **+** | c05-simple-merge.leash, "bobcat, then the estimate once" | "a construct which satisfies the description": a step after `if`/`match` is written once and played once, with no waiting.
- 8 Multi-Merge: **+/-** | c08-multi-merge.leash, "two have ended: two reviews are open at once", "the same with branches" | not "a construct which satisfies the description" for branches: the branches of a `parallel` have no common next step that is played once for each (probe/c08-each.leash is refused); only as a `for … parallel` over a list with a `match` inside. All threads are kept, but the page refuses "general support" to exactly this highly structured way (FLOWer's subplans). Borderline.
- 9 Structured Discriminator: **+** | c09-structured-discriminator.leash, four tests | `after 1 of a, b`; it is not reset "without all tasks in incoming branches having run to completion" (test 3).
- 11 Implicit Termination: **+** | c11-implicit-termination.leash | "possible to have multiple final nodes": branches end each on their own, the run when nothing is left. (A workflow other than `main` has to `return`.)
- 21 Structured Loop: **+** | c21-structured-loop.leash | "a construct": `repeat until` (post-test). Pre-test is an `if` around it; `while` is refused on purpose.
- 22 Recursion: **+** | c22-recursion.leash | "a construct that satisfies the description": `run` of itself with `depth: 2..32`.
- 26 Cancel Multiple Instance Task: **+** | c26-cancel-mi-task.leash; real | "at any time", unfinished "withdrawn", completed "unaffected": `stop protein`. What the completed ones yielded is `none` after a `stop`; each item's own `race … or { wait 1h }` keeps it.
- 28 Blocking Discriminator: **+** | c28-blocking-discriminator.leash; real | no "ambiguity in how the join condition is specified" (`after 1 of`); "blocked until reset": signals are kept for the next round of the `repeat`. Threads of a `for … parallel` need a `lock` around it. Borderline.
- 30 Structured Partial Join: **+** | c30-structured-partial-join.leash | `after 2 of a, b, c`: no "ambiguity in how the join condition is specified".
- 36 Dynamic Partial Join for MI: **+** | c36-dynamic-partial-join.leash | creation can be "disabled" (`until once`, `until gate.closed`); the condition is "evaluated each time". 90 % of all begun so far needs a team `metric`; notes do not work there (probe/once-notes.leash).
- 39 Critical Section: **+** | c39-critical-section.leash; real | a "specific construct": `lock` and `hold`, keyed by `run_id()` for one process instance.

## Data
- 5 Case Data: **+/-** | d05-case-data.leash; refused: probe/d05-outside.leash, d05-notes.leash | "case data elements must be explicitly passed to and from subprocesses": a workflow that is `run` reads none of its caller's. (`use context` reaches everywhere, but is fixed at the start.)
- 7 Workflow Data: **+** | d07-workflow-data.leash; real (probe/d07-stale.leash) | seen by all cases and modifiable "during process execution". A case under way goes on reading a note as it began; `metric` and `memory` as they stand.
- 10 Block Task to Sub-Workflow: **+** | d10-block-to-subworkflow.leash; refused: probe/d10-more.leash | it is possible "to limit the range of data elements": only what is given to `run`.
- 21 Environment to Case, Push: **+** | d21-environment-to-case-push.leash; real | no "limitations on the times at which data can be passed": `POST /signals`, kept if nobody waits yet.
- 27 By Value, Incoming: **+** | d27-by-value-incoming.leash | explicit, typed, other names, any type.
- 30 By Reference, Unlocked: **+** | d30-by-reference-unlocked.leash | "Block, case or workflow level data can be accessed by all associated workflow components": a `memory` by its key.
- 31 By Reference, With Lock: **+/-** | d31-by-reference-locked.leash; real; refused: probe/d31-nolock.leash, d31-hand.leash | the lock "cannot be declaratively specified as part of the data passing request": the receiver takes it by a `hold` of its own, and a held lock cannot be handed to a workflow that is `run`.
- 35 Task Precondition, Data Value: **+** | d35-task-precondition-value.leash; refused: probe/d35-ask.leash, d35-call.leash, d35-run.leash | "Direct precondition support at task instance level", skip, delay and end: `require … else`. For agents' tasks alone; before an `ask`, `call` or `run`, `wait until` or `if` stands.
- 40 Data-Based Routing: **+** | d40-data-based-routing.leash | both variants: `if`/`match`, and `parallel a if … and b if …`.

## Resources
- 4 Authorization: **+/-** | r04-authorization.leash; refused: probe/r04-suspend.leash | "Authorisation is incorporated in the work distribution mechanisms": who may answer is whom the `ask` names. `access` is apart, but for a whole workflow, with nothing for suspend, release or claim; `ask` takes one role.
- 5 Separation of Duties: **+** | r05-separation-of-duties.leash; real | "specified in the process model in terms of relationships between tasks": `not work(prepared).who`.
- 6 Case Handling: **+** | r06-case-handling.leash; real | "specified at process level": `person: adviser(handler)`. Has to be said again in every nested workflow (probe/r06-nested.leash).
- 8 Capability-Based: **+** | r08-capability-based.leash | capabilities "in the process model" (`people: staff`), needs per task, both taken into account by the list the `ask` is given.
- 14 Allocation, Single Resource: **+** | r14-allocation-single.leash; real | "directly allocating a work item to a single resource": `ask sub_editor(whom)`.
- 17 Shortest Queue: **+** | r17-shortest-queue.leash; real | `least_busy(list)`.
- 21 Resource-Initiated Allocation: **+** | r21-26-29-30-32-worklist.leash, "21: …"; real | `claim`, apart from `begin`, no "side effects" on the case.
- 24 System-Determined Queue Content: **+** | real only (same program, `GET /worklist`) | "able to impose a default ordering": late, `priority`, `due`, oldest.
- 26 Selection Autonomy: **+** | real only (same program) | "any of those currently in its work queue": Ana took the least pressing.
- 29 Deallocation: **+** | same file, "29: …"; real | "(allocated or commenced)": `release`. A question put to one person by name goes back to that person (probe/r29-named.leash).
- 30 Stateful Reallocation: **+** | same file, "30: …" (question and queue item); real | "without loss of state": `draft` and notes go with `pass`. To somebody of the same role.
- 32 Suspension/Resumption: **+/-** | same file, "32: …"; real; refused: probe/r32-queue.leash | "limitations on the work items that can be suspended": only a question that says `suspend up to`, never an item of a queue.
- 41 Configurable Allocated Visibility: **+** | real only (same program) | "configure the extent to which knowledge of allocated work items is accessible": `taken: [manager, clerk]`, `seen by manager`.
- 43 Additional Resources: **+/-** | r43-additional-resources.leash; probe/r43-roles.leash; real | "limitations on the situations in which multiple resources can be modelled": `share` is for a colleague of the same role; propane is a signal and a question the program has to foresee.

## Exceptions (no criteria: the brief's)
- Resource Unavailability: **+** | ex-unavailable-continue.leash | `on fail unavailable`; an `ask` that names nobody fails with the reason, and `on fail { skip }` on the `run` around it goes on; `release after`, `pass to … after`.
- Re-offer from offered (ORO): **+/-** | ex-offers.leash "ORO: …"; real | `pass to clerk(["Cy","Di"]) after 1d`: for questions, and by time alone. For any other reason the program ends the question in a `race` and puts a second one.
- Reallocate (ARA): **+** | ex-offers.leash "ARA: …"; real | `pass`, by a role that `access { pass: … }` names, at any time; `pass to clerk("Cy") after 2d`.
- Continue with the current case (CWC): **+** | ex-unavailable-continue.leash "CWC: …" | `skip`, `isolated as`: the other work goes on untouched.
