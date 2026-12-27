# Ratings (Leash 2.8.0, 6361ee583)

Written item by item, in the order given. Programs and tests are in this folder; `tries/` holds what the compiler refused and the real runs.

## Patterns of the Workflow Patterns Initiative

**Data 6, Folder Data: `+`** - `06-folder-data.leash`, tests "two cases of one folder draw on the same reserves; a third, of another folder, does not" and
"a case bound to two folders, and a folder that two cases write (m-n)"; for real with `leash serve` (two cases open at once on `sales` and `fair`: the first approved drew 700, the second was refused with 300 left; `tries/run06`).
Deciding words: "Direct tool support for data elements at case level ... binding of folder data elements to cases on an m-n basis". `memory folder: Folder by id` is a declared, typed, durable record
of each folder; a case nominates its folders by an input, and `lock purse(id) guards folder` makes the compiler refuse any read or write outside a `hold`, shared or alone (concurrency, read-only or read-write).
Reservation: the binding itself is not declared. Each step names the key (`folder(bound.home)`), a nested workflow must be handed it or find it in `notes ... per run`, and nothing keeps a case from naming another folder
(`tries/06a.leash`, `06b.leash`: no `notes ... by`, no `reads:` on a workflow). I judge that a matter of writing, since the page asks for a construct for the data and the m-n access, not for the access to be sealed.

**Data 29, Data Transfer - Copy In/Copy Out: `+/-`** - `29-copy-in-copy-out.leash`, tests "the copy is read as the task commences, and written back once, after the attempt that is accepted",
"a task that is never accepted leaves the source as it was", "from outside: the program copies in, and copies back when the person is done"; for real against a stand-in model that took 2 s (`tries/run29`):
the copy is isolated from a change made meanwhile, and the copy back is then refused ("another run ... wrote `statement` for `w-1` ... Nothing was written") and the run fails.
There is a construct: a task's `reads: [statement(id)]` ... `remembers: statement(id) { ... }`, copied in at commencement, copied back at completion only when accepted.
Deciding words: "partial support if there is any limitation on the data source that can be accessed ... or if this approach to data transfer can only be used in specific situations". The source may only be a `memory` or a `session`
(`tries/29c.leash`: a tool of an outside database is refused, "no memory or session of that name"), a set of records found by a condition cannot be copied back (`29b.leash`), and only an agent's `task` has it, not a person's `ask` (`29d.leash`)
nor a nested workflow (`29e.leash`). For all of these the copy in and the copy out are steps of the program's own (`call get` ... `call put`).

**Resource 30, Stateful Reallocation: `+`** - `30-stateful-reallocation.leash`, tests "suspended while at work, passed on to a junior of another role: only the new holder ends it", "one who may not do it is not given it",
"an item of a queue goes the same way", "and the task of an agent"; for real with `leash serve` and two people (`tries/run30`): after `begin`, `draft`, `note`, `suspend`, `pass` the item is off the senior partner's worklist and on the junior's with the draft,
the note and whose they are; the partner's late answer is refused.
Deciding words: "able to reallocate a work item on which it commenced execution to another resource without loss of state". Holds for begun and for suspended questions, for items of a queue and (`handoffs`) for an agent's task, whose conversation goes on.
Who may pass and to whom is held (`access { pass: }`, `not`). No "limitations on the type of work items" found.

**Exception type, Resource Unavailability: `+`** - `31-resource-unavailability/main.leash` (with `staff.json`), tests "(1) nobody meets the criteria: the case hears of it and goes another way", "(1) somebody meets them: no exception",
"(2) taken and let lie: it is anybody's of the role again, and then the manager's", "(2) reported ill with the work in hand: it goes to whoever stands in, draft and all", "(0) the registry is down for good: tried again, then a person gives the data";
`tries/31c.leash` (unheard, the run fails with "nobody can answer it" and `on error` hears it); for real with `leash serve` and `POST /worklist/away` (`tries/run31`).
Deciding words, each detected by the engine and handled by a line of the program: "at distribution time, no resource can be found which meets the specified distribution criteria" (`people:` + the step fails, `try ... on fail { ... }`);
"at some time after allocation, the resource is no longer able to undertake or complete the work item" (`release after`, `pass to ... after`, `away ... cover`); "data resources ... not available ... at initiation" (`on fail unavailable { retry wait ... skip }`).
Limits seen: without `people:` nobody is known, so (1) is not detected and the question waits; one put to the only person of a role who is away, with no `else ... after`, waits too (`31c.leash`).

**Recovery action, Rollback (RBK): `+/-`** - `32-rollback.leash`, tests "from within: back to the head of the block, what was done in it undone, and forward again", "what the engine keeps itself",
"to any preceding point, from outside: the case goes back to it, what came before it stays"; for real over HTTP (`tries/run32`: `POST /runs/ID/fork {"before":"address","instead":true}` released the first van, ended the old run, went on in its place).
Met: "the point in the process ... to which the process should be undone can also be stated ... any preceding point" is `leash fork RUN --before STEP --instead yes`: the state is rebuilt from the journal, the case's own data (`notes per run`) go back, and the `undo`s of the work after it are played.
Not met: (a) a program cannot say it. `rollback to x` and `fork before x` are no steps (`tries/32b.leash`: "there is no `rollback`", `32c.leash`); inside a program only the head of an enclosing `try ... on fail { retry }` can be gone back to, never an earlier work item, and going to a
named point is a person's or an outside caller's act on a run that waits. (b) "by reversing the preceding process execution events recorded in the execution log": nothing is reversed from the log on a `try`; each step's undoing is hand-written (`undo`), which is compensation. Even what the
engine keeps itself is not taken back: in the test a `remember`, a `note` and a `notes per run` value inside a `try` that is retried once count twice (3 left, picked 2, 2 lines), and `leash check` says nothing of it.

