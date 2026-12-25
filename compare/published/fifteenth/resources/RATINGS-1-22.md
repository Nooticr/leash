# Resource patterns 1 to 22, rated for Leash 2.8.0 (9acb54b92)

Each line: number, name, rating, file (and test) that shows it, the words of the criterion that decide.
`try*.py` are the clients of `leash serve` (`python3 tryNN.py`); `bug-*.leash` show what is wrong, their tests pass on the wrong behaviour.

1 Direct Distribution: + | 01-direct.leash "only fred" | "integrated organisational model" (`people: staff`) and "allocated to a specific resource identified in the organisational model": a name that is nobody's, or of another role, is a compile error
2 Role-Based Distribution: + | 02-role.leash, all four | "directly supports roles"; put to all who have the role. "one or more roles": an `ask` takes one role; several need a `race` of asks or a queue `for a, b`
3 Deferred Distribution: + | 03-deferred.leash, all five | "derived from a data field", "Direct, group or role-based": a name, a list of names or the asked role itself, read at run time; the role after `ask` is fixed
4 Authorization: +/- | 04-authorization.leash, try04.py | "Authorisation is incorporated in the work distribution mechanisms": who may execute an item is the role written in its `ask` (or the `for` of its queue). `access` is a separate frame, but for starting, watching, stopping, pausing, passing on, seeing offers and allocations, not for executing
5 Separation of Duties: + | 05-separation.leash, all three; try18.py | "specified in the process model in terms of relationships between tasks": `ask cashier(not work(prepared).who)`. Broken by `early: yes` (bug-early-not.leash)
6 Case Handling: + | 06-case-handling.leash, both; try18.py | "specified at process level rather than for individual task definitions": `person: adviser(name)`. Not inherited by a workflow run inside (bug-person-nested.leash)
7 Retain Familiar: + | 07-retain-familiar.leash, both | "the same as that to which a preceding work item was allocated": `ask referee(work(score).who)`
8 Capability-Based Distribution: + | 08-capability.leash, all four | capabilities are typed fields of the staff file, the requirement is a `filter` in the workflow, `max_by` gives the best
9 History-Based Distribution: + | 09-history.leash, all three | "facilities for utilising previous execution history": `worked(team)`. No success/failure, no time window, people only
10 Organisational Distribution: +/- | 10-organisation.leash, both; 10b-dangling.leash | "partial support for an organisational model": the engine knows names and roles; `under`, `unit` are texts the program looks up itself, a boss who is nobody is not noticed by the compiler
11 Automatic Execution: + | 11-automatic.leash, both | "tasks that can execute without ... a resource": `call`, `say`, `schedule`
12 Distribution by Offer, single: + | 12-offer-single.leash; try12.py | "advertise a work item to a specific resource ... not obliged to commit": on her list as offered, may lie, be passed on, `pass to ... after` finds another. An explicit no fails the step
13 Distribution by Offer, multiple: + | 13-offer-many.leash; try13.py | "advertise a work item to several resources simultaneously"; gone from the others' lists once taken
14 Distribution by Allocation, single: + | 14-allocate-single.leash, both | "directly allocating a work item to a single resource": theirs alone and counted as theirs; the same construct as 12, listed as offered until taken in hand
15 Random Allocation: + | 15-random.leash; run `draws`; try16.py | "picked at random from those that satisfy the selection criteria": `random(staff.filter(...).map(...))`
16 Round Robin Allocation: + | 16-round-robin.leash; try16.py | "chosen on a cyclic basis": `in_turn(...)`; 12 runs at once: 4, 4, 4
17 Shortest Queue: + | 17-shortest-queue.leash, both; try16.py | "allocated to the resource with the shortest work queue": `least_busy(...)`; 9 runs at once even the queues out
18 Early Distribution: + | 18-early.leash; try18.py, tryearly.py | "commit to executing potential work items ahead of the time": `early: yes` and `claim`. Only top-level steps that show inputs; may also be done, not only promised, early; the list does not say it is early
19 Distribution on Enablement: + | 19-on-enablement.leash, both; try19.py | "available ... at the time that they are enabled": 0.04 s
20 Late Distribution: + | 20-late.leash, both; try20.py | "after the time at which they are enabled": `hold bench(one of ...) within 5d -> who { ask mechanic(who) }`, on nobody's list until one has room
21 Resource-Initiated Allocation: + | 21-22-commit-begin.leash; try21.py | "commit to executing an offered work item ... not obliged to commence": `claim`
22 Resource-Initiated Execution, allocated: + | 21-22-commit-begin.leash; try21.py | "commence execution of a work item allocated to them at a time of their own choosing": `begin`

Totals: 20 `+`, 2 `+/-`, 0 `-`.
