# Resource patterns 23 to 43, and the exceptions

`srv`, `srv2`, `srv3`, `srv5` are programs served on 127.0.0.1 and driven with requests of mine (`h.sh` holds the helpers); the rest is `leash test`.

An item in Leash is offered (an open question, a ready item of a queue), in hand (`claim`, `take`), or done. For people there is no state between
"allocated" and "started". An agent's `task` is started as it is created.

| # | Pattern | Rating | Shown by | Words of the criterion that decide |
|---|---|---|---|---|
| 23 | Resource-Initiated Execution, Offered | + | 23-26-offered.leash, test 1; srv: eight claims at once, one had it | "simultaneously request allocation and commence execution on work item(s) offered to them": `claim`, `take` |
| 24 | System-Determined Queue Content | +/- | 24-33-queue.leash "24"; srv: worklist of five items with other priorities and dates | "default ordering of the work items in a resource's work queue": what a run takes, yes; a person's worklist comes in the order things were put there, `priority` and `due` or not; a question has neither |
| 25 | Resource-Determined Queue Content | +/- | srv: `GET /worklist` with `sort`, `state`, `priority`, `queue`, `limit`: all ignored; `leash carried srv fixes taken` | "supported by not reordering": one queue at a time, by state; nothing on the worklist |
| 26 | Selection Autonomy | + | 23-26-offered.leash, test 1 | "select the next work item … from any of those currently in its work queue" |
| 27 | Delegation | + | 27-33-hands.leash "27" | "redirect a work item allocated to them (but not initiated) … manually": `pass`, one item at a time |
| 28 | Escalation | +/- | 27-33-hands.leash, three tests "28"; srv5; srv2 | "Only work items in certain states": `else cfo after 1d` adds a role, the first keeps the offer; an item in hand stays there until somebody releases it. To take it away by itself is a `race` of the program's own |
| 29 | Deallocation | + | 27-33-hands.leash "29"; 24-33-queue.leash "29 and 31" | "remove (allocated or commenced) items … and make them available": `release`. Not for a question put to one named person |
| 30 | Stateful Reallocation | +/- | 27-33-hands.leash "30"; srv | "without loss of state (i.e. values of current state variables)": the notes go along, words only; half an answer cannot be kept |
| 31 | Stateless Reallocation | + | 27-33-hands.leash "27", "30"; exc/2-item.leash "SRA" | "state information is not preserved (and the work item must be recommenced)": `pass`, `escalate to` |
| 32 | Suspension/Resumption | +/- | srv3: pause of a run with a question in hand | "by suspending execution of the entire case"; and by a role that may stop the run, not by who has the item; the deadline runs on |
| 33 | Skip | + | 27-33-hands.leash "33", 24-33-queue.leash "33" | "by marking it as completed": a `T?` declined, an item closed. Where the type has no `?`, declining fails the run |
| 34 | Redo | +/- | 34-35-order.leash "34"; srv3: fork | "repeat … a work item that has already been completed. Any subsequent work items are also repeated": yes, but in a second run beside the first, and by a role that may start the workflow |
| 35 | Pre-Do | - | 34-35-order.leash "35"; srv3: `nothing is waiting under 1.3. Waiting now: 1.1` | "ahead of the current execution point": no work item can be. Only a signal sent early is heard by a later `wait for signal` |
| 36 | Commencement on Creation | + | 36-39-begin.leash "36" | "simultaneous creation, allocation and commencement": an agent's task. A question to a person cannot be created in hand |
| 37 | Commencement on Allocation | + | 36-39-begin.leash "37" (two) | "automatic commencement … at the point of allocation": `hold engine(one of teams)`; for people `claim` is both |
| 38 | Piled Execution | +/- | 36-39-begin.leash "38"; srv2: maid | "completion of one work item results in automatic initiation of the next": by a loop of the program's own over a queue; nothing for questions of many runs |
| 39 | Chained Execution | + | 36-39-begin.leash "39" | "automatically trigger the execution of subsequent work items": agents begin at once; a person is offered the next |
| 40 | Visibility, unallocated | +/- | srv3: chief, guard, visitor, inspector; srv | "limited ability": `watch` per workflow and role; one switch for 40 and 41; none for a queue, whose items any role reads |
| 41 | Visibility, allocated | +/- | the same, after a `claim` | the same |
| 42 | Simultaneous Execution | + | 23-26-offered.leash "42"; srv: two items taken by ana | "execute more than one work item simultaneously" |
| 43 | Additional Resources | +/- | 43-additional.leash, three tests | "limitations on the situations": an agent asks in the middle of its task; a person only where the program loops for it |

23 to 43: 10 `+`, 10 `+/-`, 1 `-`.

# Exceptions

Tests in `exc/1-types.leash`, `exc/2-item.leash`, `exc/3-case-recovery.leash`, by the names below.

| Type | Rating | Shown by | Why |
|---|---|---|---|
| Work item failure | + | "1:" (two) | `on fail` by kind; `run … { on fail { skip } }` for a person's no |
| Deadline expiry | + | "2:" (four) | `timeout`, `within`, `due`; to begin and to end: `hand … within … done within` |
| Resource unavailability | +/- | "3:" (three) | tool, agent, lock: yes. That no person bears the name or the role is not noticed |
| External trigger | + | "4:" | `wait for signal` in a `race` |
| Constraint violation | +/- | "5:" (two) | `ensure` at a point; while work goes on, a watching branch of the program's own, over queues and notes only |

| Work item | Rating | Shown by | Why |
|---|---|---|---|
| OCO continue-offer | + | "OCO" | |
| ORO reoffer | +/- | "ORO"; srv5 | a role is added, the offer is not withdrawn |
| OFF force-fail-o | + | "OFF" | |
| OFC force-complete-o | + | "OFC" | `race`, the way the compiler names |
| ACA continue-allocation | + | "ACA" | |
| ARA reallocate | +/- | 27-33-hands.leash "27", "28" | by hand only |
| ARO reoffer-a | +/- | "ARO"; bugs/holder.leash | by hand (`release`), or a second question, the program not knowing who had the first |
| AFF force-fail-a | + | "AFF" | |
| AFC force-complete-a | + | "AFC" | |
| SCE continue-execution | + | "SCE" | |
| SRS restart | + | "SRS" | `retry` |
| SRA reallocate-s | + | "SRA" | `escalate to` |
| SRO reoffer-s | + | "SRO, SFC" | `ask role { provide }` |
| SFF force-fail | + | "SFF" | |
| SFC force-complete | + | "SFC" | `race`, `work(x).so_far`; `skip` |

| Case, recovery | Rating | Shown by | Why |
|---|---|---|---|
| CWC continue with case | + | "CWC, NIL" | `isolated`, `skip` |
| RCC remove current case | + | "RCC" (two) | `stop a, b`; `abort`; cancel |
| RAC remove all cases | +/- | "RAC"; bugs/worklist: `POST /runs/cancel` | all of a workflow from outside only; a program cancels those it can name, of a `one per` workflow |
| NIL no action | + | "CWC, NIL" | |
| RBK rollback | +/- | "RBK" | no point to go back to: a part of its own that fails, plays its `undo`, and is begun again |
| COM compensate | + | "COM" | `undo` |

Types 3 `+`, 2 `+/-`. Work item 12 `+`, 3 `+/-`. Case 2 `+`, 1 `+/-`. Recovery 2 `+`, 1 `+/-`. In all 19 `+`, 7 `+/-`, 0 `-`.
