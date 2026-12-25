# Leash against the 40 workflow data patterns

Programs in this folder; each named test passes with `leash test <file> --holes off`. "live" = also tried with `leash serve` or `leash run` against a local service.
The last column gives the words of the page's criterion that decide.

1. Task Data: **+** · 01-task-data.leash, "the working trajectory gives the path, and each run has its own" · "explicitly declared at task level with task level scoping" (inputs of a top-level task, `let` in a nested workflow; the `task` block of an agent itself takes no `let`)
2. Block Data: **+** · 02-block-data.leash, "each part of the block reads the security details" · "explicitly declared at block task level with block task level scoping"; "formal parameter passing to and from a block"
3. Scope Data: **+** · 03-scope-data.leash, "three tasks are told the estimate, the fourth is not" · "binding data elements to a subset of the task instances"; "limit data update or read actions to defined tasks"
4. Multiple Instance Data: **+** · 04-multiple-instance-data.leash, all three tests · data specific to each execution instance of a task
5. Case Data: **+/-** · 05-case-data.leash, "every step reads them; the sub-workflow is given them" (refusals: try/t7, try/t9) · "Data elements must be passed to sub-workflows"; only `use context`, set at the start and never changed, reaches everything
6. Folder Data: **+** · 06-folder-data.leash, "two cases share the folder they name, a third has another"; live · "binding of folder data elements to cases on an m-n basis" (a `memory` by the folder's key)
7. Workflow Data: **+** · 07-workflow-data.leash, both tests; live (try/t10) · "visible to all components of a workflow"; can be modified during execution (a shared note is read as it stood when the run began, unless in a `hold` or after a wait on it)
8. Environment Data: **+** · 08-environment-data.leash, all five tests; live · "direct support for accessing external data elements both from files and via external applications or APIs" (`read()` stays in the program's folder)
9. Task to Task: **+** · 09-task-to-task.leash, "the coordinates reach the second task" · data passed directly between task instances of a case
10. Block Task to Sub-Workflow Decomposition: **+** · 10-block-and-subworkflow.leash, "the claims go in, two values come back" · explicit passing by parameters
11. Sub-Workflow Decomposition to Block Task: **+** · the same test (refusal: try/t11) · explicit passing back by the result
12. To Multiple Instance Task: **+** · 04-multiple-instance-data.leash, "each instance has the shared history, its own result and its own notes" · data passed to each instance directly
13. From Multiple Instance Task: **+** · the same test · "aggregated from multiple task instances and forwarded"; "handles synchronization of data passing"
14. Case to Case: **+** · 14-case-to-case.leash, "what one finds the other, already running, uses"; live, three concurrent cases · a construct for passing data between concurrently executing cases (`emit` / `wait for signal`)
15. Task to Environment, Push: **+** · 08-environment-data.leash, "the miles are recorded outside", "an agent pulls and pushes in its task"; live · "direct workflow support"
16. Environment to Task, Pull: **+** · 08-environment-data.leash, "the cost needs the price of the day", "an agent pulls and pushes in its task"; live · "direct workflow support"
17. Environment to Task, Push: **+** · 17-environment-to-task.leash; live: `POST /runs/{id}/tell` reached the agent of a task under way, whose result was not taken until it had read it · "accept externally generated data during execution" (plain text only; typed data go to the case, not to the task)
18. Task to Environment, Pull: **+** · 17-environment-to-task.leash and 08-environment-data.leash; live: `GET /runs/{id}/events` gave goal, tool arguments and answers of a task still at work, `GET /runs/{id}` what the case shows · "respond to external requests for data" (`values=yes` has nothing of a task that has not ended)
19. Case to Environment, Push: **+** · 19-case-to-environment.leash, both tests; live · "direct workflow support" for the case (`on finalize`, `on event` → a handler)
20. Environment to Case, Pull: **+** · 20-environment-to-case.leash; live · "cases to initiate requests for data and receive replies from external applications at any time" (`call`, `follow`)
21. Environment to Case, Push: **+** · 17-environment-to-task.leash, "measurements come while the task goes on"; live · "accept externally generated data at any time during execution"
22. Case to Environment, Pull: **+** · 17-environment-to-task.leash; live (`shows`, `GET /runs/{id}?values=yes`) · "respond to external requests for data at any time"
23. Workflow to Environment, Push: **+** · 23-workflow-and-environment.leash, both tests "23: ..."; live · "direct support" for the engine to pass workflow data out (`on change` + `call`)
24. Environment to Workflow, Pull: **+** · 23-workflow-and-environment.leash, both tests "24: ..."; live (one minute apart) · the engine requests workflow data from outside (`watch`)
25. Environment to Workflow, Push: **+** · 23-workflow-and-environment.leash, "25"; live (`PUT /notes/market/permits`) · "accept externally generated data during execution"
26. Workflow to Environment, Pull: **+** · 23-workflow-and-environment.leash; live only (`GET /notes`, `/team`, `/memory`) · "respond to external requests for data"
27. Data Transfer by Value, Incoming: **+** · 09-task-to-task.leash · values, no shared address needed
28. Data Transfer by Value, Outgoing: **+** · 09-task-to-task.leash · the same
29. Data Transfer, Copy In/Copy Out: **+/-** · 29-copy-in-copy-out.leash, all three tests · "limitation on the data source that can be accessed in a copy in/copy out scenario": `reads:` + `remembers:` serve only a `memory` of the program; from outside it is the program's own two calls
30. Data Transfer by Reference, Unlocked: **+** · 30-by-reference.leash, "the place is passed, and what stands there is read" · "block, case or workflow level data can be accessed by all associated workflow components"
31. Data Transfer by Reference, With Lock: **+/-** · 30-by-reference.leash, the three other tests (refusals: try/t21, try/t22) · "the locking requirements cannot be declaratively specified as part of the data passing request"
32. Data Transformation, Input: **+** · 32-data-transformation.leash · "transformations can be specified on all data elements"
33. Data Transformation, Output: **+** · 32-data-transformation.leash · the same (`return f(x)`; a task's own `fix:` keeps the type, try/t14)
34. Task Precondition, Data Existence: **+** · 34-preconditions.leash, "no tape: skipped, and the case goes on", "a tape", "a tape and no disk: this thread ends" · "satisfied declaratively as part of the task declaration" (`require` of a `task`; an `ask` or a `call` takes none, try/q1, try/q2: an `if` around it)
35. Task Precondition, Data Value: **+** · 34-preconditions.leash, "it waits for the clearance, then for the 2" · "direct precondition support at task instance level", "broad range"
36. Task Postcondition, Data Existence: **+** · 36-postconditions.leash, "not over until both are there", "a person is asked again" · "direct postcondition support ... at task level", "must support internal task repetition"
37. Task Postcondition, Data Value: **+** · 36-postconditions.leash, "filled until it is full", "never full: it does not complete" · the same (a shared note in it is read as it stood when the run began: bugs/ensure-of-an-ask-reads-the-first-note)
38. Event-Based Task Trigger: **+** · 38-event-trigger.leash, all three tests; live · "task instance initiation ... on an event trigger", "facilities for external processes to identify the correct task instance to signal"
39. Data-Based Task Trigger: **+/-** · 39-data-trigger.leash, both tests; live (refusals: try/t15, try/t17, try/t18) · "Limited range of potential data triggers": shared and own notes, figures and queues only, against "any data element accessible within a process instance"
40. Data-Based Routing: **+** · 40-data-based-routing.leash, all three tests · one or several of the branches chosen by a value (`if`; `parallel a if ... and b if ...`)

Totals: + 36, +/- 4, - 0.
