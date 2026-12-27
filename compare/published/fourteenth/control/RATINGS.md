# Leash against the 43 control-flow patterns

Files are in this folder; a test is named by the number it begins with. "real" = also played with `leash run` or `leash serve`
(`srv/real.leash`, with the slow local tool `tool/slow.py`, and the numbered files served).

| # | Pattern | Rating | File, tests | Words of the criterion that decide |
|---|---|---|---|---|
| 1 | Sequence | + | 01-05-basic "1 ..." | "explicit representation of dependency between two tasks": steps in the order written |
| 2 | Parallel Split | + | 01-05-basic "2 ..."; real `split` | "split into two or more concurrent branches": `parallel {} and {}` |
| 3 | Synchronization | + | 01-05-basic "3 ..."; real `split` | "passed to the subsequent branch when all input branches have been enabled": the end of `parallel` |
| 4 | Exclusive Choice | + | 01-05-basic "4 ..." | "precisely one of the outgoing branches": `if / else if / else`, `match` (all cases covered) |
| 5 | Simple Merge | + | 01-05-basic "4 ... 5 ..." | the step after the `if`, whichever branch was taken |
| 6 | Multi-Choice | + | 06-08-choice "6 ..." | one construct, a condition on each branch: `parallel a if x {} and b if y {}`; not the AND+XOR work-around |
| 7 | Structured Synchronizing Merge | + | 06-08-choice "7 ..." | "synchronize all active threads emanating from the corresponding Multi-Choice": the end of the same block |
| 8 | Multi-Merge | +/- | 06-08-choice "8 ..." | threads are preserved and may be in the merged branch together, but branches of a `parallel` cannot run into one: they become items of a loop with a `match` (the page on FLOWer: "highly structured nature does not enable it to provide general support"), or each calls the common workflow. Borderline |
| 9 | Structured Discriminator | + | 09-30-32-joins "9 ..."; real `discriminator` | `after 1 of a, b`; the block resets only when all have run to completion |
| 10 | Arbitrary Cycles | +/- | 10-21-22-38-cycles "10 ..." | "more than one entry and/or exit point": exits by `break` and `return`; entries only by a state of the program's own carried with `previous` and a `match` |
| 11 | Implicit Termination | + | 19-20-25-43-cancel "11 ..." | "multiple final nodes": branches that each end on their own; done when nothing is left |
| 12 | MI without Synchronization | + | 12-15-instances "12 ..." | loop in a branch of its own: same run, same data, the process goes on beside it (`spawn` alone would be partial: "distinct process instance") |
| 13 | MI, design-time knowledge | + | 12-15-instances "13 ..."; real `six` | `for ... parallel 6`, not replication nor a sequential loop |
| 14 | MI, run-time knowledge | + | 12-15-instances "14 ..." | number from a list, fixed as the loop begins |
| 15 | MI, no a priori knowledge | + | 12-15-instances "15 ..."; real `rig`, with a kill -9 in the middle | "at any time ... additional instances", then synchronized: `for ... and each signal` |
| 16 | Deferred Choice | + | 16-deferred; real | `race` of signals, times, questions; the others withdrawn. Note: taking a question in hand (`claim`) does not decide, only its answer does ("16 LIMIT") |
| 17 | Interleaved Parallel Routing | + | 17-40-interleaved "17 ..."; real `despatch` and `srv/real.leash interleaved` | partial order by `after`, never two at once by `lock`/`hold`; no limit on which tasks. The engine picks the order, not the person |
| 18 | Milestone | + | 18-milestone; real | "only enabled when ... in a specific state": `and enrol after open while close`. What is under way when the state ends is cut off too |
| 19 | Cancel Task | + | 19-20-25-43-cancel "19 ..." | `stop name`, begun or not; recorded as cancelled, no side effect. A sent call that acts is waited for |
| 20 | Cancel Case | + | 19-20-25-43-cancel "20 ..."; real `whole` | `leash cancel`, `POST /cancel`, `cancel w(id)`, `fail`: sub-workflows too; recorded cancelled or failed |
| 21 | Structured Loop | + | 10-21-22-38-cycles "21 ..." | "pre-test or post-test": `repeat until` is post-test; pre-test by a `break` first |
| 22 | Recursion | + | 10-21-22-38-cycles "22 ..." | `run` of itself with `depth:` (2 to 32) |
| 23 | Transient Trigger | + | 23-24-triggers "23 ..."; real `transient` | "lost if not acted on immediately": `wait for signal ... from now` |
| 24 | Persistent Trigger | +/- | 23-24-triggers "24 ..."; real `persistent` | identity is kept, each taken once; but "retained by the process until they can be acted on": let go of after 7 days ("24 LIMIT"), with no setting for it |
| 25 | Cancel Region | +/- | 25-region, x-region2, x-region3 | `stop a, b`, not connected; but "the process model must be changed": each task of the region has to be a named branch of one enclosing `parallel` |
| 26 | Cancel MI Task | + | 26-27-34-36 "26 ..." | `stop` of the branch that holds the loop, on a word or a clock; what is done stands |
| 27 | Complete MI Task | + | 26-27-34-36 "27 ..." | rest withdrawn, `next after tests` begins normally, at any time. After `stop` the results are none; kept when each item races a time or a note |
| 28 | Blocking Discriminator | +/- | 28-31-33-blocking "28 ..."; real `delegations` | "subsequent enablements ... blocked until reset": only as signals in a loop, or with a lock the program puts around the block. Borderline |
| 29 | Cancelling Discriminator | + | 09-30-32-joins "29 ..."; real `racing` | `race`; losers recorded cancelled |
| 30 | Structured Partial Join | + | 09-30-32-joins "30 ..." | `after 2 of a, b, c`: no ambiguity |
| 31 | Blocking Partial Join | +/- | 28-31-33-blocking "31 ..." | as 28 |
| 32 | Cancelling Partial Join | + | 09-30-32-joins "32 ..."; real `picture` | `first 2` over a list; `after 2 of ... { stop ... }` over branches |
| 33 | Generalized AND-Join | +/- | 28-31-33-blocking "33 ..."; real `cars` | "additional triggers ... retained for future firings": only if they are signals, with a wait for each in a loop; a branch ends once a block; 7 days |
| 34 | Static Partial Join for MI | + | 26-27-34-36 "34 ..."; real `six_once` | `once 7 { }` after the loop; the rest finish |
| 35 | Cancelling Partial Join for MI | + | 26-27-34-36 "35 ..."; real `six`, `srv/many.leash` | `first 400` |
| 36 | Dynamic Partial Join for MI | +/- | 36-dynamic | "partial if the creation of task instances cannot be disabled once the first has commenced": new ones begin even after the condition has held ("36 LIMIT") |
| 37 | Local Synchronizing Merge | + | 37-38-merge "37 ..." | `after a, b` over branches with `if`: not nested, known locally |
| 38 | General Synchronizing Merge | +/- | 37-38-merge "38 ...", x-38-back | (2) "not possible that any branch ... will be enabled" holds, but no cycle through the merge: `after` names only branches above; a loop has to stay inside one branch |
| 39 | Critical Section | + | 39-critical; real `interleaved` | `lock` and `hold`: a construct of its own, holds between branches of one run |
| 40 | Interleaved Routing | + | 17-40-interleaved "40 ..."; real `service` | once each, one at a time, any order; no limit on the block they are in |
| 41 | Thread Merge | + | 41-42-threads "41 ..." | "nominated number of threads" merged by the end of `for range(1, n) parallel n`, `first n`, `once n`. `once` fires for the first n only ("41 LIMIT") |
| 42 | Thread Split | + | 41-42-threads "42 ..." | `for n in range(1, 3) parallel 3 { several steps }` |
| 43 | Explicit Termination | + | 19-20-25-43-cancel "43 ..."; real `explicit` | `return` in any branch: rest withdrawn, run done |

Totals: 34 `+`, 9 `+/-` (8, 10, 24, 25, 28, 31, 33, 36, 38), 0 `-`.
