# Ratings, r1: Open Workflow Specification

Compiler: leash 2.8.0 (6361ee583). Rule: the brief's. One entry an item, written as it was decided.
`tries/` holds the refused attempts with what the compiler answered.

## O1 Name, version, title, summary, tags, metadata: `+/-`

Asks for: `dsl` (the version of the language a workflow is written for; required), `namespace`, `name`,
`version` (semantic; required), `title`, `summary` (Markdown), `tags` (a mapping of keys to values), `metadata`
(any object, any depth).

Written: `01/main.leash` (a `program petstore.orders { … }` and a workflow with a version, tags, metadata of its own),
test "the document is there while it runs". For real: `leash run`, `leash runs --tag fast|orders|nothing`,
`leash doc`, `GET /workflows` all show them; a run keeps them on its first line. A version that is not
semantic is refused (`tries/o1-not-semver.out`).

Decided:
- `dsl` "The version of the DSL used by the workflow", required: cannot be said (`leash: "2.8"` is refused, `tries/o1-dsl.out`);
  nothing else in the book says which Leash a program needs.
- `metadata` "additionalProperties: true": a text, a whole number, true or false only; an object, a list, 1.5 are refused
  (`tries/o1-meta-nested.out`, `o1-meta-decimal.out`).
- `tags` "A key/value mapping": a list of words (`tries/o1-tags-map.out`); keys and values go in `metadata`, by which runs are not found (`--tag` only).

## O2 Input held to a schema, and transformed before the work: `+/-`

Asks for, of a workflow or a task: `schema` (a JSON Schema, written inline as `document` or an external `resource` at an
`endpoint`; `format`, json by default) that describes and validates the input; `from`, an expression that filters or changes it.

Written: `02/main.leash` with `02/order.json` (`type Order from "order.json"`; `fn need` = `from`), tests "only what is needed goes on",
"a number that is no order's". For real: `leash run --input` with nine inputs, and `POST /runs` (400 with the reason, no run made).
`from` is a `let` or a `fn` at the head of the workflow: any expression of the language. Bounds, patterns, unique items, multiples are held to.

Decided:
- `resource` "The schema's external resource", an `endpoint`: a file beside the program only; an address is looked for as a file
  (`tries/o2-remote.out`: "No such file or directory").
- `schema` "used to describe and validate": of the schema's own words `oneOf` of objects and `if/then` are left out (`leash analyze` says so), and
  `additionalProperties: false` is left out with nobody told (`tries/o2-closed.leash`, `closed.json`: `{"a":"x","zz":1}` is taken).
  A `require` written by hand can hold a `Json` to a `oneOf` (`tries/o2-ok.leash`).

## O3 Kept once and named: errors, functions, retries, secrets, timeouts, authentications: `+/-`

Asks for `use`: `authentications`, `errors`, `functions`, `retries`, `timeouts`, `extensions`, each under a name and used by that name;
`secrets` (the names a workflow may read); `catalogs` (a root URL that many workflows take their resources from).

Written: `03/main.leash`, `03/shared/care.leash`; four tests: "the named retry policy" (`failures patient`, `on fail as patient`), "the named error, by its
code" (a `fn` that gives a `Failure`, `fail sold_out(sku)`), "another failure is not that error", "the named timeout". For real against a stand-in: 503 tried
again, one sign-in used by two `api`s, both ways of ending. Functions: `workflow`, `fn`, `task`, in modules and packages. Secrets: variables in capitals,
listed with those missing by `leash doctor`.

Decided:
- `authentications` "The workflow's reusable authentication policies": cannot be named. `oauth { … }` is written again in each `api`
  (`tries/o3-auth-named.out`, `o3-auth-named2.out`, `o3-api-from.out`; `o3-oauth-values.out`: the sign-in address may not be a value either).
- `timeouts` "reusable timeouts": a duration is no value; what works is a `fn` that gives a number, `within: patience() * 1s`, but not in `api { timeout: }`.
- `catalogs`: packages from git, fetched beforehand; no root URL.

## O5 Timeouts: `+/-`

Asks for: `timeout: { after: <duration> }` on the workflow and on any task, inline or by the name of a reusable timeout; a duration in days down to
milliseconds, an expression, or ISO 8601; what runs too long fails with a timeout error that can be caught.

Written: `05/main.leash`: `within:` on a `call` (inline, or a number from a `fn` with its unit), a `race { … } or { wait 4s  fail … }` for a whole
workflow; four tests, in time and late, one step and the whole. For real with a slow stand-in: `within: 1500 * 1ms` let 1.2 s through and stopped 1.8 s
and 5 s at 1.5 s; the race stopped a run at 4.0 s with a call out.

Decided:
- the workflow's `timeout`: a workflow has none, nor have `run`, `try`, `for` (`tries/o5-workflow-within.out`, `o5-run-within2.out`, `o5-try-within.out`,
  `o5-try-within2.out`): the whole is wrapped in a `race` against a `wait`, by hand. The compiler points to `budget { time: }` instead
  (`o5-workflow-timeout.out`), which is no such thing: it counts no waiting and, tried for real, not the time of `call` steps either (`bugs/budget-time/`).
- "The name of the workflow's timeout": no named timeouts (see O3); not in an `api`'s `timeout:` at all (`o3-api-timeout.out`).
- durations below one second, `1m30s`, ISO 8601 are refused (`o5-ms-small.out`, `o5-mixed.out`, `o5-iso.out`); an `api`'s `timeout:` takes whole seconds only (`o5-ms-api.out`).
- `within:` is for one attempt; retries and their pauses come on top.

## O6 Schedule: `+/-`

Asks for: `every`; `cron`; `after` (that long after a run ended, the next); `on` events: `one`, `all`, `any` (with `until`: a condition, or another
event, that ends the listening), each with a filter on the event's attributes and data and a `correlate`; `read`: `data`, `envelope`, `raw`.

Written: `06/main.leash` (eight workflows, seven tests) and `06raw/main.leash`. For real under `leash serve`, CloudEvents by `curl`, structured and in
headers: `every 2s` on the second; `after 3s` began 5 s after the last began, for runs of 2 s; `leash schedule` gives the next midnights of the cron;
`ship` began once, when the second of the two came, and left the payment of another order; the same event twice began one run; `raw` came as text
(`Text`, also from `data_base64`), any JSON as `Json`; source, subject, time and extension attributes in `received(o)`.
`any`: several `on signal` for signals of one type (`tries/o6-any-same.leash`), else the webhook makes one signal of the types, an enum if they differ.

Decided:
- `any … until` "determines whether or not to continue listening": `on signal` has no such end (`tries/o6-gather-count.out`; `gather` goes by time only). `collect`
  rebuilds it: `one per`, a `repeat` around `wait for signal`, and a list kept by hand. It works (for real too).
- `read: envelope` "including context attributes": `received` has no `type`, `datacontenttype`, `dataschema` (`tries/o6-type.out`), so a line `on any`
  cannot tell what came.

## O7 Runtime expressions: `+/-`

Asks for: expressions evaluated while the workflow runs, wherever a value stands, over the data and what is known of the run and the workflow;
`evaluate.language` (jq by default, or another), `evaluate.mode` strict or loose.

Written: `07/main.leash`, two tests; `by_jq` run for real with a good and a bad jq expression. Leash has expressions of its own, checked before the run, in texts,
paths, headers, queries, conditions, waits, `within:`, notes; a `Json` is asked by path, and what is not there is `none` and must be answered for.

Decided:
- `language` "The language used for writing runtime expressions": one only (`tries/o7-lang.out`). jq runs as another program (`tools box { allow: [jq] }`), as a step.
- `mode`: strict only, and by the compiler. Makes little sense for a language with expressions of its own; rated all the same.
- not everywhere: the address of an `api` and its fixed headers, an `api`'s `timeout:` are no expressions (`o7-path.out`, `o7-path2.out`).
- the workflow's own name and version cannot be read while it runs (`o7-name.out`; `run_version()` is the plan's hash).

## O8 What every task may have: `+/-`

Asks for, of any kind of task: `if`; `input` and `output` (schema; `from`, `as`); `export` (what the steps after may read, held to a schema);
`timeout`; `then` (`continue`, `exit`, `end`, or a task's name); `metadata`.

Written: `08/main.leash`, six tests: `if`; inputs, results and what is kept (`notes order per run`, of a type with a `require`) held to types;
`within:`; `return` for `end`; `metadata:` of an agent's task. Not run for real: nothing here needs a server.

Decided:
- `metadata`: an agent's `task` and a workflow have it; a `call`, a `run`, a loop, a wait have none (`tries/o8-call-meta.out`, `o8-run-meta.out`).
- `then` by a task's name: no such jump (`o8-then.out`); `continue`, `exit`, `end` are the order of the steps, `break`, `return`.
- `timeout`: a `call`, a `task`, a question and a wait have one; `run`, `try`, loops have none (see O5).

## O9 Call HTTP: `+/-`

Asks for: `method`; `endpoint` (a template, an expression, or with an authentication); `headers` and `query` (names and values, or an expression that gives them
all); `body`; `output`: `raw`, `content`, `response`; `redirect`: whether 300 to 399 is an error; a refusal is an error.

Written: `09/main.leash`, `09map/main.leash`; tests "a pet, three ways", "not there". For real against a stand-in: get, post, put, patch, delete, head,
options; path, query with a list, `as query`, `as header`, fixed headers from a variable; content (`-> Pet`), raw (`-> Text`), response (`-> HttpReply`:
status, headers, body); 404 fails; 302 fails with `-> Text` and is an answer with `-> HttpReply`; an address worked out (`post "{to}"`).

Decided:
- `query`, `headers` as a "runtimeExpression": names are written in the program, one input each. A `Map` in a query goes as one parameter of JSON
  (`more=%7B…`), a query written by hand is escaped whole (`09map/sv.log`), a `Map` as header is refused (`tries/o9-map-query.out`, `o9-map-header.out`).
- `method` "The HTTP method": seven; `propfind`, `trace` and others are refused (`o9-trace.out`).
- an `endpoint` that is worked out may have no `authentication` (`o9-auth-to.out`), and the host of an `api` may not be worked out.

## O10 Call OpenAPI: `+/-`

Asks for: `document` (an external resource, its endpoint with an authentication if need be), `operationId`, `parameters`, `authentication`, `output`
(`raw`, `content`, `response`), `redirect`: the operation is called as the service's own document says it.

Written: `10/pets.leash` (by `leash tools add 10 http://127.0.0.1:22108/v2/swagger.json --from openapi --as pets --only …`, a Swagger 2.0 document of a
stand-in, `swagger.json`), `10/main.leash`, tests "findPetsByStatus", "a status it does not know". For real: the document fetched, three operations written with
their types, the key's header, words of `status`; called; the same request as the document describes.

Decided:
- `document` + `operationId` are not said in a program (`tries/o10-direct.out`): a command writes an `api` once, and the document is not read again; when it changes
  nobody is told, and the operation is added again under another name by hand (book, ch08-01: "Nothing reads the document again").
- the document's own `authentication`: `leash tools add` has no option for one.
- "Defines the OpenAPI operation to call": one with an XML body or a cookie is not written (`addXml` here). One that answers a file (`type: file`) is
  written `-> Json`, not `-> File` (what comes is the path of the file kept, as a text; `10`, workflow `picture`).
- `output`, `redirect`: by editing the type the command wrote.

## O11 Call gRPC: `-`

Asks for: `proto` (the resource that describes the service), `service` (name, host, port, authentication), `method`, `arguments`.

Searched: grpc, proto, protobuf, HTTP/2, trailers. Tried: `tries/o11-grpc-url.leash` (`url: "grpc://…"`), `o11-grpc-tools.leash` (`grpc: "greet.proto"`),
`o11-grpc-verb.leash`, `o11-grpc-http.leash` (the frames by hand); each refused, the answers beside in `.out`. No test: nothing compiles.

Decided: the whole of it. The book: "Kafka, AMQP, MQTT and gRPC are not spoken" (ch15-02). No `proto` is read, the only transport is HTTP with JSON, a form or a file, and
`Content-Type` may not even be set. `tools box { allow: [grpcurl] }` would run another program that knows gRPC (not on this machine, not tried): all that the item asks
for would then be that program's, so it does not make a `+/-`.

## O12 Call AsyncAPI: `-`

Asks for: `document`, `operation` or `channel`, `server` (name, variables), `protocol` (19: amqp, kafka, mqtt, nats, … http, ws), `message` (payload, headers) to publish;
`subscription`: `filter`, `consume` (`for`, with `amount`, `while` or `until`), `foreach` (item, at, do, output, export); `authentication`; a message has a `correlationId`.

Tried: `tries/o12-asyncapi.leash`, `o12-kafka-events.leash`, `o12-mqtt-webhook.leash`, `o12-ws.leash`, `leash tools add … asyncapi.json` (`o12-tools-add.out`: "an AsyncAPI
document says what goes through a broker, not what is asked of a service"): all refused.
What is left, `12/main.leash`, three tests and for real: over HTTP, by hand, a `post` publishes, a `webhook` hears CloudEvents, and a `repeat` around
`wait for signal` with a clock of its own takes so many, until, or for so long.

Decided:
- `document`, `operation`, both required: no AsyncAPI document is read.
- `protocol`: no broker is spoken to. NATS is used between the programs of one Leash workspace, on subjects of its own; `ws`, `mercure` are refused too.
- `subscription`: nothing of the kind to declare; the loop, its count and its deadline are the program's own code.

## O13 Call A2A: `+/-`

Asks for: `agentCard`, `server`, `parameters` (an object, or an expression), and `method`, one of: message/send, message/stream, tasks/get, tasks/list, tasks/cancel,
tasks/resubscribe, tasks/pushNotificationConfig/set, get, list, delete, agent/getAuthenticatedExtendedCard.

Written: `13/main.leash`, three tests. For real against a stand-in (`sv13.py`, a card of version 0.3 and JSON-RPC): `agent pricing { provider: remote … }`
read the card, sent `message/send`, looked with `tasks/get` until the task was done, held the answer to its type and check; a task that asks back failed with its
question, one that took over 20 s failed, and both were stopped there with `tasks/cancel`.

Decided:
- `method`: a program says one thing, a task to be done; the engine alone chooses send, get, cancel. `message/stream`, `tasks/list`, `tasks/resubscribe`,
  the four of `pushNotificationConfig`, `agent/getAuthenticatedExtendedCard` are not there (book: "Nobody is called back").
  `by_hand` calls them through an `api`, with the JSON-RPC envelope and its errors written in the program (tried for real for list, card, cancel); a stream cannot be read so.
- `parameters`: the message is worded by the engine; no `contextId`, `messageId`, parts or configuration of one's own; one turn, so "Which size?" cannot be answered.

## O14 Call MCP: `+/-`

Asks for: `method`: tools/list, tools/call, prompts/list, prompts/get, resources/list, resources/read, resources/templates/list; `parameters`; `timeout`; `transport`:
`http` (endpoint, headers) or `stdio` (command, arguments, environment); `client` (name, version); `protocolVersion`.

Written: `14/main.leash`, tests "tools and resources", "a tool that fails". For real against a stand-in (`mcpsrv.py`), over HTTP with a key and a header and over stdio
with arguments and a named variable (another variable was not passed): `tools/call` and `resources/read`, the version found by asking.

Decided:
- `prompts/list`, `prompts/get`: "Leash does not read them" (ch08-01; `tries/o14-prompt.out`).
- `tools/list`, `resources/list`, `resources/templates/list`: the engine and `leash tools add` read lists, a program cannot (`o14-list.out`).
  `by_hand` asks all five with JSON-RPC written in the program through an `api`: tried for real, over HTTP only, with a server that keeps no session, and without the
  `MCP-Protocol-Version` header, which the compiler refuses there.
- `client`, `protocolVersion`: not said by the program (`o14-version.out`); it is always `leash`, and the version agreed on.
- stdio `environment` as names and values: names of variables of the machine only (`o14-env.out`).

## O18 Emit an event: `+/-`

Asks for `event.with`: `type` (required), `id`, `source` (made if not said; the author's wins), `time`, `subject`, `datacontenttype`, `dataschema`, `data`,
and any attribute more; published to whoever listens.

Written: `18/main.leash` (the page's order of 101 dalmatians), test "what is said"; `18b/main.leash`. For real against a receiver (`sv18.py`): CloudEvents 1.0, whole and with
`form: headers`; type, source, subject, time, `dataschema` and `region` as said, id and time made where they are not; a 503 sent again, a receiver that was
down when the run ended was sent both by `leash serve` once it was up. In the program the same signal begins and wakes runs.

Decided:
- `datacontenttype` "enables data to carry any type of content": always `application/json`; as a word of the event it is refused (`tries/o18-ctype.out`), among the
  `attributes` it is taken and dropped, with nobody told (`18b`: said `application/xml`, sent `application/json`).
- `id` "The event's unique identifier": what the author gives goes out changed, `seen-101` as `order_seen/seen-101`.
- published over HTTP to one address for each `events` block; to no broker (see O12).

## Totals: `+` 0, `+/-` 12, `-` 2

Programs stand in `NN/main.leash` (a folder each, with their runs and the stand-in's log), refused attempts in `tries/`, what is wrong in `bugs/`:
`bugs/budget-time` (calls not counted in `budget { time: }`), `bugs/budget-turns` (its test passes, the run fails), `bugs/closed-schema`
(`additionalProperties: false` dropped unsaid), `18b` (`datacontenttype` dropped, `as "com.{today}"` sent as it is written).
