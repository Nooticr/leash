# Data patterns 1 to 40, rated on Leash

Tests: `leash test <file> --holes off`, all pass. `refused/`: programs the compiler turns down, kept as proof.
`real/`: trials with `leash serve` or `leash run` against a local world (`real/world.py`: an API, a receiver, a scripted agent).

| # | Pattern | Rating | File and test | Words of the criterion that decide |
|---|---|---|---|---|
| 1 | Task Data | + | 01, both tests; refused/01-task-data-read-outside | "explicitly declared at task level with task level scoping": a task's inputs, new for each instance. A task has no `let` (refused/01-task-data-let-in-task): what changes while it works is the agent's own |
| 2 | Block Data | + | 02, both tests; refused/02 | "declared at block task level with block task level scoping"; "formal parameter passing to and from a block" |
| 3 | Scope Data | + | 03, both tests; refused/03 | "binding data elements to a subset of the task instances": a nested workflow, which reads the case's names directly |
| 4 | Multiple Instance Data | + | 04, "each instance has its own data…"; refused/04 | "replicated or partitioned", "own address space", "accessed from a higher level" (`for … parallel`, `yield`) |
| 5 | Case Data | +/- | 05; refused/05-case-data-in-sub-workflow | "must be explicitly passed to and from subprocesses": so for all the case makes. Only `use context` (untyped, given at the start, never changed) reaches a workflow that is `run` |
| 6 | Folder Data | + | 06; real: 8 cases at once on 2 folders, none lost | "binding of folder data elements to cases on an m-n basis": `memory … by key`, the key given as the case begins |
| 7 | Workflow Data | + | 07, 07c; 07b on a server | "visible to all components"; can be changed. A running case keeps the note it began with while its sub-workflow sees the new one (real: 300 and 400 in one case); a `metric` is live |
| 8 | Environment Data | + | 08; real run | "both from files and via external applications or APIs". No database driver: through a program or an API |
| 9 | Task to Task | + | 09, "the second task is given what the first one found" | "directly passed from one task to another", outside the task declarations |
| 10 | Block Task to Sub-workflow | + | 09, "only what is nominated goes in"; refused/10 | "some degree of control over which elements" |
| 11 | Sub-workflow to Block Task | + | 09, "only what is nominated comes out"; refused/11 | "passed to … the corresponding block task", no more than the result |
| 12 | To Multiple Instance Task | + | 04, first test | "allocate sections of an aggregate data element to specific task instances", and all of it to each |
| 13 | From Multiple Instance Task | + | 04, "the grid waits for the last lap" | "aggregated from multiple task instances and forwarded"; "handles synchronization" |
| 14 | Case to Case | + | 14; real: one signal to 2 waiting cases, not to a third | "directly passed between workflow cases" |
| 15 | Task to Environment, push | + | 15, both "15" tests; real run | "direct workflow support for task-initiated data passing" (`tools`, `requires`) |
| 16 | Environment to Task, pull | + | 15, "16…"; real run | "initiate requests for data and receive replies" |
| 17 | Environment to Task, push | + | 17; real/17-18.sh | "accept externally generated data during execution" (`tell`): two readings used by a task at work. As text only |
| 18 | Task to Environment, pull | +/- | real/17-18.sh; refused/18 | "for tasks to respond to external requests": the task cannot (`show` is refused in it). `GET /runs/{id}` has its state and no values; they are in the raw feed of events, inside texts |
| 19 | Case to Environment, push | + | 15, "19…"; real run | "case-initiated data passing … at any time" (`call`, `on finalize`) |
| 20 | Environment to Case, pull | + | 15, "20…"; real run | "initiate requests … at any time" |
| 21 | Environment to Case, push | + | 21; real | "accept externally generated data at any time": sent while the case was busy, heard after |
| 22 | Case to Environment, pull | + | 21; real | "respond to external requests for data at any time" (`shows`, `show`, `GET /runs/{id}`), for what the program shows |
| 23 | Workflow to Environment, push | +/- | 23, "23…"; real | "for the workflow engine to initiate data passing": only by a workflow written for it (`schedule` and `call`). Nothing sends a note or a figure out as it changes. The closest call of the list |
| 24 | Environment to Workflow, pull | + | 23, "24…"; real: `watch` filled the note at the next minute | "for the workflow engine to initiate requests for data and receive replies" |
| 25 | Environment to Workflow, push | + | real: `PUT /notes/permits/list`, then read by a case | "to accept externally generated data during execution". Notes only: a figure has no such route |
| 26 | Workflow to Environment, pull | + | real: `GET /notes/…`, `/team`, `/memory/…`, `/metrics` | "respond to external requests for data" |
| 27 | By value, incoming | + | 09, "in by value, out by value" | "accept data elements passed to them as values", named one by one |
| 28 | By value, outgoing | + | 09, same test | "pass data elements to subsequent components by value" |
| 29 | Copy in/copy out | +/- | 29, both "29" tests; refused/29 | "any limitation on the data source": `reads` and `remembers` take a `memory` or a `session`, no API or file |
| 30 | By reference, unlocked | + | 29, "30…" | "can be accessed by all associated workflow components": the key is passed, not the value |
| 31 | By reference, with lock | +/- | 29, "31…"; real: 2 writers and a reader; refused/31 | "cannot be declaratively specified as part of the data passing request": `lock` and `hold` are apart, and nothing ties them to the data |
| 32 | Transformation, input | + | 32, "32…" | "can be specified on all data elements": an `fn` in the argument of a task, a tool or a workflow |
| 33 | Transformation, output | + | 32, "33…"; refused/33 | same words: `return f(x)`, `yield f(x)`. A task's own `fix:` keeps the type |
| 34 | Precondition, existence | +/- | 34, the "34" tests; refused/34, refused/35 | "cannot be satisfied declaratively as part of the task declaration": a task takes no condition. An input that is not optional is all it can say |
| 35 | Precondition, value | +/- | 34, the "35" tests; refused/35 | "at task instance level": not on a task; on a workflow (`require`, which reads its inputs only), or around it (`if`, `wait until`) |
| 36 | Postcondition, existence | + | 36, both "36" tests | "at task level", "internal task repetition" (`ensure`, `retry`) |
| 37 | Postcondition, value | + | 36, "37…" | same |
| 38 | Event-based Task Trigger | + | 38, the "38" tests; real for two of the three ways | "initiation/suspension on an event trigger"; "identify the correct task instance" (`where`) |
| 39 | Data-based Task Trigger | +/- | 38, the "39" tests; real; refused/39-* | "limited range of potential data triggers": notes, figures and queues; not a `memory`, not what another branch makes. No condition begins a case |
| 40 | Data-based Routing | + | 38, the "40" tests | "both exclusive choice and multi-choice" (`if`; `parallel … if … and … if`) |

Totals: 32 `+`, 8 `+/-`, 0 `-`.

Findings, each with its file: `findings/a` (a test's `tell` is not heard, where a server's is), `findings/b` (a handler in `then`), `findings/c` (a default that reads another input).
