# Resource patterns 23 to 43, and the exceptions

`real/*.sh` are the tries on `leash serve` (run from this folder: `bash real/t23.sh`; `lib.sh`, `wl.py` are theirs). `neg/` holds what the compiler
refuses, `bugs/` what goes wrong. "Person" below: a question (`ask`) or a queue item in a person's hands; "agent": a `task`.

| Nr | Pattern | Rating | Shown by | What decides |
|---|---|---|---|---|
| 23 | Resource-Initiated Execution (Offered) | + | 23-courier "23 begun by one", real/t23, t60 | "simultaneously request allocation and commence": `begin` does both; off all other lists; 8 at once, one has it |
| 24 | System-Determined Work Queue Content | + | 24-orders "24 the urgent first", real/t24 | "impose a default ordering": `priority`, `due`, then age |
| 25 | Resource-Determined Work Queue Content | +/- | real/t24, t24b | "the extent of the ordering sequence is limited": four orders and workflow/run/queue/state; nothing of the item's own (`no order `cents``) |
| 26 | Selection Autonomy | + | 23-courier "26 and 42", real/t23 | "select the next from any of those currently in its queue" |
| 27 | Delegation | + | 27-detours "27", 27-queue, real/t27, t27q | "redirect an item allocated (not initiated) manually or automatically": `pass`, `pass to` |
| 28 | Escalation | + | 27-detours "28" x3, real/t28 | "in any state (offered, allocated or commenced)": `pass to ... after`, `access { pass: }`; a queue item only by hand |
| 29 | Deallocation | + | 27-detours "29", 27-queue, real/t27 | "remove (allocated or commenced) items and make them available": `release`. Not for what the program put to one name |
| 30 | Stateful Reallocation | + | 27-detours "30", real/t27, t27q, t28 | "without loss of state": `draft`, `note`, then `pass` |
| 31 | Stateless Reallocation | +/- | real/t27 (section 31) | "state information is not preserved": no such way; a kept draft can only be overwritten by an empty one |
| 32 | Suspension/Resumption | +/- | 27-detours "32" x2, real/t27, t27q | "any limitations on the work items that can be suspended": only a question that says `suspend up to`; no queue item; an agent's task with the whole run (`leash pause`) |
| 33 | Skip | + | 27-detours "33", real/t33 | "marking it as completed": `reject` of a `T?`; which may be skipped is the program's to say |
| 34 | Redo | + | 34-redo, 34-redo-deep, real/t34, t34b | "Any subsequent work items are also repeated": `fork --before X --instead` |
| 35 | Pre-Do | + | 35-predo, real/t35 | "execute a work item ahead of the current execution point": `early: yes` (context: data there at the beginning) |
| 36 | Commencement on Creation | +/- | 36-start "36", real/t38 | "simultaneous creation, allocation and commencement": an agent's yes; a person's is made and theirs, never begun |
| 37 | Commencement on Allocation | +/- | 36-start "37", real/t38 | "automatic commencement at the point of allocation": agent yes (`hold desk(one of ..)`); `next` gives a person an item not begun |
| 38 | Piled Execution | +/- | 38-pile x2, real/t38 | "completion of one results in automatic initiation of the next": agent yes (`for r in rooms.ready`); a person by a loop of the program's own, or `next` each time |
| 39 | Chained Execution | +/- | 36-start "39", real/t33 | "automatically trigger the execution of subsequent work items": agent yes; a person's next is put to them (`person:`), not begun, and no mode of theirs |
| 40 | Configurable Unallocated Visibility | + | real/t40, t40n | "configure the extent to which knowledge of unallocated items is accessible": `offered:` |
| 41 | Configurable Allocated Visibility | + | real/t40, t40n, t27q | the same: `taken:` (own role too), `seen by` |
| 42 | Simultaneous Execution | + | 23-courier "26 and 42", real/t27q | "more than one work item simultaneously" |
| 43 | Additional Resources | +/- | 40-visible "43", 43/ x2, real/t43 | "limitations on the situations in which multiple resources can be utilized": `share` only with one of the same role; no material; an agent has `new_task` + `delegates` |

13 +, 8 +/-, 0 -.

## Exceptions

| | Rating | Shown by | What decides |
|---|---|---|---|
| Type: work item failure | + | 50-types 1 | `on fail` by kind, `reject` with a reason |
| Type: deadline expiry | + | 50-types 2, 51-items, real/t28 | `timeout`, `within`, `due .. else emit` |
| Type: resource unavailability | +/- | 50-types 3, 4; 50b/ | agent `unavailable` + `escalate to`, `ask r([])` fails; a role nobody has waits for ever unsaid, absence is the program's own filter |
| Type: external trigger | + | 50-types 5, real/t33, t52 | `wait for signal` beside the work, `on signal` |
| Type: constraint violation | + | 50-types 6, real/t50 | `wait until` in a branch `while work`, `stop` |
| OCO | + | 51-items | `timeout .. then notify`; a branch that hears a signal |
| ORO | + | 51-items | `pass to manager after` |
| OFF | + | 51-items, real/t28, t33 | `timeout .. then abort`; `race` + `fail` |
| OFC | + | 51-items | `race { ask } or { wait  yield }` |
| ACA | + | 51-items | as OCO |
| ARA | + | 51-items | `pass to clerk("bo") after`; by hand `access { pass: }` |
| ARO | + | 51-items | `pass to manager after`, `release after` |
| AFF | + | 51-items | as OFF |
| AFC | + | 51-items | as OFC |
| SCE | + | 51-items | as OCO |
| SRS | +/- | 51-items x2 | agents, calls: `within` + `retry`; a person's question: a loop of the program's own |
| SRA | + | 51-items x2, real/t28 | `pass to`; `escalate to` |
| SRO | + | 51-items, real/t28 | `release after` |
| SFF | + | 51-items, real/t28, t33 | as OFF |
| SFC | + | 51-items | as OFC |
| CWC | + | 52-case 1 | `isolated as` |
| RCC | + | 52-case 2, 3 | `stop a, b`; a failure, `return`, `cancel` |
| RAC | + | 52-case 4, real/t52 | `cancel every order` |
| NIL | + | 53-recovery | `skip` |
| RBK | +/- | 53-recovery, real/t34 | to a named point: only a person, `fork --before --instead`; a program by a loop round a workflow with `undo` |
| COM | + | 53-recovery x2 | `undo { run .. }`; with people, after `skip` |

23 +, 3 +/-, 0 -. A queue item that a person holds cannot be failed or closed by a run (neg/queue-close-held.leash): the A.. and S.. rows are about
questions, tasks and calls, the steps of a case.
