# Control-flow patterns 1-43: ratings

Files are in this folder; a test is named by the number of its pattern. "Real" = also seen on `leash run` or `leash serve`.

1 Sequence: `+` | 01-05-basic.leash, "1 ..." | "an explicit representation of dependency between two tasks": steps follow one another in the block.
2 Parallel Split: `+` | 01-05-basic.leash, "2 ..."; real | "a construct that allows the thread of control to be split into two or more concurrent branches": `parallel`. But see bug-02: a branch that waits for a person is not resumed while another is busy.
3 Synchronization: `+` | 01-05-basic.leash, "3 ..." | "a construct which satisfies the description": the end of `parallel` waits for every branch.
4 Exclusive Choice: `+` | 01-05-basic.leash, "4 ..." | "a construct which satisfies the description": `if` / `else`, `match`.
5 Simple Merge: `+` | 01-05-basic.leash, "5 ..." | "a construct which satisfies the description": what follows the `if` or `match`, once, without synchronizing.
6 Multi-Choice: `+/-` | 06-08-or-split.leash, "6 ..." | "the work-around based on XOR-splits and AND-splits is not considered support": branches have no guard (probe/guard.leash refused); one decision only as a list worked out first, a loop over it and a `match`.
7 Structured Synchronizing Merge: `+` | 06-08-or-split.leash, "7 ..." | "synchronize all active threads emanating from the corresponding Multi-Choice": the end of the block.
8 Multi-Merge: `+/-` | 06-08-or-split.leash, "8 ..." | "preservation of all threads of control": only when the merge and all after it are written inside the body of a `for ... parallel`.
9 Structured Discriminator: `+/-` | 09-28-30-31-34-36-joins-that-go-on.leash, "9 ..." (own signals, real); 29 for `race` | "partial support if it can reset without all tasks in incoming branches having run to completion": `race` stops them.
10 Arbitrary Cycles: `+/-` | 10-21-22-loops.leash, "10 ..." | "unstructured cycles that have more than one entry and/or exit point": several exits by `break`; an entry in the middle only as a state machine of one's own.
11 Implicit Termination: `+` | 11-43-endings.leash, "11 ..." | "multiple final nodes": each branch ends by itself and the run with the last.
12 MI without Synchronization: `+/-` | 12-13-14-26-27-29-32-35-42-instances.leash, "12 ..." | "run in a distinct process instance ... or cannot access the same data elements": `spawn` does; inside the run the whole rest has to be written as a sibling branch.
13 MI with Design-Time Knowledge: `+` | same file, "13 ..."; real (serve/p9.leash) | "task replication or loops ... are not considered to constitute support": `for ... parallel 6` is a construct for it.
14 MI with Run-Time Knowledge: `+` | same file, "14 ..."; real | "a construct which satisfies the description": the list and N are values of the run.
15 MI without a priori Run-Time Knowledge: `+/-` | 15-36-41-as-they-come.leash, "15 ..."; real | "provides a construct": none adds an item to a loop that runs; done by a workflow that runs itself again at each signal, 31 times at most (`depth`).
16 Deferred Choice: `+` | 16-deferred-choice.leash, "16 ..."; real with two answers | "any restrictions on which branches can be selected or withdrawn": none (person, message, time). `race` is won by what ENDS first, so only the first step of each branch goes in it.
17 Interleaved Parallel Routing: `+` | 17-39-40-one-at-a-time.leash, "17 ..."; real | "no limitations on the set of tasks that can be interleaved", none suspended: `hold lock(case)` in the branches of `parallel`.
18 Milestone: `+/-` | 18-milestone.leash, "18 ..." | "not a specific construct for the Milestone but it can be achieved indirectly": `race` with the interval, or signals of one's own.
19 Cancel Task: `+` | 19-20-25-cancel.leash, "19 ..."; real | "side-effects ... the cancelled task being marked as complete": not so.
20 Cancel Case: `+` | 19-20-25-cancel.leash, "20 ..."; real | "the process instance being marked as complete": it is `cancelled`, with the workflows run inside it; calls under way are waited for.
21 Structured Loop: `+` | 10-21-22-loops.leash, "21 ..." | "either a pre-test or post-test condition": `repeat until`, post-test only.
22 Recursion: `+` | 10-21-22-loops.leash, "22 ..." | "a construct that satisfies the description": a workflow runs itself, `depth` 2 to 32.
23 Transient Trigger: `+/-` | 23-24-33-triggers.leash, "23 ..." | "a construct that satisfies the description": signals are always kept; lost only by a time of one's own in the signal, tested in `where`.
24 Persistent Trigger: `+` | 23-24-33-triggers.leash, "24 ..."; real | "triggers retain a discrete identity": they do. Kept 7 days only ("24 the limit").
25 Cancel Region: `+/-` | 19-20-25-cancel.leash, "25 ..."; real (serve/p5.leash) | "the process model must be changed": a `race` round each task or group; one signal reaches one wait only.
26 Cancel MI Task: `+/-` | instances file, "26 ..."; real (serve/p3.leash) | "limitations on ... the types of task instances that can be cancelled": a call that acts and was sent is waited for (bug-06).
27 Complete MI Task: `+` | instances file, "27 ..."; real (serve/p3.leash) | "subsequent tasks being triggered normally": yes, with what was found.
28 Blocking Discriminator: `+/-` | joins file, "28 ..." | "a construct that satisfies the description": none; a lock and signals of one's own.
29 Cancelling Discriminator: `+` | instances file, "29 ..."; real | "tasks which have not completed being recorded as complete": not in a real run. A call that acts delays the next step (bug-06).
30 Structured Partial Join: `+/-` | joins file, "30 ..." | "a construct which satisfies the description": `first N` stops the rest; own signals otherwise.
31 Blocking Partial Join: `+/-` | joins file, "31 ..."; real (serve/p10) | as 28, with n = 2.
32 Cancelling Partial Join: `+` | instances file, "32 ..."; real (serve/p3.leash) | "semantics of the join condition" clear: `first 2`.
33 Generalized AND-Join: `+/-` | 23-24-33-triggers.leash, "33 ..." | "a construct that satisfies the description": only as three waits for signals in a `repeat`, what comes early kept 7 days.
34 Static Partial Join for MI: `+/-` | joins file, "34 ..." | "a construct that satisfies the description": `first 7` stops the other three; own signals otherwise.
35 Cancelling Partial Join for MI: `+` | instances file, "35 ..."; real with 2 of 3 | "how the join condition is specified" is clear: `parallel 50 first 40`.
36 Dynamic Partial Join for MI: `+/-` | 15-36-41-as-they-come.leash, "36 ..."; real | "a construct which satisfies the description": none; own counting; adding can be closed.
37 Local Synchronizing Merge: `+/-` | 37-38-merges.leash, "37 ..." | "when used in a context satisfying the context assumptions": where branches nest, the end of the block; joins that overlap are refused (probe/refused/37-start-overlap.leash) and need tokens of one's own.
38 General Synchronizing Merge: `-` | 37-38-merges.leash, "38 ..." shows only the rewriting as one block | "a construct that satisfies the description": no merge asks whether another branch may still come (probe/refused/38-start-in-if.leash).
39 Critical Section: `+` | 17-39-40-one-at-a-time.leash, "39 ..."; real | "a specific construct for the pattern": `lock` and `hold`.
40 Interleaved Routing: `+` | 17-39-40-one-at-a-time.leash, "40 ..."; real | "limitations on the range of tasks", "precisely once", "suspended": none, once, not. The engine picks the order, not the person.
41 Thread Merge: `+/-` | 15-36-41-as-they-come.leash, "41 ..." | "any degree of programmatic extension": the end of a loop merges its own threads; others are counted by hand.
42 Thread Split: `+` | instances file, "42 ..." | no "programmatic extension": `for n in range(1, 3) parallel 3`.
43 Explicit Termination: `+/-` | 11-43-endings.leash, "43 ..." | "when this end node is reached, any remaining work is cancelled": `return` is refused beside other branches (probe/refused/43-return-in-parallel.leash); the process has to stand in a `race`.

Totals: 23 `+`, 19 `+/-`, 1 `-`.

"joins file" = 09-28-30-31-34-36-joins-that-go-on.leash; "instances file" = 12-13-14-26-27-29-32-35-42-instances.leash.
