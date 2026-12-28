# Ratings, round 23

Compiler: round23-leash 2.8.0 (30ac1a1f8). Stand-ins in `lib/`. Env files hold made-up keys only.

## P7 model configuration: `+`
Asks (spec 327-347, 466-642): model id; provider / api provider; kind of interface (chat completions, responses); address, default when absent; key by reference; default
generation parameters of any JSON value, and others for one call; client key, client certificate and CA files for private endpoints; vLLM, Ollama; OpenAI; OCI GenAI: compartment,
on demand / dedicated, model provider (META, COHERE..), interface oci/chat/responses, conversation store, sign-in by API key profile, security-token profile, instance and resource
principal, file location; Gemini by AI Studio key, by Vertex service account (file or JSON), by the machine's default credentials.
Shown: `P07-model/main.leash` (test + real run, 9 agents, wire log `P07-model/http.log`, `https.log`): parameters nested; `responses`; variant for another call; mTLS with own CA;
OCI profile by key (keyId tenancy/user/fp), profile by session token (keyId ST$..), DEDICATED by endpoint id, responses with opc-conversation-store-id by `headers`; studio key;
Vertex by the account's file. `P07-model/cohere`: resource principal 2.2; COHERE format by model name; on a dedicated cluster `parameters: { apiFormat: "COHERE" }` does it (accepted
and right on the wire, but the book does not say so).
Not tried for real: instance principal and Google's machine credentials (they ask an address outside 127.0.0.1); documented in ch08-01 "A program on a cloud's own machine".

## P24 remote agents: `+`
Asks (1463-1504, 2031-2048): an A2A agent by its address; connection: timeout, headers, HTTPS or not, client key/cert, own CA, retry policy; session: overall timeout, poll interval, number of
tries; messages relayed back and forth; an agent of Oracle's cloud by its endpoint, its sign-in, its retries.
Shown: `P24-remote/main.leash` (4 tests) and real runs against `lib/a2a.py`: poll every 300 ms, a question answered, two 503 then done, a session over 4 s told to stop (tasks/cancel) and tried 3
more times, mTLS with own CA (`https.log`), OCI session + chat signed. A connection that goes silent apart from the session's time: only in the `api { a2a: yes  quiet: 3s }` form
(`P24-remote/quiet`); `provider: remote` refuses `quiet`, so one lost request eats the whole `timeout` there (`P24-remote/hang/run.log`: 180 s; `hang2`).
No way to switch certificate checking off (the page's `verify` is glossed "to enable HTTPS or not", which `http://` answers).

## P27 datastores: `+/-`
Asks (1549-1666, how-to): collections with a fixed schema of typed entities, nested objects; SQL; Oracle Database (TLS; wallet mTLS; tnsnames dir); PostgreSQL (user, password, url, six sslmodes, client
cert/key, CA, CRL); in-memory drop-in for development; credentials kept out.
Shown: `P27-datastores/main.leash`: 2 tests on a schema of their own in a real PostgreSQL 16 (TLS, client certificate), run twice for real (`once by` held), a constraint refused.
In memory: `given db … holds` in tests, a `sqlite:` file otherwise (`sqlite::memory:` is refused).
Not met: "OracleDatabaseDatastore … TlsOracleDatabaseConnectionConfig … MTlsOracleDatabaseConnectionConfig (wallet authentication)". `P27-datastores/oracle`: "`kind` is `postgres`, `mysql` or `sqlite`,
not `oracle`". Only by another program in between (a REST service or an MCP server before the database).

## P30 authentication: `+`
Asks (1766-1914): issuer discovery or endpoints written out (authorize, token, refresh, revoke, userinfo); client pre-registered, by metadata document, by dynamic registration (address given or found);
client auth basic / post / private_key_jwt / none; redirect address; scopes fixed or as the server says; PKCE required, S256; resource; tokens secret, per person, renewed; a confirmation before
a discovered or self-registered sign-in.
Shown: `P30-auth/main.leash` (2 tests) and a real sign-in through `leash serve` against `lib/oauth.py` (`auth.log`): four people's sign-ins (endpoints + secret in form + resource + own refresh address after
the token ran out; private_key_jwt with `pkce: required`; `client: register`; client id that is an https address), client credentials for the program, UserInfo as a tool. The page before the
sign-in names the host and warns when the program registered itself. No token in any journal.
Not there: `method: "plain"` (S256 always; the page says SHOULD S256). `issuer: discover` only checked by the compiler (it demands https outside the private network).

## P33 sensitive fields: `+`
Asks (2175-2302): what is sensitive leaves the written configuration as a reference (keys, key/cert/CA files, credentials, secret headers); it is handed over when loaded; a configuration that
already holds it inline "should" load too.
Shown: `P33-sensitive/main.leash` (test with no key set; real runs against an echoing service, `runs/`): programs hold names only, `leash plan`, `doc`, `doctor` print names; values come from the environment,
`.env`, `--env-file`; a service that echoes the key back (bearer, basic in base64, a value with quotes) leaves `[secret:NAME]` in journal, status, trace, output, error text.
The third guideline is refused on purpose (`P33-sensitive/inline`: "a key is never written in a program"); a `.env` beside the program is the nearest.
Bug: a key sent in the address (`query:`) that holds `+ / =` or a space is written in clear, percent-encoded, in the journal, `say`, status and trace when the service echoes its address
(`P33-sensitive/query-leak`), though the reference says of it "shown nowhere".

## P34 tracing: `+/-`
Asks: a tree of spans (model generation, tool, agent, sub-agent/swarm/managers, flow, node) with start/end and attributes; events in them (model request/response, a streamed piece of either a model's or a tool's
answer, tool request/response, confirmation asked/given, start/end with inputs/outputs, message added, state snapshot, exception, person asked/answered) at the time they happen; several
processors told at the start, at the end and at each event, off the critical path, that never fail the run; request ids; sensitive values left out by default, an explicit setting to unmask.
Shown: `P34-tracing/main.leash` (test; real run with `serve --trace A --trace B --trace-events yes`, two OTLP collectors of mine: `plain.jsonl`, `words.jsonl` got all 51 records each; `words.json` by `leash trace --trace-words yes`).
Run > workflow > sub-workflow > task > attempt > chat / tool / question, `gen_ai.*` attributes, settings, tokens, money, failure kind and status; nothing said is sent by default; with words the
e-mail address is `[email]`; a snapshot of the state is there with the words (`leash.state`).
Not met: "LlmGenerationRequest … Emitted when an LlmGenerationSpan starts": a model turn is told only once the model has answered (log records of `chat small` with t=0.0 got at 3.0 s; the second turn of a
task has no sign at all while it runs, neither in the live feed); "LlmGenerationStreamingChunkReceived": in no trace, only in the run's live feed (`feed.txt`, `event: token`);
"ToolExecutionStreamingChunkReceived": nowhere, a tool's progress only counts as a sign of life.

## O7 runtime expressions: `+`
Asks (163-180, 1833 and 47 uses): an expression where a value, a condition, an input, an output, a loop's list or `while`, a retry's `when`, a correlation or an address may stand; the language is named (`jq` by default);
strict or loose (is `${ }` needed); an expression that fails fails the task.
Shown: `O07-expressions/main.leash` (2 tests): jq asked in place with `.jq(r"…")`, `.jq_all`, values passed by name (`$sum`), for a filtered input, a condition, a loop's list, a retry's `when`, a match in a
`wait for signal`, a remade output; jq is read by `leash check` before the run (`wrong/`: a jq program that comes with the run is refused); a jq error fails the run. Leash's own expressions stand in the same
places. There is one language and one mode, the language's own: `evaluate.mode` has nothing to decide, since an expression and a constant are never written alike.

## S11 retrying: `+`
Asks (789-888): which errors by name, a wildcard; first wait, number (0 too), growth, longest wait, jitter; on a task, a parallel, a map; several retriers, each with its own count kept over all visits of one execution
and reset at the next; then the catch.
Shown: `S11-retry/main.leash` (5 tests; real run against a service that fails by a list, `svc.log`): waits 3 and 6 s; 3 and 4 s with `up to 4s`; jitter 1.1/2.0 s; all but a timeout: 1, 2, 4 s; the page's complex case
A, B, C, B: 1, 2, 5 s, then Z. `Retry-After` is obeyed with `wait`. Around a loop and a parallel: `S11-retry/shared` ("around a loop and a parallel"). A factor of 1.5 is taken.
Trap (reported as wrong): two errors of different status in one section do not share its count: `on fail transient, validation { retry 2 }` or `on fail when … { retry 2 }` gave 4 retries (`S11-retry/shared`: the tests
"kinds", "condition", "the page's complex one" fail), and each waits the first wait again; the book says "Each section counts its own retries". The count is shared with `fails "ErrorA" as transient` in the tool, or
in the plain `on fail` of a `try`: both used above.

## S3 timestamps: `+`
Asks (83-86): JSON strings of RFC 3339, with a capital `T`, and a capital `Z` where there is no offset; a Choice compares them, a Wait waits for them.
Shown: `S03-time/main.leash` (4 tests): `is_moment`, `is_before`, `time_until` compare moments of any offset, to the 100 µs; `wait until <moment>` (one gone by is no wait); `now()`, `started`, `later_by` write the page's form.
Looser than the page: `is_moment` also takes a small `t` or `z`, a blank for the `T` and a blank before the text; the page's "further restrictions" are one line with `matches` (`stamp` in the program).
Two moments must be compared by `time_until(b) == 0s`; `==` compares the texts. `wait until "2016-03-14T01:59:00"` (no zone, `is_moment` says no) waits all the same, in the program's zone (`S03-time/loose`); the book does not say so.

## O12 Call AsyncAPI: `+`
Asks (252; 1883-end): a document (2.6 with a channel, or 3.0 with an operation), a server by name with its variables, a protocol out of 18, an authentication; publish a payload with headers;
subscribe with a filter for a time and for a number, while, or until something holds; for each message, with its index, some tasks and an output; a correlation id.
Shown: `O12-asyncapi/main.leash` + `chat.yaml` (6 tests; real run on mosquitto, MQTT 5, name and password): operation, server variable, headers and correlation id both ways (`orders.txt`, runs `amount`, `period`,
`whiles`, `untils`); a message that does not fit the document is put aside with the reason; broker down: `sent within 5s` fails the run and nothing goes later; a wrong password is said. A 2.6 document is read (`proto/`).
`ibmmq`, `jms`, `solace` in a document are refused with the way to say it (`url: "amqp1s://…"`), which those brokers take. A subscription is the program's, declared at the top, not the task's: `listen from now` begins and ends it
for the run; it needs `leash serve`.

## O38 external resources and endpoints: `+`
Asks (1462, 1473, 1644): an endpoint is an address, a template (`{id}`, RFC 6570), an expression, or an address with its authentication, its own or a named one; an external resource has a name and an endpoint.
Shown: `O38-endpoints/main.leash` (1 test; real run and `leash fetch` against a file server that wants a key, `svc.log`): `{id}`, `{?tags*,after}`, `{&limit}`, `{+path}`, `{/parts*}` go out percent-encoded, what is none is left out;
a base address with a part; a named sign-in (`basic files`) shared; an address worked out by the run (`url: "{at}"` with `hosts:`), another host is refused; a schema (with the one it refers to) and a text at an address with
a key, a file beside the program. A document that changed is refused until `--update yes`. An address of a document is fixed before the run (or by a variable at `leash fetch`): the run itself fetches with a tool.

## control 25 cancel region: `+/-`
Asks: a set of tasks of a run is disabled, those under way or enabled are withdrawn, the rest goes on; the set need not be connected; the cancelling task may lie in the region and is then the last. Partial "if the process
model must be changed in any way".
Shown: `C25-region/main.leash` (2 tests): `stop blood, photos, exhibits` withdraws a workflow with a call under way (its `undo` and `on cancel` are played), an open question (a late answer is refused) and a task not yet
begun, in the middle of two lines of work; what comes after each goes on with `none`. `C25-region/self`: the cancelling task in the region.
Not met: "It rates as partial support if the process model must be changed in any way … in order to accommodate cancellation regions": only a named branch of a `parallel` around the cancelling step can be stopped, so each task of
the region has to be taken out of its sequence and made a branch of its own (`parallel a {A} and e after a {E} and b after e {B}`), and one inside a loop or another block is out of reach
(`C25-region/nested`: "`stop x`: no `parallel` around this step has a branch of that name").

## control 38 general synchronizing merge: `+/-`
Asks: a merge that goes on when each active branch has come or can never come any more, also in processes that are not structured, with arbitrary loops; merges before it; two merges that wait for each other do not hang.
Shown: `C38-merge/main.leash` (2 tests): figure 56, with branches by condition and the loop inside its branch: `and e after b, c` waits for both, or for the one there is, and nothing else beside it. `C38-merge/net`: paths that cross
in any way as a net: tokens are items of `for t in start and each signal token`, which ends when none is under way and none has come. Two merges that wait for each other cannot be written.
Not met: "It is able to be used in non-structured and highly concurrent processes including process models that include arbitrary looping structures": a branch cannot lead back to a place in or before another
(`C38-merge/circle`: "`go to p1` inside a block that is played for itself"); with such loops the program must write the net itself (places in a `match`, tokens as signals).

## data 29 copy in/copy out: `+/-`
Asks: a component copies values from an external source, "either within or outside the process environment", into its own space as it begins, and their final values back at completion, independent of changes meanwhile.
Partial "if there is any limitation on the data source … or if this approach to data transfer can only be used in specific situations".
Shown: `D29-copy/main.leash` (3 tests): a task with `reads: [statements(id)]` and `remembers: statements(id) { … }`: read as it begins, written once its checks passed, nothing when it fails; real run with a second
run that wrote between the two (`a.log`): the copy back is refused, the run fails, the other's words stay.
Not met: "(either within or outside the process environment)": it is so for a `memory` of the program and an agent's task. For a database, a service, a file or shared notes, or for a workflow, a loop or a person's
question, the program writes the two halves itself, a `call` or `recall` at the start and another at the end (`review_outside`), with its own check against changes meanwhile.

## Totals
`+` 9 (P7, P24, P30, P33, O7, O12, O38, S3, S11), `+/-` 5 (P27, P34, control 25, control 38, data 29), `-` 0.
