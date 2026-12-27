# Leash against the 43 control-flow patterns

`+` full, `+/-` partial, `-` none, by each page's own "Evaluation Criteria". "real" = also played on `leash serve` with my own requests (`real.py`, `runs/more.py`).

1 | Sequence | + | 01-05-basic.leash "1 …" | "explicit representation of dependency between two tasks": steps in their order
2 | Parallel Split | + | 01-05-basic.leash "2 …" | "a construct … split into two or more concurrent branches": `parallel … and …`
3 | Synchronization | + | 01-05-basic.leash "3 …" | "construct which satisfies the description": the end of `parallel`; `after a, b`
4 | Exclusive Choice | + | 01-05-basic.leash "4 …" | "construct": `if`/`else`, `match`
5 | Simple Merge | + | 01-05-basic.leash "5 …" | "construct": what stands after the `if`, played once
6 | Multi-Choice | + | 06-07-37-or.leash "6 …" | not the work-around whose decision is "divided across multiple split constructs": conditions on the branches of one `parallel`
7 | Structured Synchronizing Merge | + | 06-07-37-or.leash "7 …" | "will synchronize all active threads emanating from the corresponding Multi-Choice": the end of that `parallel`
8 | Multi-Merge | +/- | 08-multi-merge.leash "8a", "8b" (real); 08-refused.leash | "a construct which satisfies the description": none; all threads are kept and may merge at once, but only through a loop over the branches' names with a `match`, or signals the run says to itself
9 | Structured Discriminator | + | 09-30-29-32-joins.leash "9 …" (real) | does not "reset without all tasks in incoming branches having run to completion": `after 1 of`
10 | Arbitrary Cycles | +/- | 10-38-cycles.leash "10 …"; 10-refused-goto.leash | "unstructured cycles that have more than one entry and/or exit point": several exits by `break`/`return`; a second entry only by a table of places in a `repeat` + `match`
11 | Implicit Termination | + | 11-43-20-ends.leash "11 …" (real) | "possible to have multiple final nodes": done when no branch has anything left
12 | MI without Synchronization | + | 12-15-instances.leash "12 …" (real) | not "a distinct process instance", same data: `for … parallel` in a branch beside the rest. (`spawn` alone would be +/-: a run of its own)
13 | MI with a priori Design-Time Knowledge | + | 12-15-instances.leash "13 …" | not by "task replication or loops" in turn: `for … parallel 6`, all six at once
14 | MI with a priori Run-Time Knowledge | + | 12-15-instances.leash "14 …" | "construct": the list is worked out in the run
15 | MI without a priori Run-Time Knowledge | + | 12-15-instances.leash "15 …" (real) | "construct": `for … and each signal …`
16 | Deferred Choice | + | 16-deferred-choice.leash (real); 16-refused-*.leash | no "restrictions on which branches can be selected or withdrawn" where events choose (message, time, a condition, an answer): `race`, or branches that `stop` each other. A person's `claim`/`begin` of a task is not an event that chooses ("16b")
17 | Interleaved Parallel Routing | + | 17-39-40-interleaved.leash "17 …" (real); x-probes.leash | no "limitations on the set of tasks", none "suspended during execution": `parallel` with `after`, each step in `hold lock(case)`
18 | Milestone | + | 18-milestone.leash (real) | "a specific construct": a branch `after opening while closing`
19 | Cancel Task | + | 19-25-26-27-cancel.leash "19 …" (real) | no "side-effects … marked as complete": `stop name`; the step reads `cancelled`
20 | Cancel Case | + | 11-43-20-ends.leash "20 …" (real) | no "process instance being marked as complete": ends `cancelled`, workflows inside it too
21 | Structured Loop | + | 21-22-23-24-loops-triggers.leash "21 …" | "construct": `repeat … until` (test at the end)
22 | Recursion | + | 21-22-23-24-loops-triggers.leash "22 …"; 22-no-depth.leash | "construct": a workflow runs itself, `depth: 2..32`
23 | Transient Trigger | + | 21-22-23-24-loops-triggers.leash "23 …" (real) | "construct": `wait for signal … from now`
24 | Persistent Trigger | + | 21-22-23-24-loops-triggers.leash "24 …" (real); 24-before-the-run.leash | triggers "retain a discrete identity": each signal has an id and is taken by one wait
25 | Cancel Region | +/- | 19-25-26-27-cancel.leash "25 …" (real); 25-refused-step.leash; 25-refused-nested.leash; 25-successor-early.leash | "if the process model must be changed in any way": each step of the region must first be made a named branch of one `parallel` around the one that stops
26 | Cancel MI Task | + | 19-25-26-27-cancel.leash "26 …" (real) | no "limitations on the range of tasks": `stop` of the branch with the loop
27 | Complete MI Task | + | 19-25-26-27-cancel.leash "26 27 …", "27 …" | no "limitations on when", the next task is "triggered normally": `stop` and what stands after the block, or a deadline in each item
28 | Blocking Discriminator | +/- | 28-31-33-unsafe.leash "28a", "28b" (real) | "a construct that satisfies the description": the join is one, clear; the blocking is put round it by hand (a lock of the run, or `repeat` over kept signals)
29 | Cancelling Discriminator | + | 09-30-29-32-joins.leash "29 …" | no "side-effects … recorded as complete": `race`
30 | Structured Partial Join | + | 09-30-29-32-joins.leash "30 …" (real); 30-fewer-than-n.leash | no "ambiguity in how the join condition is specified": `after 2 of a, b, c`
31 | Blocking Partial Join | +/- | 28-31-33-unsafe.leash "31 …" (real, over a kill -9) | as 28
32 | Cancelling Partial Join | + | 09-30-29-32-joins.leash "32 …" (real) | none "recorded as complete": `after 2 of` + `stop`, `first 2`
33 | Generalized AND-Join | +/- | 28-31-33-unsafe.leash "33 …" (real: begun, not to a finished car) | "a construct that satisfies the description": none; by a loop over a `parallel` of waits, the branches saying signals with the run's id
34 | Static Partial Join for MI | + | 34-35-36-partial-mi.leash "34 …" | no "ambiguity": `once 7 as early`
35 | Cancelling Partial Join for MI | + | 34-35-36-partial-mi.leash "35 …" | no "ambiguity": `first 400`
36 | Dynamic Partial Join for MI | + | 36-dynamic.leash (real); 36-ninety.leash; 36-once-reads-old-note.leash | creation can be "disabled": `until once`, `until <condition>`; the condition is `once early.… `
37 | Local Synchronizing Merge | + | 06-07-37-or.leash "37 …" | no "ambiguity": `after a, b` over branches with an `if`
38 | General Synchronizing Merge | +/- | 10-38-cycles.leash "38 …"; 10-38-refused.leash | "a construct that satisfies the description": `after` waits for a loop inside a branch and not for one that can never come; a way back between branches cannot be written
39 | Critical Section | + | 17-39-40-interleaved.leash "39 …" (real) | "a specific construct for the pattern": `lock` and `hold`
40 | Interleaved Routing | + | 17-39-40-interleaved.leash "40 …" (real) | no "limitations on the range of tasks", "precisely once", not "suspended": as 17
41 | Thread Merge | + | 41-42-threads.leash "41 …" (by hand: real) | no "programmatic extension" for one batch: `once 10 as batch`
42 | Thread Split | + | 41-42-threads.leash "42 …" | no "programmatic extension": `for n in range(1, 3) parallel 3`
43 | Explicit Termination | + | 11-43-20-ends.leash "43 …" (real) | "can meet the description": `return` in any branch; the rest is cancelled, the run is `done`

Totals: 36 `+`, 7 `+/-`, 0 `-`.
