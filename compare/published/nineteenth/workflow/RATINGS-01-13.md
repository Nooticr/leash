# Ratings of r1 (O1..O13)

## O1 The document: `+`
Asks: dsl version, namespace, name, semver version, title, Markdown summary, tags (key/value), metadata (anything).
`01-document/main.leash`, test "a run knows what document it is of"; for real: `leash runs --tag region`, `leash doc`; the wrong versions refused (t/a.leash).
Noted: no hyphen in a name (`default.call-asyncapi`); a tag holds a word, number, yes/no (more goes in metadata); a workflow's own `version:` hides the program's from `this_run()`.

## O2 Input: `+`
Asks: schema (inline or a resource) that validates; `from`: an expression that changes it; for the workflow and for a task.
`02-04-input-output/main.leash`: "an input outside its schema begins nothing", "deep inside too", "the input of a task is worked out", "and is held to its contract".

## O3 Reusable parts: `+`
Asks: authentications, errors, extensions, functions, retries, secrets, timeouts, catalogs, once and by name.
`03-reusable/main.leash`: 4 tests. basic with a name; an error = an `fn` that gives a `Failure`, raised twice; `failures patient`; an `fn` that gives the Duration; `around call`; secrets = variables.

## O4 Output: `+`
Asks: schema, `as`; for the workflow and a task. Same file: "an output outside its schema fails the run", "what a task gives is held to its type".

## O9 Call HTTP: `+`
Asks: any method, endpoint as template or worked out, headers and query as map or expression, any body, output raw/content/response, redirect an error or not.
`09-http/main.leash` (4 tests) and for real against standin/web_standin.py (PROPFIND, HEAD, DELETE, `as headers` of a map, File for bytes, HttpReply); `t/b.leash` for addresses worked out.
Not possible: a GET with a body (refused, also as `method "GET"`). Of a 302 the failure has no `status`.

## O10 Call OpenAPI: `+`
Asks: document (address), operationId, parameters, authentication, output, redirect.
`10-openapi/main.leash` (document fetched from an address, Swagger 2.0 petstore, operationId findPetsByStatus), run for real; `10b-openapi-styles` (3.1).
(O10, noted: an array with `explode: false` / pipeDelimited must be given as a `Text` that the program joins itself, a deepObject field by field as "filter[a]"; `leash tools add` says so in a comment. The compiler's words are wrong there: "in the document it is `Text`, not `List<Text>`".)

## O5 Timeouts: `+`
Asks: a duration after which the workflow, or a task of any kind, is over; written there or by a name; literal or worked out.
`05-timeouts/main.leash`, 5 tests; for real `one`, `looped`, `whole limit=3s`; t/c.leash for 300ms.
Noted: what is known of a timeout is `transient` with words; no code or status of its own (408), so telling it from a 503 is reading words or `status == none`.

## O7 Runtime expressions: `+`
Asks: a language (jq by default), a mode, expressions wherever a value stands.
`07-expressions/main.leash`: 3 tests; 218 jq programs side by side with jq 1.7 (t/jqb/cmp.py): differences are of version, or documented (no now/env/input), but for `ldexp`, which is missing and not said to be.
No third language can be chosen (js); jq and its own are there.

## O8 What every task may have: `+`
Asks: if, input, output, export (with a schema), timeout, then (continue/exit/end/name), metadata.
`08-taskbase/main.leash`: 5 tests, after the home page's try-catch example.

## O6 Schedule: `+`
Asks: every, cron, after (the last has ended), on (one / any [until] / all, with filters and correlation), read data / envelope / raw.
`06-schedule/main.leash` (4 tests), `06b-any-until/main.leash` (1 test), and for real with `leash serve`: every 2s, after 3s of a run of 2s, cron each minute, CloudEvents posted: a pair by patient, one filtered out, one sent twice, any of two, XML as it came, a batch of two.
Noted: `any ... until another event` is `one per` + `listen` in the run (the run begins with the first event, not with the list).

## O11 Call gRPC: `+`
Asks: proto (a resource), service name/host/port/authentication, method, arguments.
`11-grpc/main.leash` and for real against standin/grpc.js (HTTP/2, protobuf by hand): unary, both streams, a key, NOT_FOUND as none, INVALID_ARGUMENT, a deadline.
Not tried: TLS; a .proto kept at an address; the official gRPC library (stand-in is my own).

## O12 Call AsyncAPI: `+/-`
Asks: a document, an operation or (2.6) a channel, a server with variables, one of 19 protocols, a message with payload and headers, authentication; a subscription: a filter, consume for a time / an amount / while / until, foreach (item, index, steps, output, export).
`12-asyncapi/main.leash` (4 tests), for real with mosquitto: three of some weight, for 4s, while they are out, one message that is not of its type set aside, an order published and seen by mosquitto_sub. `12b-headers/main.leash` for real: headers out and in, correlationId, with NATS (own client), RabbitMQ, Kafka.
What decided: `protocol: enum: [ amqp, amqp1, anypointmq, googlepubsub, http, ibmmq, jms, kafka, mercure, mqtt, mqtt5, nats, pulsar, redis, sns, solace, sqs, stomp, ws ]`: of these it speaks amqp (0-9-1), kafka, mqtt, nats, and http to send only. The others are refused by the compiler (`t/proto`): "it speaks `redis`, which an `events` block does not". A bridge beside Leash is needed.
Noted: a header comes in under another name: `x-status` is read as `xstatus`, and the book does not say so. A subscription is the server's (`leash serve`); under `leash run` the message goes out at the run's end or when it parks, and nothing is heard.

## O13 Call A2A: `+/-`
Asks: an agent card (a resource) or a server, one of 11 methods, `parameters`: any object.
`13-a2a/main.leash` (2 tests) and for real with `leash serve` against standin/a2a.py, versions 1.0 and 0.3: every method of the list, a question answered in the same task, a stream, a task stopped, one that cannot be (409), one that is not there (404), called back by the agent. `13b-a2a-parameters`: a card at an address of its own; ListTasks turns the pages itself.
What decided: `parameters: type: object, additionalProperties: true, "The parameters object to send with the A2A method"`: a call takes a fixed list of inputs. `referenceTaskIds`, `extensions`, a message's own metadata cannot be said: an input of that name is sent as a data part. What does it is an `api` of its own with the JSON-RPC envelope written by hand, its errors read by hand (`13b`, workflow `any_call`).
Noted: what comes in a stream before its end is not given to the program, only how it stood at the end.

## Totals: 11 `+`, 2 `+/-`, 0 `-`
