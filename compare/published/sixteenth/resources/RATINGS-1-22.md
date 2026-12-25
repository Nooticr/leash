# Resource patterns 1 to 22 (leash 2.8.0, f31fb0d06)

"real" = also tried on `leash serve` with several people (serve/, load/, duty/, auto/; t1.py to t11.py).

| # | Pattern | Rating | Shown by | Words of the criterion that decide |
|---|---|---|---|---|
| 1 | Direct Distribution | + | 01-direct.leash "only Fred"; real t1.py | "integrated organisational model" (`people: staff`), "allocated to a specific resource identified in the organisational model" (`ask mechanic("fred")`; an unknown name is refused by the compiler) |
| 2 | Role-Based Distribution | + | 02-role.leash, both; real t1.py | "organisational model that directly supports roles"; a person who is not of the role by the list is refused |
| 3 | Deferred Distribution | + | 03-deferred.leash, 03-deferred-role.leash | "derived from a data field", "direct, group or role-based". The role in the head of `ask` is fixed: a role name held by data goes only over a role that everybody has, and a filter |
| 4 | Authorization | +/- | 04-authorization.leash; real t2.py; tries/04a, 04b | "Authorisation is incorporated in the work distribution mechanisms": who may do an item is said in the `ask` that routes it, and `access` has no line for it. `access` does hold apart: pass, release, suspend, cancel, see offered/taken; by role and workflow, not by task |
| 5 | Separation of Duties | + | 05-separation.leash, all three; real t10.py | "specified in the process model in terms of relationships between tasks" (`not work(prepared).who`) |
| 6 | Case Handling | + | 06-case.leash, all three; real t5.py | "Allocations are specified at process level" (`person: advisor(mine)`) |
| 7 | Retain Familiar | + | 07-retain.leash, both | "the same as that to which a preceding work item was allocated" (`referee(work(score).who)`) |
| 8 | Capability-Based Distribution | + | 08-capability.leash "those who can, and then the best of them" | capabilities typed in the staff file, requirement written at the step, only those who fit are offered it |
| 9 | History-Based Distribution | +/- | 09-history.leash; real t4.py | "The required allocation criteria can be specified": how often, yes (`worked`). Not success (a declined question counts as done), no period, `last` and `minutes` not by step, people only. The page's two examples need notes of the program's own |
| 10 | Organisational Distribution | + | 10-organisation.leash, all three | "relationships between workflow users" (`under`), "used as the basis of work item offering" (`above`, `under(name)`) |
| 11 | Automatic Execution | + | 11-automatic.leash; real auto/ (`schedule at start`) | "tasks that can execute without requiring their work items to be allocated to a resource" |
| 12 | Offer, single resource | + | 12-offer-one.leash, all four; tries/12a on the CLI worklist | "advertise a work item to a specific resource" (state offered, `claimed: null`), "not obliged to commit" (release, pass, ignore + `pass to ... after`) |
| 13 | Offer, multiple resources | + | 13-offer-many.leash; real t2.py, t7.py | "advertise a work item to several resources simultaneously"; one claim of 16 at once is taken |
| 14 | Allocation, single resource | + | 14-allocate.leash; tries/14b | "directly allocating a work item to a single resource" (`ask x(name)` with `begin at once`) |
| 15 | Random Allocation | + | 15-random.leash; real t3.py (80 runs: 25/19/21/15) | "picked at random from those that satisfy the selection criteria" (`random(list)`) |
| 16 | Round Robin | + | 16-round-robin.leash; real t3.py (20 at once: 5 each) | "chosen on a cyclic basis from the group" (`in_turn(list)`) |
| 17 | Shortest Queue | + | 17-shortest-queue.leash; real t3.py, t11.py | "allocated to the resource with the shortest work queue" (`least_busy(list)`), right with 20 at once |
| 18 | Early Distribution | + | 18-early.leash, all three; real t5.py, t6.py | "commit to executing potential work items ahead of the time that [they] become available" (`early: yes`, claim) |
| 19 | Distribution on Enablement | + | 19-enablement.leash, both; real t1.py | "become available at the time that they are enabled" |
| 20 | Late Distribution | + | 20-late.leash, all four; real t5.py | "after the time at which they are enabled", "knowledge of their existence can be delayed" (`hold bench(one of team)` around the `ask`) |
| 21 | Resource-Initiated Allocation | + | 21-22-pull.leash "21: ..."; real t2.py, t7.py | "commit to executing an offered work item ... not obliged to commence" (claim), without holding up the case |
| 22 | Resource-Initiated Execution, allocated | + | 21-22-pull.leash "22: ..."; real t1.py, t2.py | "commence execution of a work item allocated to them at a time of their own choosing" (begin) |

Totals: 20 `+`, 2 `+/-`, 0 `-`.
