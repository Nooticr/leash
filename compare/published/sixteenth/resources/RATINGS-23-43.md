Resource patterns 23 to 43. "server" = tried with `leash serve` and requests (the .py script, its answers in the .out beside it).

23 Resource-Initiated Execution (offered): `+`. 23-courier.leash "23: ..."; server t23. "simultaneously request allocation and commence": `begin` does both in one act, and the others are refused.
24 System-Determined Work Queue Content: `+`. 23-courier.leash; server t23. "impose a default ordering": late, then `priority`, then `due`, then oldest, as the program declares.
25 Resource-Determined Work Queue Content: `+`. server t23. "a filtering and/or an ordering": `sort=` by age, due or any field shown, `where=`. (One key at a time; a transient view, nothing is kept.)
26 Selection Autonomy: `+`. server t23 (the last of the list is begun first). "select the next ... from any".
27 Delegation: `+`. 27-detour.leash "27: ..."; server t27. "redirect ... (but not initiated) ... manually or automatically": `pass`, `pass to ... after`. One item at a time.
28 Escalation: `+`. 27-detour.leash, five tests "28: ..."; server te4. "in any state": offered, taken, begun; by time (`pass to`, `else`) and by hand (`access { pass: [holder, cfo] }`).
29 Deallocation: `+`. 27-detour.leash "29: ..."; server t27. "(allocated or commenced)": `release` works on both.
30 Stateful Reallocation: `+`. 27-detour.leash "30: ..."; server t27 (bo finds ana's draft). "without loss of state".
31 Stateless Reallocation: `+`. 27-detour.leash "31: ..."; server t27 (`draft: null` after `fresh`). "state information is not preserved". Only the server shows it: no test line reads a draft.
32 Suspension/Resumption: `+`. 27-detour.leash "32: ..." (two); server t27. "remains allocated to them ... at a later time of their choosing". No kind of question or queue item is shut out (a clock needs `suspend up to` or `access { suspend: [boss] }`; server x/susp.py). An agent's task has no such state: only its whole run can be paused, but an agent does not lay work aside of its own will.
33 Skip: `+`. 27-detour.leash "33: ..."; server t27. "marking it as completed": a no to a `T?` is `ask.done`, declined, and the next item comes. The program says which may be skipped (its type); an `Approval` never.
34 Redo: `+`. 34-case.leash "34: ..."; x/redo.leash (in a loop, in a nested workflow); server t34. "Any subsequent work items are also repeated": `fork --before X --instead`, by the inspector. Of a case that has ended: a new run.
35 Pre-Do: `+`. 34-case.leash "35: ..." (two; the second fails without `early`); server t34. "ahead of the current execution point". Only where the program says `early: yes`, not in an `if`, a loop or a branch.
36 Commencement on Creation: `+`. 34-case.leash "36: ..."; server t34 (in hands of morse, begun, as it is listed). "simultaneous creation, allocation and commencement".
37 Commencement on Allocation: `+`. 34-case.leash "37: ..."; server (claim, then `begun` is set). "automatic commencement ... at the point of allocation": `begin at once`.
38 Piled Execution: `+`. server t38, t38b, t38c. "completion of one ... automatic initiation of the next": `then: alike`. "Only one resource ... at any time" holds for a queue `at most 1 taken` (server t38c), not for questions (two people piled at once).
39 Chained Execution: `+`. server t34. "automatically trigger ... subsequent work items in a case": `then: case`, or `person:` with `begin at once`.
40 Configurable Unallocated Work Item Visibility: `+`. 40-site.leash; server t40, t38. "configure the extent": `access offered`, `watch`, `queue ... seen by`. By role, per workflow or queue; no name.
41 Configurable Allocated Work Item Visibility: `+`. the same; `access taken`: to nobody, to the same role, to another.
42 Simultaneous Execution: `+`. 23-courier.leash "42: ...", 38-hotel.leash "42: ..."; server t23. "more than one work item simultaneously".
43 Additional Resources: `+`. 38-hotel.leash "43: ..." (`share`), 43-furnace.leash (an agent calls a workflow in the middle of its task); server t38, t38b. "may request allocation of additional resources during execution". A person can ask for people (one, or a role) only, not for material; the authors count the same in Oracle BPEL.

Exceptions. Tests: e1-types, e2-workitem, e3-case, e5-queue; server: te4, tb1.

Types
Work Item Failure: `+`. e1 "failure: ..." (two), e2 (agent). A person's no with a reason (`T?`, or `run { on fail { skip } }` around it); `on fail` for tasks and calls.
Deadline Expiry: `+`. e1 "deadline". `timeout`, `else`, `pass to`, `release after`, `within`.
Resource Unavailability: `+/-`. e1 "unavailable: ..." (two). Direct for services (`on fail unavailable`) and when nobody can be asked as the question is put; one who falls ill with it in hand is only by a signal, a race and a second `ask` of the program's own.
External Trigger: `+`. e1 "trigger". `wait for signal` and `stop`, `race`.
Constraint Violation: `+`. e1 "constraint: ..." (two). `wait until <condition>` beside the work and `stop`; `ensure`.

The work item (questions to people; e2, a test of each name)
OCO `+` `timeout ... then notify`. ORO `+` `pass to manager after`. OFF `+` `race { ask } or { wait  fail }`. OFC `+` `race`, with a value.
ACA `+`. ARA `+` `pass to clerk("bo") after`. ARO `+` `release after`. AFF `+`. AFC `+` (`work(x).who` says in whose hands it was).
SCE `+`. SRS `+/-` for an agent `retry`; for a person a loop of the program's own. SRA `+`. SRO `+`. SFF `+`. SFC `+`.
An item of a queue in a person's hands is out of the program's reach for all of these but OCO/ACA/SCE: e5-queue.leash.
`timeout ... then abort` inside a workflow gone on without leaves the question open: b1-dead-question.leash (a bug), hence the `race` in OFF, AFF, SFF.

The case (e3)
CWC `+` `isolated`, `skip`. RCC `+` `abort`, `return`; a selection: `stop a, b`. RAC `+` `cancel every` (server te4).

The recovery (e3)
NIL `+`. RBK `+/-` "reversing the preceding process execution events recorded in the execution log": notes and answers stay as they were; back to a point is a person's `fork --instead`, or a nested workflow with `undo`s written by hand. COM `+` `undo`.
