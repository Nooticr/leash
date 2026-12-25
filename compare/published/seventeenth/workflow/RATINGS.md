# The Open Workflow Specification in Leash: ratings of O1 to O39

Programs are beside this file; `./env.sh` has the way `leash` is called; `standin/` the stand-ins.

## O1 Document: +/-
Asks: dsl version, namespace, name, semantic version, title, summary (Markdown), tags, any metadata.
Shown by: `01-document.leash` (tests pass; `leash doc` writes the summary, `label:` is the title, `run_version()` the plan's fingerprint). `01a-version.leash`, `01b-program.leash`: refused.
Decided: no namespace, no semantic version, no `tags`, no `metadata` (the compiler: "`version:` is no setting of a workflow, and no step"; `program …` expected a declaration). The version is a hash the engine makes, not one the author gives; the name is the folder's.

## O2 Input: +
Asks: a schema that validates the workflow's or a task's input; `from` shapes it.
Shown by: `02-input.leash` (5 tests; and `leash run` refuses a wrong field and a broken `require` before anything runs). Types + `require` = schema; an argument / `let` = `from`; same for a nested `run`.

## O3 Use (reusable, named components): +/-
Asks: authentications, errors, extensions, functions, retries, secrets, timeouts, catalogs, each defined once and used by name.
Shown by: `03-use.leash` (functions, a retry policy shared by running one workflow; a timeout by an `fn`), `03a-named.leash` (what is refused). Secrets are variables by name; catalogs are packages.
Decided: `retries`, `errors`, `extensions`, `authentications` cannot be named and reused: "expected `import`, `let`, `agent` … found `retry`"; "`gently` is not a kind of failure". A policy is written again in each workflow (`calls { … }`), an api's key in each api.

## O4 Output: +
Asks: `schema` holds the output, `as` shapes it, for workflow and task.
Shown by: `04-output.leash` (4 tests), and `04r.leash` for real: a service that answers XML where a Pet is due fails the call.

## O5 Timeout: +
Asks: a duration after which the workflow, or any one task, times out (an error that can be caught); by name.
Shown by: `05-timeout.leash` (6 tests: `within:` on a call, `race { … } or { wait … }` on a block and on a whole workflow, what was under way is cancelled); for real `05r-timeout.leash` against a server that answers after 6 s. Name: an `fn patience() -> Int`, `within: patience() * 1s`.
Note: `budget { time: }` is not it: it counts only turns and calls, not waits.

## O6 Schedule: +/-
Asks: `every` duration, `cron`, `after` (delay after the last one ended), `on` one / any / all events, read as data / envelope / raw.
Shown by: `06-schedule.leash`, `06b-every.leash`; for real `leash serve` (cron, every 1m, at start, signals, id twice begins once).
Decided: "after": no word for it (`schedule after` refused); rebuilt by `schedule at start` + `wait` + `begin again`, which stops for good at the first run that fails (`06d-after.leash`: two runs, then none). "on … all": rebuilt with notes kept by hand (`06c-all.leash`). `every` is a minute at least ("a minute at least (1m, 15m, 6h, 1d)").

## O7 Runtime expressions: +/-
Asks: expressions evaluated at run on input/context/output, in a language chosen (`language`, default jq), mode strict/loose.
Shown by: `07-expressions.leash` (Leash's own expressions do the work of the jq), `07a-jq.leash` (refused), `07b-jq.leash` (jq as a program of the machine, through `tools cli`).
Decided: "language: The language used for writing runtime expressions": there is one, its own; no `mode`. Makes little sense for a language that is itself the expression language; rated all the same.

## O8 What every task has in common: +/-
Asks: if, input, output, export, timeout, then, metadata on each task.
Shown by: `08-taskbase.leash` (if, input, output, timeout, what later steps read), `08a-meta.leash` (refused).
Decided: no `metadata` on a step, no `then: <task>` (see O32); `export` is by scope: what is made in an `if` must be yielded out of it; a timeout stands on `call`, `task`, `ask` and waits; a `run`, a loop or any other step needs a `race` round it.

## O9 Call HTTP: +/-
Asks: method, endpoint (URI template, authentication), headers, body, query, output as raw / content / response, `redirect` (are 300-399 an error or not).
Shown by: `09-http.leash` for real against `standin/http.py` (get, put, patch, delete, form, query, body, key, fixed headers, typed content, whole reply with status), `09c-redirect.leash`, `09a-head.leash`, `09b-headers.leash`, `09d-headers.leash`.
Decided: "headers" worked out at the call: refused (fixed text or a variable, per api); `method` head/options: refused; output `response`: status, body, type, location, no headers of the reply ("HttpReply has no field `headers`"); `redirect: true`: no (a 3xx always fails, even `-> HttpReply`, even with `fails 302 as ok`); only a `get` whose whole address comes with the call follows.

## O10 Call an OpenAPI operation: +/-
Asks: an OpenAPI document (external resource), operationId, parameters, authentication, output, redirect.
Shown by: `10-openapi.leash` (the page's findPetsByStatus, declared by hand; test and for real), `10a-openapi.leash` (refused), `10b-openapi.leash` (the document imported as JSON, the operation looked up by code of my own; works for real).
Decided: "document", "operationId": not read. "an api holds `url`, `key` or `oauth` … and its `tool`s", found `openapi`. Every operation (path, method, inputs, types) is written again by hand. The book's OpenAPI is only what a program gives out (`GET /<path>/openapi.json`).

## O11 Call gRPC: -
Asks: proto (external resource), service name/host/port/authentication, method, arguments.
Searched: grpc, protobuf, proto, rpc, http2: only "A2A … not gRPC".
Shown by: `11-grpc.leash` ("a service is asked over https, not `grpc`"), `11a-grpc.leash` (no such declaration). `11b-grpc.leash`: `tools cli { allow: [grpcurl] }` passes its test, and needs a grpcurl on the machine, which here is not there.
Decided: nothing in language, server or CLI speaks gRPC or reads a proto; the whole item would be another program's (grpcurl, or an HTTP gateway). Read as "takes another program beside it" it would be +/-; I rate it `-` because that program does all of the item and Leash none.

## O12 Call AsyncAPI (publish / subscribe): -
Asks: AsyncAPI document, channel/operation, server and variables, protocol (amqp, kafka, mqtt, nats, …), message payload and headers, subscription with filter, consume (amount, for, while, until), foreach (item, at, do, output, export), authentication.
Searched: asyncapi, kafka, amqp, mqtt, rabbit, broker, nats, subscribe.
Shown by: `12a-asyncapi.leash` ("a service is asked over https, not `mqtt`"; a `signal` has no source). `12-asyncapi.leash` (tests): once a bridge posts the messages to `POST /signals`, filter, amount, until and a time are said with `wait for signal` in a loop.
Decided: no document read; no protocol of a broker spoken. NATS is there only between members of one workspace, on subjects of Leash's own. Publishing and subscribing are both the bridge's. (`http` alone of the listed protocols can be served, by an `api` and a `webhook`.)

## O13 Call an A2A agent: +/-
Asks: agentCard, server, one of 11 methods (message/send, message/stream, tasks/get, list, cancel, resubscribe, pushNotificationConfig ×4, getAuthenticatedExtendedCard), its parameters.
Shown by: `13-a2a.leash` (tests; for real through `standin/proxy.py` to `leash serve 13s`: the card found, SendMessage, then GetTask till it ended), `by_hand` in it: other methods as JSON-RPC in an api of my own.
Decided: of "method", only the sending of one message (and the polling after it) is the language's; the message's own parts are the engine's, not the program's; streaming, list, resubscribe, push notifications: by hand or not at all.

## O14 Call MCP: +/-
Asks: protocolVersion, method (tools/list, tools/call, prompts/list, prompts/get, resources/list, resources/read, resources/templates/list), parameters, timeout, transport http (endpoint, headers) or stdio (command, arguments, environment), client name and version.
Shown by: `14-mcp.leash` (test; for real against `standin/mcp.py` over HTTP and over stdio: tools/call, isError, resources/read by template). `14a-mcp.leash`: refused.
Decided: `prompts/list`, `prompts/get`: "Leash does not read them" (book); `tools/list`, `resources/list`, `resources/templates/list` not to be had by a program; `client`, `protocolVersion` are the engine's; stdio `environment` takes names of the machine's variables, no values.

## O15 Call a function: +
Asks: call by name a function defined by the workflow, or one of a catalog (its endpoint), with arguments.
Shown by: `15/main.leash` with `15lib` (a git repository of mine; `leash fetch`, `^1.0` takes v1.1.0, `packages.lock`): an own `fn`, an own `workflow`, a packaged workflow and a packaged `fn`; a wrong argument name is refused at check.

## O16 Do (steps one after the other): +
Asks: a list of tasks in order, each reading what came before; a failure ends the list.
Shown by: `16-do.leash` (2 tests).

## O17 Fork: +
Asks: `branches` side by side; `compete: true`: one winner sets the output.
Shown by: `17-fork.leash` (the page's nurse and doctor: 3 tests, with time).
Note: the winner is the doctor, but the run goes on only when the nurse's call is answered too: "a call that acts, already sent … is waited for". With `reads` or a `get` it is not.

## O18 Emit: +/-
Asks: emit an event with its properties (type, source, subject, time, … data), for whoever listens.
Shown by: `18-emit.leash` (the page's order placed; test, and for real: the listener's run begun), `18a-emit.leash` (refused).
Decided: "with: … source, type, subject": an `emit` takes the value alone; id, moment and sender are the engine's. It is heard by the program and its workspace only: no event leaves for a bus, a broker or a CloudEvents sink but by an `api` post written by hand.

## O19 For: +
Asks: `each`, `in`, `at` (the index), `while`, `do`.
Shown by: `19-for.leash` (the page's check-up: stops at the first pet with no vet; a failure ends the loop).

## O20 Listen: +/-
Asks: to all / any (until a condition, or until other events) / one; filter on type, source, id, subject, time, data…; correlate from/expect; read data / envelope / raw; foreach (item, at, do, output, export).
Shown by: `20-listen.leash` (4 tests: the page's temperature and bpm, in any order; correlated though it came first; any; until another signal).
Decided: "read: envelope, raw" and a filter on the event's attributes: a `wait for signal` gives the value alone (`20a-envelope.leash`: "`received` is read before anything produces it"); only a workflow begun by the signal knows id, at, by. `foreach … until` an event is rebuilt from `race`, `repeat until false` and a note.

## O21 Raise: +/-
Asks: raise an error with type (URI), status, title, detail, instance, written there or by name.
Shown by: `21-raise.leash` (raised, ends the run; caught outside); `21a-raise.leash`, `21b-raise.leash`: refused.
Decided: `fail` takes words only: "type", "status" (both required by the schema), "title", "instance" have no place, nor a kind, nor a name defined once.

## O22 Run a container: +/-
Asks: image, name, command, ports, volumes, environment, stdin, arguments, lifetime (always / never / eventually after …), pullPolicy.
Shown by: `22-container.leash` (`tools box { allow: [docker] }`, every option an argument; 3 tests; for real it reaches the docker client, whose daemon is not running here), `22a-container.leash` (no such declaration).
Decided: no container of the language's own; its docker is a program like any other, given a list of texts. "stdin": a listed program takes `args` only. "lifetime: eventually, after": rebuilt with `wait` and `docker rm`.

## O23 Run a script: +/-
Asks: language, code or source (external resource), stdin, arguments, environment.
Shown by: `23-script.leash` (the page's console.log for real in the sandbox with `run_js`; `run_python`; a script that fails; `scripts/hello.js` with node and arguments).
Decided: "stdin": none; "environment": no values of the program's (names of the machine's variables only, and only for listed programs, none in the sandbox); "arguments" of `run_js` are written into the code (`.to_json`); "source" is a file beside the program, not a URI; the engine brings js, python, bash, any other must be on the machine.

## O24 Run a shell command: +/-
Asks: command, stdin, arguments, directory, environment.
Shown by: `24-shell.leash` (tests; for real: `ls`, a here-document, `$GREETING` handed through), `24a-stdin.leash`: "`call wc` takes no `stdin` (it takes: args)"; `env: [A: "x"]` refused.
Decided: "stdin" (a here-document of my own in `run_shell`), "environment" with values. The directory is fixed per set (`root:`), or per call for `run_shell(folder:)`.

## O25 Run a workflow: +
Asks: namespace, name, version (default latest), input held to its schema; await true or false.
Shown by: `25-run.leash` (3 tests: waited for, its `require`, `spawn`; for real the spawned run has its own journal), `25b/main.leash` (two versions of one workflow, from a package at v1.0.0 and at v1.1.0, side by side), `25a-run.leash` (no `at` on `run` itself).
Note: the version is chosen in a `package` line and fixed by `leash fetch`, not at the run. A package brings no tools and no state: the program must declare those its workflows use.

## O26 What a process gives back: +/-
Asks: return stdout (default) / stderr / code / all / none.
Shown by: `24-shell.leash` for real: `errors` (stdout only: what a listed program wrote on its error output is dropped when it succeeds), `errors_sh` (`run_shell`: both in one text), `code` (a non-zero code fails the call, and stands only in the words of the failure), `all` (rebuilt: a script that writes the three as JSON).
Decided: "stderr", "code", "all": no such answer; none = a call with no `->`.

## O27 Set: +
Asks: set data (an object of values and expressions), or an expression as a whole.
Shown by: `27-set.leash` (`let` of a record, of a Json, `.with`, a copy with changes).

## O28 Switch: +
Asks: cases, each with `when` and where it leads, the first that holds; a default.
Shown by: `28-switch.leash` (the page's electronic / physical / unknown; conditions; 5 tests). Where a case leads is what stands in it, not the name of a step (O32).

## O29 Try / catch: +/-
Asks: a list of tasks to try; catch errors by type, status, instance, title, detail; `as` (the error as a value), `when`, `exceptWhen`, `retry`, `do`, `then`.
Shown by: `29-try.leash` (the page's getPet: 404 caught, signal said, nothing bought; a 401 not caught; also for real), `29a-block.leash` (over several steps), `29b-filter.leash` (refused), `29c-again.leash` (a block tried again, by a loop).
Decided: over several steps, "errors.with", "when", "exceptWhen" and "retry" cannot be said: `run … { on fail … }` takes `skip` alone, so every failure is caught ("what is done here when it fails is `skip`"); the filter is there for one `call` or `task`. "as": the caught error is one text (`work(r).failed`), at most its kind beside it; its status, title, detail are not fields.

## O30 Retry policy: +/-
Asks: when / exceptWhen, delay, backoff constant / exponential / linear, limit on the number, on the time of each try, on the time of all, jitter from … to.
Shown by: `30-retry.leash` (4 tests), `30r.leash` for real against a server that fails three times in four (pauses 0.7, 2.8, 3.9 s and 1, 1, 1 s), `30a-linear.leash` (refused).
Decided: "linear" backoff: none (`by N` multiplies); "jitter: from, to": `jitter` takes up to half off, no range; "limit.duration" of all tries: a `race` with a `wait` round it; no policy by name (O3).

## O31 Wait: +
Asks: a duration, written or worked out, from milliseconds to days.
Shown by: `31-wait.leash` (6 tests; 500 ms and a parked day for real). An ISO 8601 text ("PT15M") that comes as data is not read as a duration (`31a-iso.leash`); a number with its unit is.

## O32 Flow directive: +/-
Asks: `continue`, `exit`, `end`, or the name of the task to go to next.
Shown by: `32-flow.leash` (continue, break, return; going back rebuilt as `repeat … until`), `32a-goto.leash` (refused).
Decided: a task name as the next step: no jump, forward or back; the order must be written with `if`, `match`, `repeat`.

## O33 Authentication: +/-
Asks: basic, bearer, digest, OAuth2 (grants authorization_code, client_credentials, password, refresh_token, token-exchange; client id, secret, assertion, five ways to authenticate it; request encoding, issuers, scopes, audiences, subject, actor; endpoints), OpenID Connect; each from a secret.
Shown by: `33-auth.leash` for real against `standin/oauth.py`: bearer; client credentials with scopes, the token kept, and asked again after a 401; a refresh token; basic, with the whole `Basic …` put in the variable by hand. `33a-auth.leash`: `basic`, `digest`, `grant: password` refused.
Decided: "digest": none; "basic": username and password must be encoded by hand into one variable; OAuth2 has 2 of the 5 grants, no subject / actor (token exchange), no assertion, no choice of `authentication` or encoding; "oidc": no discovery from an authority. (The compiler names a `resource` in `oauth` that the book does not have.)

## O34 Secrets: +
Asks: secrets named by the program, supplied from outside, used where an authentication needs them, never written down.
Shown by: `34-secrets.leash` for real (without the variable nothing begins; with it the service is sent it, and an answer that says it back stands in the journal as `[secret:SECOND_TOKEN]`), `34a-secrets.leash` (a key in quotes refused; a key read by `env()` refused).

## O35 Errors as things: +/-
Asks: an error is an object: type (URI), status, instance (pointer to what it came from), title, detail; to be caught, kept, said on.
Shown by: `35-errors.leash` (kind, source, tool, status and reason by name in an `on fail`; also for real; a problem document read as a value by my own type from a whole reply), `35a-errors.leash`: "TaskWork has no field `status`".
Decided: outside the braces of `on fail` a failure is one text; "type", "title", "instance" do not exist, the kind is one of nine fixed ones; it cannot be bound to a name (`$error`) nor handed on.

## O36 Events as CloudEvents: +/-
Asks: id, source, type, time, subject, datacontenttype, dataschema, data, further attributes; id and source made where not given.
Shown by: `36-cloudevents.leash` (tests; for real with `leash serve`): an envelope in the body read by a type of my own; one in the headers (`event: "ce-type"  id: "ce-id"`, the same id twice begins once); one sent out by a post, built by hand. `36a-contenttype.leash`.
Decided: a signal has a name, value, id, at, by, priority: no source, subject, content type, schema. The envelope is written by hand both ways; an id in the body is not read (the same event sent twice in the structured form began two runs); going out, "the engine writes the header "Content-Type" itself" and headers are fixed, so neither of the two HTTP forms (application/cloudevents+json, `ce-…` headers) can be sent.

## O37 Extensions: +/-
Asks: for every task of a kind (call, emit, for, listen, run, set, switch, try, wait, all …), where a condition holds, a list of tasks before it and after it; defined once, reused.
Shown by: `37-extensions.leash` (hooks round every task, and at every call, also in a workflow it runs), `37a-extensions.leash` (refused).
Decided: "before / after: task list": a hook takes `log`, `notify` and a handler, no steps, and "they change nothing in the run"; `before`/`after` are for `task` and `workflow` alone, other kinds by `on event <name>`, after the fact; "when": none; "extend by name": written again in each program's top workflow.

## O38 External resources and endpoints: +/-
Asks: an address with its authentication, as text, template or expression; a named resource; `file://`; RFC 6570 templates.
Shown by: `38-resources.leash` (test and for real: `import` of a file, api with key, parts filled in and encoded, `{+path}`, an address worked out), `38a-resources.leash` (refused).
Decided: a resource elsewhere cannot be read into the program (`import "https://…"`: "No such file or directory"), only asked for in a run; an address worked out in the run carries no key ("a key goes to the one service it is for"); of the templates `{x}` and `{+x}` only (`{?a,b}` refused).

## O39 Schemas: +/-
Asks: `format` (json, or another with its version), `document` written here or `resource` kept elsewhere.
Shown by: `39-schema.leash` (4 tests; `leash serve` gives the JSON Schema of it at `GET /pet`), `39a-schema.leash` (a schema file cannot become a type: "type `Pet` is not declared").
Decided: "resource": no schema kept elsewhere is read; "format": only Leash's own types: no JSON Schema, Avro, Protobuf or XML Schema taken in; bounds, patterns, lengths are not in a type but in a `require` beside it.

# Totals
12 `+` (O2 O4 O5 O15 O16 O17 O19 O25 O27 O28 O31 O34), 25 `+/-`, 2 `-` (O11 O12).

# Wrong or misleading
1. `29c-message.leash`: the message on `run two() -> r { on fail { retry 2 … } }` proposes `repeat up to 3 until r != none { run two(...) -> part { on fail { skip } }  yield part }`, named `r`; written so: "`r` is read before anything produces it". `until part != none` works (`29c-again.leash`).
2. `01d-runversion.leash`: `return run_version()`: "no rule, `fn` or shape of an enum has that name"; `return uuid()` (`01c`) is told rightly that it is a step of its own.
3. `09a-head.leash`: `tool h() -> HttpReply head "/x"`: "an api holds `url`, `key` … and its `tool`s": the wrong word is the method, and the five there are, are not said. The same for `headers` after a path (`09b`).
4. `10b-openapi.leash`, first form: "`egress allow ["http://*"]`: at any"; done, it is refused again: a private address needs its host named.
5. `12a-asyncapi.leash`: `signal lit: Light from "kafka://…"`: "there is no `from`: every `.leash` file of the program's folder is read with it": about files, and this was no import.
6. `33a-auth.leash`: the message names `resource` in `oauth { }`; the book does not have it.
7. Any unknown word at the top: "expected `import`, `let`, `agent`, …, `test` or `eval`": the list leaves out `api`, `signal`, `queue`, `webhook`, `policy`, `notes`, `lock`, `watch`, `package`.

# Bugs
1. `bug-302b.leash`: `fails 302 as ok` is accepted and its test passes (`fails "HTTP 302 moved"`), while for real the 302 is a failure all the same; the book: "The first `fails` that matches wins over the engine's reading". `bug-302.leash`: a test may hand in an `HttpReply` of status 302, which no run can ever have.
2. `bug-302c.leash`: the same test with `fails "302 moved"` fails, while `fails "418 teapot"` with `fails 418 as ok` passes.
