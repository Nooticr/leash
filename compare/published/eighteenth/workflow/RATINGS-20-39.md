# Ratings, Open Workflow Specification 1.1.0: O20-O24, O26, O29, O30, O32, O33, O35-O39

Compiler: leash 2.8.0 (6361ee583). `./L` is the compiler with the environment the brief asks for.

## O20 Listen: `+/-`

Asked by the schema (730-757, 1550-1592, 1592-1619, 1970-1997): `to: one` event, `any` of several, `all` of them; each a filter `with` over the
event's properties (id, source, type, time, subject, datacontenttype, dataschema, data) or an expression; `correlate` (from, and expect or else the first value seen);
`any … until` a condition over what was consumed, or until another event (itself a strategy); `read` as data, envelope or raw; `foreach` (item, at, do, output, export).

File: `20-listen.leash` (8 tests pass); heard for real from outside as CloudEvents in `36-events/`.

- one, with a filter over data and source: `wait for signal … where … -> x`, `on signal`. Yes (test "one: only the event that fits").
- all, correlated: `on signal a and b where a.k == b.k within 1h` begins a run; inside a run a `parallel` of waits, where the run knows the value. Yes.
- any: a `race` of waits. Yes.
- What decided: `any … until` ("determines whether or not to continue listening"; "the event(s) to consume to stop listening") with `foreach` ("the tasks to perform for each consumed item"):
  a `repeat until` around a `race` of waits, with the list and the index kept by hand (tests "until an event of another kind", "until a condition over what has come").
  `for x in list and each signal s … until …` is near it, but takes one signal, needs a first item (with none it ends at once: last test), and ends when no item is under way.
- Also missing: `correlate` without `expect` inside a run already begun (`wait for signal a and b` is no form: `tmp/a.leash`); a filter on, or a reading of, `datacontenttype` and `dataschema` (`Received` has no such field: `tmp/c.leash`); `read: raw`.

## O21 Raise an error: `+/-`

Asked (760-785, 1393-1440): raise an error defined in place, or one kept under a name; `type` (a URI), `status`, `instance`, `title`, `detail`, each fixed or worked out; it propagates until something catches it.

File: `21-raise.leash` (3 tests pass; the page's own example `raise-not-implemented` is the first).

- `fail Failure { kind, code, status, step, reason }`: type in `code`, status in `status`, instance in `step`, detail in `reason`; an `fn` keeps one under a name and is given the detail; `fail … as validation code "…"` is the short form. It goes up through workflows and is read, or raised again, whole. Hooks and `notify` read it.
- What decided: the page's example raises an error with `title: Not Implemented` and a `detail` of its own. `Failure` has one text, `reason`: "Failure has no field `title` (it has: kind, reason, status, code, tool, step)" (`tmp/f2.leash`). Both go into one sentence, or the title is lost. All else is there.

## O29 Try and catch: `+/-`

Asked (1026-1079, 1441-1461): `try` tasks; `catch` with `errors.with` (type, status, instance, title, detail), `as` a name, `when`, `exceptWhen`, `retry` (a policy or its name), `do` tasks, `then`.

File: `29-try.leash` (11 tests pass; the page's own example is `buy`). What the engine makes of a 404, a 422 with a problem document, a time-out, an `ensure`, a bad index: played for real, `tmp/g1.leash` against `standin.py`.

- `try { … } on fail <kind> when <condition> { retry …  skip }`, then `let error = work(x).failure` and the steps to play in its stead. By type (`failure_code == "https://…"`), by status, by words, all but (`when !(…)`), the name, a retry, a policy with a name, steps instead, where to go on (`return`, or after the block). What is not caught goes on up as it was.
- What decided, and it is small: "instance: if present, means this value should be used for filtering". A condition cannot read which step failed: `failure_step`: "nothing by that name exists here" (`tmp/g2.leash`), although the caught `Failure` has `step`. So it is caught, looked at and raised again (workflow `only_from`), and a `retry` for one step's failures alone cannot be said. `title` does not exist (O35).

## O30 Retry policy: `+/-`

Asked (1707-1786): `when`, `exceptWhen`; `delay`; backoff constant, exponential, linear; `limit.attempt.count`, `limit.attempt.duration`, `limit.duration`; `jitter` from, to; durations written or worked out (1358).

File: `30-retry.leash` (2 tests pass), and `main` played for real against `standin.py`. Seconds between the requests that arrived:
exponential `backoff 200ms by 3`: 0.20, 0.60, 1.81; linear `200ms plus 300ms`: 0.25, 0.50, 0.80; constant `300ms by 1`: 0.35, 0.30, 0.31; `jitter 200ms to 900ms` over 100ms: 0.93, 0.66, 0.97; `retry for 2s`: 4 requests, then given up; `within: 1s` for each try: given up at 1.0 twice; a 422 under `when failure_status != "422"`: 1 request.

- When and when not, all three backoffs, the number, the time in all, the jitter, a policy with a name (`failures patient`): all said directly.
- What decided: (1) "The maximum duration for each retry attempt" holds for a `call` or a `task` (`within:`), not for a `try` of several steps nor for a `run`: "expected a step …, found `within`" (`tmp/r2`, `r3`, `r4`, `r8`); a `race` with a `wait` and a `fail` inside the `try` is written in its place (`two_steps`), and a call that acts is waited for all the same.
  (2) `delay`, the jitter and the time in all cannot be worked out: "`backoff` takes a duration of 10ms or more" for `backoff n * 1s`, and `wait n * 1s` is refused in an `on fail` (`tmp/r1`, `r5`, `r7`), where the schema's duration may be an expression. `within:` can, and takes 1 second at least.

## O35 Errors as things: `+/-`

Asked (1393-1440): `type` a URI, `status`, `instance` (a JSON pointer to what it came from), `title`, `detail`.

File: `35-errors.leash` (1 test; `main` played for real: a service answers 422 with a problem document).

- `Failure { kind, reason, status, code, tool, step }`: the engine reads the document's `type` into `code` and its status; `step` is the step it came from (its name, not a pointer; a program may write a pointer there).
- What decided: "title: A short, human-readable summary of the error" apart from "detail: A human-readable explanation specific to this occurrence". There is one text, and for a service's error it is the whole raw answer with the address before it. A type of the program's own holds all five (`as_problem`), but is not what `fail` raises nor what `work(x).failure` gives.
- Found on the way: a program that declares its own `type Failure` may `fail` with it, compiles, and fails with an empty reason (`bugs/own-failure-type.leash`).

## O22 Run a container: `+/-`

Asked (812-865, 1838-1863): image, name, command, arguments, ports, volumes, environment, stdin, pull policy, lifetime (`cleanup` always, never, eventually `after` so long); waited for or not; what it gives back.

File: `22-container/main.leash` (2 tests), and `main` played for real against a `dockerd` of my own with a local image (no registry): the page's example (an image and nothing more), then name, command, arguments, environment, stdin, a volume, pull never, `--rm` and kept, code and both outputs apart, an image that is not there (code 125). Ports are only in the test (that daemon had no network).

- The machine's `docker` is a program of the machine (`tools machine { allow: [docker] }`, `call docker(args: ["run", "--rm", "fake-image:1"])`), read as a `ProcessReply`. That a container needs a container engine, the page takes for granted.
- What decided: Leash knows nothing of a container. "ports", "volumes", "environment", "pullPolicy" (whose words are not docker's) are put into docker's command line by a function of the program (`argv`); `lifetime: { cleanup: eventually, after: … }` is a second workflow that waits and removes (`remove`).
  And a call that passes its time leaves the container running, while the reason says "`docker` was stopped, with all it had started" (`tmp/late.leash`: 3 s after, `docker ps` still showed it up).

## O23 Run a script: `+`

Asked (866-911): code here, or `source` (a resource with its address and authentication); language; arguments; environment; stdin; waited for or not; what it gives back.

File: `23-script/main.leash` (2 tests), and `main` played for real: JavaScript written in place (the page's example), Python from a file beside the program with its input a value of the run and its answer read into a type, Python fetched with a key from `standin.py` and then run, Perl.

- `use tools { run_js, run_python, run_shell }`: `code`, `args`, `stdin`, `env`; `import "total.py" as total_py`; `call script(…) -> far` then `run_python(code: far)`. A language the engine does not bring is a program of the machine, `perl(args: ["-e", code])`. Not waited for: `spawn`.
- Worth knowing, not what the schema asks: the engine's three languages run in a sandbox (no network unless its hosts are named, 10 minutes at most); arguments go by position, by name through `env` or as JSON on `stdin`.

## O24 Run a shell command: `+`

Asked (912-945): command, stdin, arguments, directory, environment.

File: `24-shell/main.leash` (2 tests), and `main` played for real: a pipe in the machine's `bash` with arguments, stdin, variables of the call and one of the machine, in a directory the run worked out (`cd "$1"`), its code and both outputs apart; `ls` alone; `run_shell` in the sandbox in a folder that the run names.

- `tools machine { allow: [bash, ls] root: … paths: any env: [...] }`, `call bash(args: ["-c", …], env: Map { … }, stdin: …)`. For work on the machine itself take `bash`: `run_shell` is shut in a sandbox.

## O26 What a run gives back: `+`

Asked (785-800, 1864-1882): `return` stdout, stderr, code, all (code, stdout, stderr), none; `await`.

File: `26-returns.leash` (2 tests), and `main` and `not_awaited` played for real.

- `-> out: Text` is what it printed, `-> r: ProcessReply` has `code`, `output`, `errors`; no `->` is nothing. `spawn` does not wait (0.03 s for a job of 1 s, which went on to its end); `start` and `await` wait later.

## O32 What comes next: `+/-`

Asked (1093-1101; `then` of taskBase, of a switch case, of a catch): `continue`, `exit` (leave this block), `end` (the workflow), or the name of any task.

File: `32-flow.leash` (6 tests; the page's `switch-example` is `process`).

- Go on: the order of the text. End: `return` from anywhere, a loop or a branch included. Leave a block: `return` in a workflow written inside the workflow, `break` and `continue` in a loop. The page's own switch, whose cases go to a task by name that then exits, is a `match` with the steps in its arms.
- What decided: "- type: string", a task by its name, forwards or back. There is no such step (`go to ship`: "expected a step (…), found `go`", `tmp/j1.leash`). Back to an earlier task, or from several places to one, is a `repeat` around a `match` on the name of the next step, kept by hand (`by_name`).

## O33 Authentication: `+/-`

Asked (1102-1357): basic, bearer, digest, each in place or from a secret; OAuth2: authority, grant (authorization_code, client_credentials, password, refresh_token, token-exchange), client (id, secret, assertion, how it proves itself: secret_basic, secret_post, secret_jwt, private_key_jwt, none), encoding of the request (form or JSON), issuers, scopes, audiences, username, password, subject, actor (token and type), endpoints (token, revocation, introspection); OpenID Connect.

File: `33-auth.leash` (1 test), and `main` played for real against `standin.py`: eleven signed calls. What arrived: Basic; Bearer; Digest (SHA-256, the answer checked by the service); client_credentials with the secret in the header, in the form, as an HS256 assertion, and as an RS256 assertion with `kid`; password; refresh_token with no secret; token-exchange with subject and actor and their types; OpenID Connect by the issuer's own document; one token asked for once and used twice.

- All of that is said directly, in a block in the place of `key:`, and every secret is the name of a variable.
- What decided, each refused by the compiler (`tmp/o2` to `o7`): grant `authorization_code` ("how it asks is known by what it holds…"; the book: "`oauth` has no page where a person signs in"); `client.assertion`, "a JWT containing a signed assertion" that one already holds; `request.encoding: application/json`; `issuers` "used to check against the issuer of generated tokens"; `audiences` as a list (one text is taken); the `revocation` and `introspection` endpoints.
  Nor can it be rebuilt: a token the program gets by itself cannot be sent, since `as header "Authorization"` "is a header the engine writes" (`tmp/h1.leash`).
- The sign-in address is a text in the program: no variable (`tmp/o11`, `o18`), though `url:` may be one; and a part to fill in is taken by the compiler and sent as it stands (`bugs/oauth-address-with-a-part.leash`: `POST /%7Brealm%7D/token`).

## O38 External resources and endpoints: `+/-`

Asked (1462-1497, 1644-1658): an endpoint is an address (with parts to fill in, RFC 6570), or an expression that gives one, with `authentication`; a resource has a name and an endpoint; a file is one too.

File: `38-resources/main.leash` (1 test), and `main` played for real against `standin.py`: parts filled in and encoded, the rest in the query, `{+path}`, a key, an address in a variable of the machine, an address worked out by the run, files brought in, with parts to fill in, and read by a name the run gives.

- What decided: "An expression based endpoint's URI" together with "The authentication policy to use": where the run works out the host, no key and no sign-in may stand: "a key goes to the one service it is for, and here the address comes with each call" (`tmp/h2`, `h5`); the host of an `api` takes no part to fill in (`tmp/h6`). A refusal on purpose, but such an endpoint cannot be said, only one `api` for each host.
- Small: of the forms of a URI template, `{x}` and `{+x}` are known; `{?a,b}` is refused (`tmp/h3`), and is not needed, since what the path does not name goes in the query.

## O36 Events as CloudEvents has them: `+/-`

Asked (1498-1549): `id`, `source` (given, or made from the workflow), `type`, `time`, `subject`, `datacontenttype`, `dataschema`, `data`, and whatever else an event carries.

File: `36-events/main.leash` (1 test); played for real: `leash serve` on 22210, called with `curl`, sending to `standin.py`. Heard whole in the body and in `ce-` headers; by its type, or any; the same event twice is one (`"duplicate": true`); one with no key is a 401; data that is XML or base64 comes as a text; a run under way took the third of three, by source, by an extension attribute and by data (O20). Sent in both forms, with `time`, `subject`, `source`, `dataschema`, an attribute of its own, and the key.

- What decided, all seen in what arrived:
  (1) `id`, "the event's unique identifier": `emit parcel_sent(o) { id: "p-A2" }` is sent as `"id": "parcel_sent/p-A2"`. An event cannot be sent under an id that the program chooses.
  (2) `datacontenttype`, "enables data to carry any type of content": what is sent is always `application/json`; one that the program gives is dropped, and in the form `headers` goes out as `ce-datacontenttype` beside `content-type: application/json`.
  (3) Of an event that is heard, `type`, `dataschema` and `datacontenttype` cannot be read: `received(x)` had `"attributes": {"region": "us"}` and nothing of the three, so with `on any` nobody knows which type came.

## O37 Extensions: `+/-`

Asked (1620-1643): `extend` (call, composite, emit, for, listen, raise, run, set, switch, try, wait, all), `when` (a condition), `before` and `after` (lists of tasks). The two pages kept here show no example of it.

File: `37-extensions.leash` (3 tests), and `main` played for real against `standin.py`: for each call of an api, in the workflow and in one it runs, the application's handler had a POST before it went and one after, with the tool, its arguments and its answer.

- What there is: `before` and `after` a `task` (a model's; a `call` is none: `before_any` never arrived) or the `workflow`, `on event tool.called | tool.returned | wait.started | …`; written once, they hold for everything inside.
- What decided: "before / after: the task(s) to execute" and "when". A hook holds `log`, `notify`, `call <handler>`, `emit` and nothing else ("expected `log`, `notify`, `emit`, `call`, …, found `if`"; "a hook's `call` names a handler, with nothing after it": `tmp/x3`, `x4`, `x6`, `x8`, `x10`), takes no condition, and "changes nothing in the run".
  Tasks of one's own, on a condition, are another run begun by `emit`, which nobody waits for (`tmp/x11.leash`), or a workflow around the call that every place has to use in its stead (`stock_told`).
- Bug on the way: `bugs/hook-emit-in-called-workflow.leash`.

## O39 Schemas: `+/-`

Asked (1787-1811): `format` (JSON Schema by default, "or another format", with its version), `document` in place, or `resource` elsewhere (a name, an address, its authentication).

File: `39-schemas/` (8 tests; `order.json` with a `$ref` into `parts.yaml`).

- What there is: a type written here with its `require`, or `type Order from "order.json"`, `from "parts.yaml#/$defs/Line"`: pattern, bounds, lengths, enum, `$ref` to another file are held to.
- What decided: "The schema's external resource": only a file beside the program. An address is taken for a file name (`tmp/sc/a1.leash`: "tmp/sc/https://shop.example/order.json: No such file or directory"). "The schema's format": JSON Schema alone; Avro, XSD and protobuf are refused (`tmp/sc/a3` to `a5`). A JSON Schema document cannot stand in the program itself (`a7`): the language's own types are there instead.
- `format: email` and `additionalProperties: false` are read and not held to, and `leash analyze`, which "says what the type cannot hold a value to", is silent on both (`bugs/schema-said-less/`).

