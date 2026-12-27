# Data patterns 1 to 40, rated against each page's own criterion

"Live" = tried with `leash serve` (or `leash run`) on ports 21101 to 21116, with requests of my own and a small
service of my own beside it (`stub/`); the journals are in `runs/`. `refused/` holds the programs the compiler
had to refuse, and did.

1 Task Data | + | 01-task-data.leash "the working trajectory is the task's own..."; refused/01a, 01c, 01d | "explicitly declared at task level with task level scoping", made anew for each instance: `let` in a workflow, inputs of a top-level `task`. An agent's `task` body itself holds no `let` (refused/01b)
2 Block Data | + | 02-block-data.leash; refused/02a | "block task level scoping", "formal parameter passing to and from a block"
3 Scope Data | + | 03-scope-data.leash (both tests); refused/03a | "binding data elements to a subset of the task instances": a nested `workflow`, or a branch, with names and handlers of its own
4 Multiple Instance Data | + | 04-multiple-instance-data.leash "each expert has their own notes..."; refused/04a, 04b | "each in their own address space", "accessed from a higher level": `for ... parallel` gives the list
5 Case Data | + | 05-case-data.leash | "visible to all components of the case", not passed to subprocesses: `notes ... per run`. A branch beside another reads it as it stood when the branch began
6 Folder Data | +/- | 06-folder-data.leash; live, three cases at once | shared "on a selective basis" by `memory ... by key`, but no "binding of folder data elements to cases": the case keeps its own list of keys, each step names the key, nothing holds a case to its folders
7 Workflow Data | + | 07-workflow-data.leash; live (tries/live.leash) | "visible to all components", can be modified during execution. A case under way sees a change of a shared note only under `hold` or `wait until`, of a figure at once
8 Environment Data | + | 08-environment-data.leash; live by `leash run` | "both from files and via external applications or APIs": `api`, `read_file`, programs, `env`
9 Task to Task | + | 09-task-to-task.leash "the fuel goes by the points..." | "directly passed from one task to another"; neither task knows the other
10 Block Task to Sub-workflow | + | 09-task-to-task.leash "the block has the two values..."; refused/02a | "some degree of control over which elements": only what is given
11 Sub-workflow to Block Task | + | same test; refused/11a | only what is returned
12 To Multiple Instance Task | + | 04-multiple-instance-data.leash "each review is given its own album..." | "allocate sections of an aggregate data element to specific task instances", shared data to all
13 From Multiple Instance Task | + | same test | "aggregated from multiple task instances and forwarded", the engine synchronises
14 Case to Case | + | 14-case-to-case.leash; live, three cases | "directly passed between workflow cases": `emit` and `wait for signal`, no store of the program's
15 Task to Environment, push | + | 08-environment-data.leash "the mileage is in the logbook"; live | "task-initiated data passing": `call`
16 Environment to Task, pull | + | 08-environment-data.leash "the cost goes by the price..."; live | "initiate requests for data and receive replies"
17 Environment to Task, push | + | 17-env-task-push.leash; live | "accept externally generated data during execution": a listening branch, by type and by `where`; `tell` for an agent at work (words only, read before its next turn: live with a model of my own)
18 Task to Environment, pull | + | live: 18-case-and-environment.leash, tries/quality.leash | "respond to external requests for data": `GET /runs/{id}?values=yes`, `show`. A `let`, and what a workflow inside was given, are in the answer only if shown
19 Case to Environment, push | + | 18-case-and-environment.leash (first two tests); live | "case-initiated ... at any time": `on finalize { call }`, a branch with `wait until` or `wait 1m`, apart from the tasks
20 Environment to Case, pull | + | 18-case-and-environment.leash "the records are asked for while..."; live | "initiate requests ... at any time": `follow` beside the work, `call` at a point
21 Environment to Case, push | + | 18-case-and-environment.leash "measures for this person come in..."; live | "at any time during execution", not at start-up only; the case has to listen, by a branch
22 Case to Environment, pull | + | live: 18-case-and-environment.leash (`immigration` reads the case's notes) | "respond to external requests for data at any time"
23 Workflow to Environment, push | + | 23-workflow-and-environment.leash (first two tests); live | "engine to initiate data passing": `on change`, `schedule`, with a `call`
24 Environment to Workflow, pull | + | 23-workflow-and-environment.leash "a case has the positions..."; live | "engine to initiate requests for data": `schedule at start` / `every 1m` into shared notes; a case under way had the new price (under `hold`)
25 Environment to Workflow, push | + | live: 23-workflow-and-environment.leash, `PUT /notes/process/permits` (held to its type) | "engine to accept externally generated data during execution"
26 Workflow to Environment, pull | + | live: 23-workflow-and-environment.leash, `GET /notes/process` | "respond to external requests for data"
27 By Value, incoming | + | 09-task-to-task.leash "values go in under one name..." | any type, explicit
28 By Value, outgoing | + | same test | any type, explicit
29 Copy In/Copy Out | +/- | 30-by-reference.leash "29: ..."; tries/reads.leash | "any limitation on the data source": `reads:` and `remembers:` are of a memory or a session, in an agent's task; not of a service, shared notes, or a workflow
30 By Reference, unlocked | + | 30-by-reference.leash "30: ..." | "accessed by all associated workflow components" by its place
31 By Reference, with lock | + | 30-by-reference.leash "31: ..."; live, four cases; tries/branchlock.leash, live, two branches of one case | lock "declaratively specified": `holds client(id) [shared]` in the head of the one that is given the key; `guards` refuses any other access; kept on for a workflow played under it
32 Transformation, input | + | 09-task-to-task.leash "turned into volts..." | any `fn` on any argument, goal or signal
33 Transformation, output | + | same test | any `fn` in `return` and `yield`; `fix:` in an agent's task must keep the type (refused/33a)
34 Precondition, existence | + | 34-conditions.leash "34: ..." (four) | "declaratively as part of the task declaration": `require x.exists else "why" / skip / wait`; not on `ask` or `call` (tries/reqask.leash), and in a workflow's head only of its inputs, refusing
35 Precondition, value | + | 34-conditions.leash "35: ..." (three) | "at task instance level", "broad range"
36 Postcondition, existence | + | 34-conditions.leash "36: ..." (two) | "must support internal task repetition": `ensure`, tried again and told why
37 Postcondition, value | + | 34-conditions.leash "37: ..." (three) | the same, for agents, people and loops
38 Event-Based Trigger | + | 38-triggers.leash "38: ..." (four); live, one alarm for three variants | starts a case, resumes the right one (`where`), starts a task with no other way in, with the data
39 Data-Based Trigger | + | 38-triggers.leash "39: ..." (four); live | "monitoring conditions based on data elements": `wait until` beside the work, `when` on shared data
40 Data-Based Routing | + | 40-routing.leash (five) | "both exclusive choice and multi-choice": `if`, `match`; `parallel a if ... and b if ...`

Totals: 38 +, 2 +/-, 0 -.
