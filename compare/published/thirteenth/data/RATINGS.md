# Leash, rated by the criteria of the data patterns (WDP1 to 40)

A line each: number, name, rating; file and test; the words of the criterion that decide. `live` = also played with `leash serve` on a local port.

1. Task Data: **+**; `01-task-data.leash`, "each instance has its own, made afresh, and main's of the same name is untouched"; "explicitly declared at task level with task level scoping". The task is a workflow with a `let`; an agent's `task` declares its parameters and result only.
2. Block Data: **+**; `02-block-data.leash`, "all components of the block read its security and its limit"; "block task level scoping", "formal parameter passing to and from a block".
3. Scope Data: **+**; `03-scope-data.leash`, "three steps share the estimate"; "binding data elements to a subset of the task instances" (a workflow nested in place; read outside, the name is refused: `try/03a.leash`).
4. Multiple Instance Data: **+**; `04-multiple-instance-data.leash`, three tests; "specific to an individual execution instance", no extension "to manage the partitioning and coalescence".
5. Case Data: **+/-**; `05-case-data.leash`, three tests, and `try/05b.leash`; "case data elements must be explicitly passed to and from subprocesses". `use context` reaches all of them, but is given at the start, has no type and is read-only (`try/05c.leash`).
6. Folder Data: **+**, live; `06-folder-data.leash`, "two cases share folder A, one of them also has B"; "accessible by multiple cases on a selective basis", "m-n basis" (a `memory` by key; each component names the key).
7. Workflow Data: **+**, live; `07-workflow-data.leash`, "every case reads the matrix, the next ones as it was changed"; "accessible to all components in each and every case", and its value can be "modified during process execution". A case under way goes on with a note as it stood when it began, unless under `hold`; figures and memories are read as they stand (`07b-seen-by-a-running-case.leash`).
8. Environment Data: **+**, live; `08-environment.leash`, "a file and a service, in one workflow"; "both from files and via external applications or APIs".
9. Task to Task: **+**; `09-task-to-task.leash`, "the route reaches the fuel, and nothing else does"; "directly passed", "independent of the task definitions themselves".
10. Block Task to Sub-Workflow: **+**; `09-task-to-task.leash`, "nominated data in, nominated data out"; only the "nominated subset" passes (`try/10a.leash` is refused).
11. Sub-Workflow to Block Task: **+**; same test; "possible to limit the range" passed back (`try/11a.leash` is refused).
12. To Multiple Instance Task: **+**; `12-multiple-instance.leash`, "each album is one instance's, ..." and "each instance has the whole list"; "all instances ... or distributing them on a selective basis".
13. From Multiple Instance Task: **+**; same file, "each album ..." (in the order of the list) and "two of three are enough"; "aggregated from multiple task instances".
14. Case to Case: **+**, live; `14-case-to-case.leash`, "a price passes from one case to another, ..."; "directly passed between workflow cases" (one signal woke two running cases).
15. Task to Environment, push: **+**, live; `08-environment.leash`, "a price is asked for, ..."; "direct workflow support for task-initiated data passing".
16. Environment to Task, pull: **+**, live; same test; "initiate requests for data and receive replies".
17. Environment to Task, push: **+**, live; `08-environment.leash`, "three readings, whenever they come"; "accept externally generated data during execution". A reading sent while the case was busy was kept; `POST /runs/{id}/tell` reached an agent at work, as text.
18. Task to Environment, pull: **+**, live; `08-environment.leash` (`shows Doing`, `GET /runs/{id}?as=auditor`), `try/18a.leash`; "respond to external requests for data": what it chose to `show`, and the results of steps that ended.
19. Case to Environment, push: **+**, live; `08-environment.leash`, "a price is asked for, ..." (`before workflow`, `on event`, `on finalize` with `handlers`); "case-initiated data passing", independent of the tasks. By state only, not by a data condition nor a clock.
20. Environment to Case, pull: **+/-**, live; `08-environment.leash`, same test; "at any time": a case asks where a `call` step stands, which is a task's request (16) again. What is independent of the steps, a hook, throws the reply away. Who counts a `call` as the case's own request rates it +.
21. Environment to Case, push: **+/-**, live; `21-environment-to-case.leash`, "the case hears while it works"; "limitations on the times at which data can be passed to cases": it enters where a `wait for signal` or an `ask` stands, not into a value the case already has; and live the listening branch heard only when the other had ended (`bugs/03-...leash`).
22. Case to Environment, pull: **+**, live; `08-environment.leash` (`review_performance`); "respond to external requests for data at any time" (asked while busy, while waiting, after the end).
23. Workflow to Environment, push: **+/-**, live; `08-environment.leash`, "global data goes to the warehouse"; "support for the workflow engine to initiate data passing": only a scheduled workflow of the program's own, with a `call`. `on event note.written { call }` sends the value from before the write (`bugs/04-...leash`).
24. Environment to Workflow, pull: **+**, live; `08-environment.leash`, "the watch asks, and says each loan that is new or changed"; "the workflow engine to initiate requests for data and receive replies" (`watch`, outside any case).
25. Environment to Workflow, push: **+**, live; `08-environment.leash` (`PUT /notes/mining/permits`, then `develop_mining_leases`); "an API call to set data elements in the process environment".
26. Workflow to Environment, pull: **+**, live; `08-environment.leash` (`GET /notes/mining`, `GET /team`); "respond to external requests for data".
27. By Value, incoming: **+**; `09-task-to-task.leash`, both tests; "accept data elements passed to them as values", any type, explicit.
28. By Value, outgoing: **+**; same tests; "pass data elements to subsequent components by value".
29. Copy In/Copy Out: **+/-**; `29-copy-in-copy-out.leash`, three tests; "any limitation on the data source": a task's `reads:` and `remembers:` do it with a `memory` only; from a service or a note it is two steps of one's own (`try/29a.leash`, `try/29b.leash`).
30. By Reference, unlocked: **+**, live; `30-by-reference.leash`, "the place goes round, ..."; "a reference to the location ... in some mutually accessible location".
31. By Reference, with lock: **+/-**, live; `31-by-reference-locked.leash`, both tests; "the locking requirements cannot be declaratively specified as part of the data passing request": `hold` stands around the step, names a lock and not the data, and a writer who forgets it is let through (`careless`, live).
32. Transformation, input: **+**; `32-transformation.leash`, its test; no limit "on the type of data elements that can be passed to transformation functions".
33. Transformation, output: **+**; same test; `return f(x)` of any type; an agent's `task` has `fix:`, which keeps the type.
34. Task Precondition, existence: **+/-**; `34-preconditions.leash`, the four tests on the tape; "cannot be satisfied declaratively as part of the task declaration": `require` stands on a workflow, `gate` on a tool's call; on a `task` it is refused (`try/34b.leash`, `try/34c.leash`), and in a workflow nested in place it is accepted and not looked at (`bugs/02-...leash`).
35. Task Precondition, value: **+/-**; `34-preconditions.leash`, the tests on the countdown and the gate; "limited range of preconditions supported": `require` reads the inputs only (`try/35e.leash`); nothing waits until it holds, but a loop of one's own.
36. Task Postcondition, existence: **+**; `36-postconditions.leash`, "repeated until the ignition data exists"; "internal task repetition".
37. Task Postcondition, value: **+**; `36-postconditions.leash`, "repeated until it is full", "by a measure from outside", "a person is asked again until it is full"; no "limitations on the range of data elements".
38. Event-based Task Trigger: **+**, live; `38-event-trigger.leash`, five tests; all three variants, "external processes ... identify the correct task instance to signal" (`where`), the alarm code passed.
39. Data-based Task Trigger: **+/-**, live; `39-data-trigger.leash`, three tests; "limited range of potential data triggers": `follow ... until` watches a tool's answer; for the process's own data the writer must say a signal, or `follow` a tool that does nothing (`try/39d.leash`). `wait until loan.margin < 85` is refused (`try/39a.leash`).
40. Data-based Routing: **+**; `40-routing.leash`, six tests; "both exclusive choice and multi-choice".

Totals: 31 `+`, 9 `+/-`, 0 `-`.
