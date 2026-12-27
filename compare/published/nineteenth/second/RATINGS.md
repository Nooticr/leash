# r4: Open Workflow Specification 1.1.0, thirteen items

Totals: 9 `+`, 4 `+/-`, 0 `-`. (leash 2.8.0, 7d74ba222)

## O1 The document: `+`
Asks: dsl version, namespace, name, semantic version, title, Markdown summary, tags (key/value), metadata (anything).
Shown: `o1/main.leash`, test "a run says what it is of"; real run, `leash runs --tag region=us`, `leash doc`, `leash trace`. `program ns.name { leash version title summary tags metadata }`; "banana" and "1.4" refused as versions; a program for a later Leash refused.
Decided: all there. A tag holds a word, a number, true/false (nested: refused, it goes in `metadata`). A name with a hyphen is refused, with a misleading message.

## O2 Input held to a schema, changed on the way in: `+`
Asks: a schema for the input of a workflow or of a task; `from`, an expression that changes/filters it.
Shown: `o2/main.leash`, 8 tests; served for real: 201, 400 with the reason before a run exists, and a step's own input that breaks its type fails the run (its kind is `other`, not `validation`).
Decided: `type T from "order.json"` as the input's type, a `let`/`jq` or the values given to `run`/`call` as the change. (What a schema cannot say: O39.)

## O9 Call HTTP: `+`
Asks: method, endpoint (fixed, templated, worked out), headers, query, body, output content/response/raw, redirect as an error or not.
Shown: `o9/main.leash` for real against `stand/web_stand.py` (PUT, PROPFIND, HEAD, maps as query and headers, cookies not tried, 404, 302 as error / as answer / whole / followed, 503 twice, a picture as a file); `o9b/main.leash`, 4 tests.
Decided: all there. `-> T`, `-> HttpReply`, `-> Text`/`-> File`; `fails 302 as ok`. Bug: a picture read as `HttpReply` comes back mangled, silently.

## O11 Call gRPC: `+`
Asks: proto (a resource at an address, with its authentication), service name/host/port/authentication, method, arguments.
Shown: `o11/main.leash`, 2 tests; for real against `stand/grpc.js`: unary, server/client/both streams, NOT_FOUND, INVALID_ARGUMENT, PERMISSION_DENIED, UNIMPLEMENTED, a deadline, key and metadata; the .proto fetched from an address with a key in `o39/a`.
Decided: all there.

## O15 Call a function: `+/-`
Asks: a named function of the workflow (any task), with named arguments; or one from a catalog at an address, for many workflows.
Shown: `o15/prog/main.leash` + `o15/catalog` (git, tags v1.0.0, v1.1.0), 3 tests, and a run for real.
Decided: own functions and functions of pure steps from a package: yes, by version or range, locked, two versions under two names. But "a package brings no tools": a function of the catalog that calls a service, a script or a program is refused until each program that reads the catalog declares that tool again; also when the program uses only OTHER functions of that catalog. Not met: `catalog` ("The definition of a resource catalog"; "The workflow's reusable catalogs") for a function whose task is a call or a run.

## O16 Do: `+`
Asks: tasks in sequence, one after the other, as one task (condition, input, output, timeout, next).
Shown: `o16/main.leash`, 5 tests (order and values, the second fails and the third is not played, a time for the block, a condition). For real: stops at the first step that fails.

## O23 Run a script: `+`
Asks: language, code here or from a resource at an address, stdin, arguments, environment; await or not; what is returned.
Shown: `o23/main.leash`, 3 tests; for real: Python and JavaScript inline and imported, stdin, args, env, exit code, a time limit, the file itself run by the machine's python3, `spawn` for not waiting; code fetched from an address with a key in `o39/a`.
Decided: all there. Arguments are a list; key/value ones go as `env` or JSON on stdin. No network in the sandbox unless hosts are named.

## O26 What a run gives back: `+`
Asks: stdout, stderr, code, all, none; await.
Shown: `o26/main.leash`, 6 tests; for real on the machine, in the sandbox and in a busybox container: `-> Text`, `-> ProcessReply` (code, output, errors), no arrow; 3 MB of output whole; killed by a signal: 137; `start_process` for not waiting.

## O31 Wait: `+`
Asks: days/hours/minutes/seconds/milliseconds; ISO 8601; an expression.
Shown: `o31/main.leash`, 6 tests; for real: killed with -9 in the middle of 6s, resumed, waited only what was left.
Decided: all there. ISO months and years (`P1M`) are refused as a duration, with why; a month is `wait until day.add_months(1)`, tested, to the day and not to the second.

## O34 Secrets: `+`
Asks: a list of names; authentications use them by name; never written down.
Shown: `o34/main.leash`: key in a header, extra header, basic (named, used twice), query, a script's environment; no value on the journal nor in the trace, though each service sent it back (also not as base64); all missing ones listed before the run; a key written in `key:` or a key's header refused.
Decided: what the schema asks. Beside it: a secret cannot be put in the body of a request (`env("X_KEY")` refused, no other form); a script with `env:` can.

## O35 Errors as things: `+/-`
Asks: type (URI), status, instance (which component it came from), title, detail; literal or worked out.
Shown: `o35/main.leash`, 3 tests: raised as `Failure { kind status code title reason }`, caught by code and status; a problem document of a service read into `code`, `status`, `title`. `o35b/main.leash`, for real.
Decided: `instance`: "A JSON Pointer used to reference the component the error originates from". `step` is the bare name of a call's result, no way to it, and it is none for a failure from `fail`, `ensure`, a wrong type and a `within` that ran out; only the journal says where. Such failures have no status or code either. The service's `detail` and `instance` are only inside the raw answer in `reason`.

## O37 Extensions: `+/-`
Asks: tasks before and after every task of a kind (call, composite, emit, for, listen, raise, run, set, switch, try, wait, all), where a condition (runtime expression) holds.
Shown: `o37/main.leash`, 3 tests, and for real.
Decided: `around` does before/after for most kinds, for every workflow of the program. Not met: `extend: raise, set, switch` (and `all` leaves them out): `around let/if/match/fail` refused. `when`: "A runtime expression": reads only `step.kind` and `step.name` as the program is read; a condition of the run is an `if` written twice, before and after `proceed`. (`on event branch.taken` / `fail.given` observes two of them, after, with log/notify/emit/a handler only.)

## O39 Schemas: `+/-`
Asks: inline or external (an address with authentication); a format, JSON by default, others by name and version.
Shown: `o39/a/main.leash`, 5 tests, schema + $ref in YAML + .proto fetched with a key; `o39/x/run.py`, `run2.py`: 50 small schemas run for real with valid and invalid values; `o39/avro`, `o39/xsd`.
Decided: "Represents the definition of a schema": one whose top is a list, a map or a text is refused as a type; a field of several forms or types is taken as any JSON; `patternProperties`, `contains`, `prefixItems`, `minProperties` not held; a required field that is no name (`first-name`) refused; `$anchor` refused. "format": only JSON Schema and .proto; Avro and XSD refused.
Silent (no line from `leash analyze`, against the book): a required field that may be null is not required; a schema under `additionalProperties` is not held; null passes for an optional text.

## Not tried for real
TLS and a private git host; gRPC over TLS; a wait of over an hour in `leash serve` (tests only); cookies; podman/nerdctl.
