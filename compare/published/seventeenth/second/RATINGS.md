# Ratings (r6), leash 2.8.0 (b79ca6791)

All tests are played with `./leash.sh test <file>`.

## Open Workflow

### O3 Reusable parts (use)
Asks: kept once under a name and referred to by it: authentication policies, errors (type/status/title), extensions, functions (any task), retry policies, secrets, timeouts, catalogs.
Leash: functions = `fn`, `rule`, `task`, `workflow`; secrets = names of variables (`key: SHOP_KEY`); authentication and time limit = once per `api`/`tools` set; catalogs = `package … at`; failure policy = on the agent, or `calls {}` once per workflow.
File: 01-O3-use.leash (3 tests).
Rating: **+/-**. Decided: "reusable retry policies", "reusable timeouts", "reusable errors", "authentications" as named things: none. The compiler refuses `calls {…}`, `on fail x {…}`, `retry x {…}`, `timeout x = 20s`, `error x {…}` at the top ("expected `import`, `let`, `agent`, …"). The same `calls { … }` has to be written again in each workflow (workflows `one` and `two` in the file).

### O7 Runtime expressions
Asks: expressions worked out while the run goes on, in conditions, inputs, outputs, texts; read the data and the run's own facts ($workflow, $runtime, $task, $secrets); the language of them can be chosen (default jq); mode strict/loose (whether they must be bracketed).
File: 02-O7-expr.leash (2 tests: a condition, map/filter/sum/join, a path in a Json, text with `{…}`, run_id, now, started; missing data gives none).
Rating: **+**. Leash has one typed expression language of its own; that another (jq, JavaScript) cannot be chosen is how it is written, not what it does. A secret can not be read by an expression (only named in `key:`): a safeguard, not a lack here.

### O8 What every task may have (taskBase, export)
Asks: for *every* task: `if`; `input` (schema, from); `output` (schema, as); `export` (schema, as) to the context; `timeout` (own or named); `then` (continue, exit, end, or the *name of any task*); `metadata` (any keys and values).
Leash: `if`/`require … else skip`; typed inputs built by expressions; types and `ensure` on what comes out; `let`, `notes … per run`; `within:` on `task`, `call`, `timeout` on `ask`/`wait for signal`, `race … or { wait }` around the rest; `return`, `fail`, `break`.
File: 03-O8-taskbase.leash (4 tests, among them over its time, wrong shape, condition false).
Rating: **+/-**. Decided: "metadata: holds additional information about the task": refused (`a task takes label, by, system, … found metadata`), a `say`/`let`/`call` takes no such block at all; only `label:` (fixed text, on tasks and questions) and `///`. And `then: <name of a task>`: there is no jump to a named step; it has to be made again with a loop and a `match`.

### O12 Call AsyncAPI
Asks: read an AsyncAPI document and call one of its operations; server and variables, protocol (amqp, kafka, mqtt, nats, sqs, redis, ws, http …); publish a message (payload, headers); subscribe with a filter; consume *for* a time, an amount, while or until something holds; do something with each (item, index, its output); authentication.
Leash: no such client; no word of amqp/kafka/mqtt/asyncapi in the book. NATS carries only the signals of the members of one workspace. Publishing goes by `api … post`, receiving by `POST /signals` or `webhook`, so a bridge between HTTP and the broker has to stand beside. How many to consume is written by loops: `for i in range(1,3) { wait for signal … where … }`, `race { repeat … } or { wait 10m }`, `repeat until`.
File: 04-O12-asyncapi.leash (4 tests); for real: see `real-O12.sh`, with the stand-in `standin.py` as the bridge.
Rating: **+/-**. Decided: "protocol [amqp, kafka, mqtt …]", "document: the document that defines the operation": no; needs a gateway beside. Also message "headers" of its own for each message: an `api`'s `headers` are fixed for all requests.

### O15 Call a function
Asks: call by name with arguments a function declared in the workflow, or one of a catalog kept elsewhere (with a version).
File: 05-O15-function.leash (2 tests), o15git/ (a package from a git repository of my own, `at "v1.0.0"` and `at "^1.0"`, really fetched: the first gives `3 m2`, the second `3 square metres`).
Rating: **+**. `fn`, `task`, `workflow`; `package … from … at`.

### O25 Run a workflow
Asks: by namespace, name and version (latest by default); an input held to its schema; wait for its end (default) or not; its output as a result.
File: o25/main.leash (3 tests): `run`, `start … await`, `spawn`, and two versions of a package side by side under two names; o25b/main.leash: what is refused.
Rating: **+/-**. Decided: a "standalone workflow unit" of another namespace that has an agent or a tool of its own cannot be run: `bill::settle is not read with the program: it names clerk, an agent of the package`. Name and version hold only for workflows of packages without agents and tools of their own, built in when the program is checked ("latest" is taken by `leash fetch --update yes`, not when it runs); another member's workflow cannot be run at all, only told by a signal.

(O12 for real: `real-O12.sh`: four messages published through the stand-in bridge, which pushes them to `POST /signals`; the run of `three` ended with the third.)

### O18 Emit an event
Asks: publish an event to event brokers or messaging systems; its attributes: type (required), id, source, time, subject, datacontenttype, dataschema, data, and others of one's own.
Leash: `emit placed(value)`: typed, on the journal before it leaves, heard by every workflow that listens, in the program or in another member of the workspace, over NATS too. To any other system: an `api` posts it.
File: 06-O18-emit.leash (2 tests): `emit` to two listeners, and a CloudEvent put together by hand and posted.
Rating: **+/-**. Decided: "publish events to event brokers or messaging systems": only NATS, on Leash's own subjects between members of one workspace; for others the program posts to a gateway. And the "properties of the event" (source, type, time, subject, dataschema): `emit` has none, the envelope is a record of the program's own (`fn cloud_event`).

### O19 For
Asks: each (name of the item), in (a list or an expression), at (its index), while (go on only as long as it holds), do.
File: 07-O19-for.leash (4 tests): the pets of the home page, each waiting for its visit; a signal too early is kept; no vet, no round; a budget that runs out; an empty list.
Rating: **+**. `for (at, pet) in pets.enumerate { if desk == none { break } … }`.

### O27 Set
Asks: data worked out by expressions, given a name, kept for the steps after (and in the context).
File: 08-O27-O31.leash, test "set, changed, and read by a workflow it plays".
Rating: **+**. `let`, `note X per run`, `Json.with`.

### O31 Wait
Asks: a duration given in days, hours, minutes, seconds, milliseconds (together), as ISO 8601, or worked out.
File: 08-O27-O31.leash, test "each wait lasts what it says"; for real: `wait 1500 * 1ms` took 1501 ms.
Rating: **+**. `wait 500ms`, `wait hours * 1h`, `wait (2 * 24 * 60 + …) * 1m`, `wait until at`. (`wait 1h30m` is refused, and an ISO text such as "PT1H" is not read: a matter of writing.)


## Integration patterns

### E06 Guaranteed Delivery
Asks: the sender's `send` is done only once the message is safe in its own store; it is not deleted there until the next store has it; it survives the crash of the messaging system; the receiver acknowledges.
File: 10-E06-E45-guaranteed.leash (test "the receiver is down twice, and gets it"); for real `real-E06.sh`: receiver not there, Leash killed with -9 while it was trying again, started again: the receiver, which then answered 503 twice, got the message with the same Idempotency-Key and took it once. A signal sent twice with one id: "already received … nothing is begun twice".
Rating: **+**. `emit`/`call` are on the journal before they leave; `retry unlimited backoff …`; the inbox `signals/` on disk.

### E45 Durable Subscriber
Asks: messages said while the subscriber is not connected are kept for it and handed over when it is back; the same behaviour as another while it is.
File: 10-E06-E45-guaranteed.leash (test "messages said while it was busy are not lost"); `real-E06.sh`: two messages said while the server was down (with `leash emit`), one more after: the waiting run got 1, 2, 3 in order, and the workflow `tell` began for each.
Rating: **+**. The inbox (7 days, `kept` longer); over NATS a durable consumer for each member and signal (not tried: no NATS server here).

### E09 Message Bus
Asks: applications work together, decoupled, added and taken away without touching the others; a common data model, a common set of commands, a common infrastructure (across platforms and languages, with routing or publish-subscribe); adapters for the systems that do not speak it.
Files: bus/ (4 members, 3 tests); for real `real-E09.sh`: a shop posts its own form of an order to a `route`, which says `order_placed`; the depot packs; the ledger posts to a system that is down and gets it there when it is back; then a member `stats` is added and none of the others is changed.
Rating: **+**. `workspace`, `public type`, `public signal`, `use`, `route`/`webhook` and `api` as adapters, `--transport`. (Across machines the infrastructure is a NATS server, which I had none of; a program in another language joins by HTTP and an adapter in Leash, not on the NATS subjects by itself.)

### E11 Document Message
Asks: a data structure, one unit that may have smaller ones inside, handed reliably to another application, which decides what to do with it.
File: 11-E11-E19-E33.leash, test "a widget goes to the widgets, whole" (a nested record arrives as it left; the listener decides).
Rating: **+**. A signal, a queue item or an `api` body of a record type; persistence as in E06.

### E19 Content-Based Router
Asks: look at the content (whether a field exists, its value), send the message to the channel for it, unchanged; an "otherwise"; easy to maintain, perhaps rules that can be changed.
File: 11-E11-E19-E33.leash (tests: by kind; by a field that may be missing; a kind nobody knows goes to a queue for people). Rules as data: the table of 13-E22-E32.leash is a `notes` that a run changes.
Rating: **+**. `match`/`if` with `emit`, `add`, `call`.

### E33 Content Filter
Asks: leave out what is not needed; flatten nested, repeated groups into a simple list.
File: 11-E11-E19-E33.leash (tests "only the lines are left, in one list", "a Json without its card").
Rating: **+**. A smaller record, `flat_map`, `map`, `Json.without`.

### E13 Request-Reply
Asks: a pair of messages, each on its own channel; the requestor blocks, or is called back and may have several requests open on one reply channel; after a crash it finds its context again; reply only to the requestor.
File: 12-E13-request-reply.leash (3 tests: my reply and not another's, none in time, the held line that times out); for real `real-E13.sh`: three open at once, server killed with -9 between request and reply, all three right; `GET /quote/lamp` was held two seconds and answered on the line.
Rating: **+**. `emit` + `wait for signal … where … timeout`; `call`; `route`/`expose` with `wait:`.

### E22 Recipient List
Asks: work out from the message who shall have it, then send each a copy, unchanged; a channel for each.
File: 13-E22-E32.leash (tests "those it concerns, each a copy, and one that is away does not keep the others from it", "nobody"); for real `real-E22.sh`: addresses out of a table filled while it runs, one of them answering 503.
Rating: **+**. `filter`, `for … parallel 5 isolated as lost`, an `api` whose address comes with the call (`post "{to}"`).

### E32 Content Enricher
Asks: missing data added by computation, from the surroundings (time), from another system, or by a person; the original carried over or not.
File: 13-E22-E32.leash (tests "all four sources", "the other system is down and nobody answers").
Rating: **+**. `...m`, `now()`, `call`, `ask`.

### E25 Resequencer
Asks: a stateful filter with a buffer; what comes out of order is kept until its turn; put out in order, unchanged.
File: 14-E25-resequencer.leash (4 tests: 3 1 4 2, nothing before its turn, one that never comes, the same part twice); for real `real-E25.sh`: two series mixed, each left in order.
Rating: **+**. The inbox is the buffer: `wait for signal part_in where p.series == s && p.n == n`, `one per series`. (A part said twice under two different ids after its series began another run of the series, which then waited for what never comes: seen in `real-E25.sh`. With one id it is taken once.)

### E28 Routing Slip
Asks: the list of steps is computed for each message, goes with it; each step, when done, passes it to the next on the list.
File: 15-E28-routing-slip.leash (4 tests), both ways: components that read the slip and pass it on by a signal (`on signal … skip x when …`, `depth: 10`), and one `for s in slip { match s … }`; for real `real-E28.sh`: two messages with different slips.
Rating: **+**.

### E29 Process Manager
Asks: a trigger message begins it; a central unit keeps the state, sends a message to a unit, reads the reply, decides the next step by what came, one after the other or side by side; many at once.
File: 16-E29-process-manager.leash (3 tests: credit, then two banks at once, then a person; a poor score ends it; a silent bank).
Rating: **+**. That is what a workflow is.

### E41 Event-Driven Consumer
Asks: the consumer sleeps with nothing running until the messaging system hands it a message; a callback for each.
File: 17-E41-E52.leash (test "one run for each message, at once"); for real `real-E41.sh`: no run before; a webhook (right token, wrong token 401, one delivery twice taken once) and `POST /signals` each began a run at once; `on ready` a run for the queue.
Rating: **+**. `on signal`, `webhook`, `on ready`. (From Kafka or RabbitMQ only through something that calls over HTTP: see O12.)

### E52 Message Store
Asks: a copy of each message, or a few fields of it (id, channel, time), kept in one place, without slowing the messages, to report on later.
File: 17-E41-E52.leash (test "the store has each once, and the report reads it"); for real `real-E41.sh` (report and `leash memory … list messages`).
Rating: **+**. A second listener on each channel (`on signal`, `received`) writes to a `memory`, and `recall … where` reads it. The engine keeps every signal by itself too (`signals/`, the journals), but no command or route lists or searches them: only the files.

## Agent patterns

### G9 Swarm (Google)
Asks: a dispatcher agent reads the request and picks who begins; every agent can speak to every other, share findings, criticise, build on it; any agent hands the task to one better suited, or gives the final answer through the dispatcher; no supervisor; an explicit exit: a number of rounds, a time, or a goal such as consensus; example: market researcher, engineer, financial modeler on a product.
File: 20-G9-swarm.leash (4 tests: round until all agree and handed in by the dispatcher; an answer without consensus sent back; never a consensus → fails and the owner is told; over twenty minutes); for real `real-G9.sh` with a stand-in model (model.py): four hand-overs and an answer; agents that hand on for ever are stopped after 8.
Rating: **+**. `handoffs: [dispatcher, market, engineer, finance] up to 8`, one conversation for all, `ensure`, `race … or { wait 20m }`. (That everybody "agrees" is what the last agent says in its answer: an `ensure` of the task may not read `work(spec).log`, only the steps after it can; checked: "it is read in the steps after that one".)

### C7 Reassigning User Tasks (Camunda)
Asks: the assignee of an open user task is not available; a message at the task; the new one is found by a service (1), by a rule engine (2), or by an expression (3); the task goes on with them.
File: 21-C7-reassign.leash (5 tests: each of the three, nobody fits → the manager, and `away … cover …` with no message); for real `real-C7.sh`: the work lists of three clerks and a manager after each move, with the draft and the notes; the one who had it is refused.
Rating: **+**. `race { ask clerk(who) … } or { wait for signal … pass answer to next "why" }`, `least_busy`, `call`; `leash away`.

## Resource patterns and exceptions

### Resource 4 Authorization
Asks: which resources may do what with work items, apart from how these are routed: execute, and choose, concurrent, reorder, view offers/allocations/executions, chained execution; per task: suspend, reallocate (with or without state), deallocate, delegate, skip, piled execution. COSA's two cases: on the list but not allowed; allowed but not on the list.
Files: 30-R04-authorization.leash (3 tests: Finalise Loan for three roles, a clerk has it in hand and is refused; only a senior manager suspends, passes, releases the audit), 30b and 30c (allowed but not routed to: a clerk hands it to the director, who answers; the director is refused before that); for real `real-R.sh` (work lists and refusals over HTTP).
Rating: **+**. Decided: "a distinct security framework defining which resources can execute which work items. Authorisation … is independent of the routing mechanism": `access { answer finalise: […] suspend: […] pass: […] release: […] offered: […] taken: […] }` beside `ask`. (Not there: privileges to choose, reorder, take several at once, chained and piled execution, skip; `access` names roles, never one person; all but `answer` holds for a whole workflow, not for one question of it.)

### Resource 28 Escalation
Asks: the system or an administrator gives a work item to others than those who had it, on a deadline or to even out the load, in whatever state it is (offered, allocated, commenced); it leaves the lists of those it was with.
File: 31-R28-escalation.leash (6 tests: offered, taken, begun with a draft; by hand, by hand to another role, by the program before any deadline); for real `real-R.sh`: with `after 1m`/`after 2m` the lists of ana, bo, cleo and the administrator after each minute.
Rating: **+**. Decided: "redirect a work item to another resource (or group) either manually or automatically. Work items in any state": `pass to accountant("bo") after 1d`, `pass to cfo after 2d`, the step `pass earnings to cfo`, `answer … pass` by whoever `access { pass: }` names. (By hand to somebody of another role only where `answer earnings: [accountant, cfo]` allows that role.)

### SRS (restart)
Asks: the work item has been started; what is under way is halted, and it is begun again from the beginning by the same resource.
File: 32-SRS-restart.leash (5 tests: a question begun with a draft stays with ana and is empty; nobody had it; the time she has counts anew; an item of a queue; an agent's work); for real `real-R.sh` (ana's list before and after: the draft is gone, she still has it, bo has nothing).
Rating: **+**. `restart word "why" -> moved`, `restart repairs item`. (There is no `restart` for a task an agent is at: there it is a `repeat` around a `race` with the signal, test "an agent's work begins again".)

## Wrong or misleading
1. ch13-02-workspaces.md line 368: `curl … -d '{"workflow":"write","input":{"title":"Spring menu"}}'` → `{"error":"`input` is read from nowhere here: a workflow's inputs are sent under `inputs` …"}` (seen in real-E09.sh and before).
2. ch11-08-people.md line 433: "The question has to be put to one of the roles that may answer it." The compiler takes `answer finalise: [director]` with `ask clerk -> finalise` without a word (30c-R04-only-director.leash); the question then waits for somebody to `pass` it.
3. misled/m2-match-none.leash: `match r { none => "no reply", _ => "costs {r.cents}" }` → "`.cents` is read of a Reply?, which may be none: … or `match` it", where it is matched already. It wants `v => … v.cents`.
4. misled/m1-choice-list-plus.leash: `fn d(m: Bool) -> List<Step> = ["check"] + ["store"]` → "what fn `d` gives is a text, where a Step is expected: … a text could be anything". It gives a list, both words are written out, and no way out is named.
5. `notes got per run { … }` inside a workflow → "expected a step (`task`, `call`, …), found `notes`": not said that it stands at the top of the file.

## Bugs
None seen: no crash, no wrong result, no test that passed and should not.

## Not tried for real
NATS (no server here: durable consumers, members on several machines); a real broker (O12, O18: a stand-in over HTTP); E29, E32 (but for its question on a work list), O7, O8, O19, O27 with a server; G9 with a real model.
