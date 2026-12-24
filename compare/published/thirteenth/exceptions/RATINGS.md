# Resource patterns 23-43 and exceptions

What a "work item" is here: (a) a question to a role (`ask`), offered to everyone of the role until one answers, never allocated nor "begun";
(b) an item of a `queue`, taken (allocated and begun in one step) by a run; (c) an agent's `task`, made, given and begun in one step.
A person is a name given with an answer; no question or item is ever tied to one person.
"real" = tried on `leash serve` with my own requests, not only in `leash test`.

| No | Pattern | Rating | File, test | The words of the criterion that decide |
|---|---|---|---|---|
| 23 | Resource-Initiated Execution, Offered | +/- | 23-courier `23: ...` (2); real: three drivers at once, one got it | "simultaneously request allocation and commence execution on work item(s) offered": yes for a queue item (`for d in q.ready limit 1`), not for a question: nobody can say "I am on it", two people work on it and the second answer is refused (real) |
| 24 | System-Determined Queue Content | + | 23-courier `24: ...` | "impose a default ordering": urgent, then first due, then oldest |
| 25 | Resource-Determined Queue Content | +/- | real (26, 29); probe/q_filter, q_sort, ready_where | "filtering ... supported but not reordering": lists filter by state only; no order or other filter of one's own, unknown parameters are ignored |
| 26 | Selection Autonomy | + | 26-gardener; real: the second of three prunings answered first | "select the next work item ... from any": any open question, in any order. Not in a queue: a run gets the top one (probe/q_take_key) |
| 27 | Delegation | +/- | 27-delegate `27: ...` (2), `assign ...` | "redirect a work item allocated to them (but not initiated) to another resource": `hand` between queues of agents. A question cannot be passed on (no such route; `ask` names a fixed role) and `assign` binds nobody |
| 28 | Escalation | +/- | 28-escalate (5); real: `else cfo after 1m` | "Only work items in certain states": an open question gets a second role (the first keeps it), a failed or late task goes to another agent; a taken item goes back to everyone only by hand (`release`), and an open question cannot be moved by hand at all |
| 29 | Deallocation | + | 29-support `29/31`; real: `release` of a taken item | "remove (allocated or commenced) items ... and make them available": `release`, `defer`, or the end of the run |
| 30 | Stateful Reallocation | +/- | 30-reallocate `30: ...` (2) | "without loss of state": only what the program puts on the item (`mark ... stage/next/evidence`) and only when put back for anyone; `hand` to a named queue loses even that |
| 31 | Stateless Reallocation | + | 30-reallocate `31`; 28-escalate `under way` | "reallocate ... although state information is not preserved": `hand`, `escalate to` |
| 32 | Suspension/Resumption | +/- | real (29): pause, another cannot take it, resume | "by suspending execution of the entire case": `leash pause` holds a run, not one item |
| 33 | Skip | + | 33-skip `33`, `33b` | "skip ... by marking it as completed": a `T?` question may be declined and the case goes on; a question not written so fails the run |
| 34 | Redo | + | 33-skip `34`; real, on a run still open, asked by the inspector | "repeat ... a work item that has already been completed", "subsequent work items are also repeated": `fork before`. It is a new run; the old one stays open |
| 35 | Pre-Do | +/- | 35-predo a, b, c; real | "ahead of the current execution point": not for a question (`nothing is waiting under 1.3. Waiting now: 1.1`); only where the program waits for a signal, which may be said before the case comes to it. The weakest of the +/- |
| 36 | Commencement on Creation | + | 38-rooms `36/39` | "simultaneous creation, allocation and commencement": a task of an agent. For people the state "begun" does not exist |
| 37 | Commencement on Allocation | + | 38-rooms `37/38`; real: `on ready` | "automatic commencement ... at the point of allocation" |
| 38 | Piled Execution | + | 38-rooms `37/38`; real: a room added during the first began a run right after | "completion of one work item results in automatic initiation of the next", across cases |
| 39 | Chained Execution | + | 38-rooms `36/39` | "automatically trigger ... subsequent work items ... once the preceding work item is finished" |
| 40 | Unallocated Item Visibility | +/- | 40-visible; real | "limited ability": by role and for a whole workflow (`watch`); a queue has no such setting, every role sees all of it |
| 41 | Allocated Item Visibility | +/- | 40-visible; real | the same: taken items of a queue are shown to every role |
| 42 | Simultaneous Execution | + | 26-gardener, 38-rooms `42: ...` (2) | "more than one work item simultaneously" |
| 43 | Additional Resources | +/- | 43-furnace (3) | "may request allocation of additional resources during execution": an agent may (a workflow as a tool, `new_task`); a person only where the program foresaw it |

| Exception | Rating | File, test | Why |
|---|---|---|---|
| Work Item Failure | + | 50 `failure` | `on fail` |
| Deadline Expiry | + | 50 `deadline` (2) | `timeout`, `within`, `race ... wait` |
| Resource Unavailability | +/- | 50 `unavailable` (3) | services and agents by kind of failure; for people only by time passing: a role with nobody in it is not known |
| External Trigger | + | 50 `trigger` | `race ... wait for signal`, `cancel` |
| Constraint Violation | +/- | 50 `constraint` | checked where a step says it or at a tool call; nothing watches an invariant while work is under way |
| OCO | + | 51 `OCO` | `timeout ... then notify` |
| ORO | +/- | 51 `ORO` (2) | `else` adds a role, does not withdraw; withdrawn and asked again only by the program's `race` + second `ask` |
| OFF | + | 51 `OFF` | `timeout ... then abort` |
| OFC | + | 51 `OFC` | `race` with a value |
| ACA | + | 52 `ACA` | `hand ... within`: stays, made urgent (see the report: slow, tells nobody) |
| ARA, ARO | +/- each | 52 `ARA`, `ARO` | by a workflow of the queue's owner, item by item |
| AFF, AFC | +/- each | 52 `AFF`, `AFC` | the same, with `close blocked/done`; the case that gave the work is not told |
| SCE | + | 53 `SCE` (2) | `on event ... { notify }` |
| SRS | + | 53 `SRS` | `retry` |
| SRA | + | 53 `SRA` | `escalate to` |
| SRO | + | 53 `SRO` (2) | `ask ... { provide }`; an item of a failed run is ready again |
| SFF | + | 53 `SFF` (2) | `abort`, `fail` in a race, `cancel` |
| SFC | + | 53 `SFC` | `race`, `skip` |
| CWC | + | 54 `CWC` | `isolated as`, `skip` |
| RCC | + | 54 `RCC` | `abort`, `cancel` |
| RAC | +/- | 54 `RAC`; real, three cases | each case must listen for a signal; no "cancel every run of this workflow" |
| NIL | + | 54 `CWC` | `skip` |
| RBK | +/- | 54 `RBK`, 55 | `fork` by hand, never from the program; notes and queue are not taken back |
| COM | + | 54 `COM` | `undo` |

Resource: 11 +, 10 +/-, 0 -. Exceptions: 17 +, 9 +/-, 0 -.
