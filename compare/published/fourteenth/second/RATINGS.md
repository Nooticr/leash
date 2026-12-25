# Ratings (sample of 38). Line: number, name, rating, file and test, the words that decide

## control/
2 Parallel Split: + | control/02-parallel-split.leash "both are under way at the same time" | "a construct (…explicit) that allows the thread of control … to be split into two or more concurrent branches": `parallel {} and {}`
5 Simple Merge: + | control/05-simple-merge.leash, both tests | "a construct which satisfies the description": what follows a `match`/`if` is written once and played after whichever arm
6 Multi-Choice: + | control/06-07-multi-choice-sync-merge.leash "two of three…", "none of the three…" | "thread … passed to one or more of the outgoing branches"; one construct (`parallel a if … and b if …`), not the XOR/AND work-around
7 Structured Synchronizing Merge: + | same file "one of them has come, and the transfer has not begun" | "will synchronize all active threads emanating from the corresponding Multi-Choice": the end of the same block
8 Multi-Merge: +/- | control/08-multi-merge.leash (all); 08-try-after-each.leash (refused) | "a construct which satisfies the description": none for branches; `after 1 of` fires once; only by turning the branches into items of a `for … parallel` with a `match`, or by a `run` in each branch
15 Multiple Instances without a priori Run-Time Knowledge: + | control/15-27-multiple-instances.leash "a shortfall…", "not assembled…" | "possible for additional instances to be initiated … necessary to synchronize": `for … and each signal … parallel N`
27 Complete Multiple Instance Task: + | same file "somebody says enough", "said once…", live/27.leash (for real) | no "limitations on when the completion task can be initiated", subsequent tasks "triggered normally": `stop tests` from another branch. What the ended instances gave is lost with `stop` unless noted; a sent call that acts is waited for

## data/
1 Task Data: + | data/01-10-27-task-data.leash "each instance has its own…"; 01-refused-outside.leash | "Data can be explicitly declared at task level with task level scoping": parameters of a `task`, `let` in a small `workflow` (no `let` in a `task`: 01-let-in-task.leash)
10 Block Task to Sub-Workflow: + | same test; 10-refused-not-passed.leash | "some degree of control over which elements … are made accessible"
15 Task to Environment, Push: + | data/15-19-to-environment.leash "mileage is recorded" (and for real, stub/log.txt) | "Direct workflow support for task-initiated data passing to external applications"
17 Environment to Task, Push: + | data/17-25-from-environment.leash "readings come in…" (for real, live/s1) | "accept externally generated data during execution"
19 Case to Environment, Push: + | data/15-19-to-environment.leash "at its conclusion…", "also when it fails" (for real) | "case-initiated data passing … at any time": `before workflow`, `on event`, `on finalize` with `call` of a handler
25 Environment to Workflow, Push: + | data/17-25-from-environment.leash "reads the permits…" (for real: PUT /notes/mining/permits to a waiting run) | "Direct support for the workflow engine to accept externally generated data during execution"
27 Transfer by Value, Incoming: + | data/01-10-27-task-data.leash "by value, under other names" | "able to accept data elements passed to them as values"
31 Transfer by Reference, With Lock: +/- | data/31-by-reference-with-lock.leash, "one that forgets the lock writes all the same" | "partial … if the locking requirements cannot be declaratively specified as part of the data passing request"
40 Data-Based Routing: + | data/40-data-based-routing.leash, both tests | "both exclusive choice and multi-choice constructs"

## resource/
6 Case Handling: +/- | resource/06-case-handling.leash, both tests | "Allocations are … specified at process level rather than for individual task definitions": true for agents (`agent: who`), not for people, who are named in each `ask`
11 Automatic Execution: + | resource/11-19-36-37-39-agents-and-automatic.leash "11: needs nobody" | "without requiring their … work items to be allocated to a resource"
15 Random Allocation: + | resource/15-16-random-round-robin.leash "15…" (for real, live/s9, live/rnd.leash) | "picked at random from those that satisfy the selection criteria": `random(able)`
16 Round Robin Allocation: + | same file "16: round and round" (for real, live/s9) | "chosen on a cyclic basis": `in_turn(team)`, over all runs
18 Early Distribution: + | resource/18-early-distribution.leash "kim commits two weeks before…" (for real, live/s2) | "can commit to executing potential work items ahead of the time that the work items … become available": a deferred item of a queue `for pilot` is on the worklist and can be taken. Nothing keeps it from being closed before its day (third test)
19 Distribution on Enablement: + | resource/11-19-… "19: …" | "available … at the time that they are enabled"
21 Resource-Initiated Allocation: + | resource/18-21-24-33-worklists.leash "21…" (for real, live/s2: two claimed, one begun) | "commit to executing an offered work item … not obliged to commence": `claim`
24 System-Determined Work Queue Content: +/- | resource/24-work-queue-order.leash (runs: +), bugs/worklist-ignores-priority.leash (people) | "impose a default ordering of the work items in a resource's work queue": for runs urgent, due, oldest; a person's worklist is by age only, whatever priority the program gave
33 Skip: + | resource/18-21-24-33-worklists.leash "33…" (for real, live/s7: `ask.done`) | "skip … by marking it as completed": a question that gives a `T?` is declined. Only where the program says `?`
34 Redo: +/- | resource/34-redo.leash; live/s3, live/s4 | "previously been completed in a case": `leash fork --before` redoes it and all that follows, but in a copy; the old case stays open with its work items until somebody cancels it
36 Commencement on Creation: + | resource/11-19-… "36, 37, 39…" | "simultaneous creation, allocation and commencement": a task is its agent's and begun as it is reached. For a person there is no state "started" at all
37 Commencement on Allocation: + | same test (`hold desk(one of …) -> who { task … by: who }`) | "automatic commencement … at the point of allocation"; the same remark
39 Chained Execution: + | same test | "automatically trigger the execution of subsequent work items in a case once the preceding work item is finished"
43 Additional Resources: +/- | resource/43-additional-resources.leash | "limitations on the situations in which multiple resources can be … utilized": an agent may (`new_task` with `delegates`, a workflow as a tool that asks a person), a person at work on a question may not

## exception/
(AOR and SCO are not codes of the pages. Read as ARO, reoffer-a, and SCE, continue-execution; SFC, force-complete, tried as well.)
External Trigger: + | exception/work-item-level.leash "trigger: what is under way is halted and undone" | `race`/`stop` with `wait for signal`, `undo`
Work Item Failure: + | same file "failure: …" (two), exception/holder-and-backup.leash "a person says that it cannot be done…" | `on fail` of a task, a call, a `run`; an `ask` has none and is caught around a `run`
AFC force-complete-a: + | same file "AFC…" | `race { ask … } or { wait 2d }`: withdrawn from who has it, what follows begins
ARO (AOR) reoffer-a: +/- | same file "ARO…" (two) | people `release`; the program must race and put a new question
ARA reallocate: +/- | same file "ARA…" (two) | the holder may `pass`; the program must race and put a new question
SCE (SCO) continue-execution: + | same file "SCE…" | `timeout … then notify`, a branch `while` the work goes on. (SFC: +, "SFC…")
RAC remove all cases: +/- | exception/case-level-and-recovery.leash "RAC…" (two), live/s6 | an operator has it (`leash cancel --workflow`, `POST /runs/cancel`); a program only by a signal each case listens for, or `cancel w(x)` one by one (try/cancel-all.leash)
RBK rollback: +/- | same file "RBK…", try/rollback.leash | `undo`s written by hand, played as a workflow ends failed; going back to a point only by a workflow of its own in a `repeat`

Totals: 28 +, 10 +/-, 0 -
