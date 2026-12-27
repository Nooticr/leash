# Reader r3: O28 to O39 of the Open Workflow Specification

Run each file with `../bin/leash test FILE --holes off`. Stand-in: `standin.py` (port 22400), its log `standin.22400.log`.

## O28 Switch: +
Asks for: a list of cases, each with a condition (`when`) and what comes next (`then`: continue, exit, end, a task by name); the first that holds; a default (a case with no `when`); no case holds and no default: go on.
Leash: `if / else if / else`, `match` (arms with conditions, `_`), and `stages` with `go to` for "then: a task by its name".
Shown: `28-switch.leash`, 9 tests (the page's example, first of two that hold, default, none and no default, a case that ends the workflow or leaves the loop). Run for real against the stand-in.
Decided: nothing missing.

## O29 Try and catch: +
Asks for: tasks tried; errors chosen by type, status, instance, title, detail; `when`, `exceptWhen`; the error under a name; a retry (inline or named); tasks to do instead; where to go on.
Leash: `try { } on fail [kind] [when ...] { retry ... skip }`, `work(x).failure` (kind, reason, status, code, title, tool, step), steps after it in an `if` or `match`, `go to`/`return` there.
Shown: `29-try.leash`, 20 tests: the page's example; by type (URI), title, detail, origin, "all but"; not caught goes up; retry of the whole; instead + go to; caught: division by zero, a missing item, `ensure`, `fail`, a workflow it runs, time over, a value not of its type, a bad date. For real with a problem document (`y.leash`): type, title, status read.
Decided: nothing missing (the instance is `step`/`tool`; a service's own `instance` and `detail` are only words inside `reason`).

## O30 Retry policy: +
Asks for: when, exceptWhen, delay, constant / linear / exponential backoff, limit of attempts, time of one attempt, time of all, jitter from-to; kept once and named.
Leash: `retry N for D backoff D [by N | plus D] up to D jitter D to D`, `wait D`, `when`, `within`, `failures name { }`.
Shown: `30-retry.leash`, 6 tests, and for real with the times measured at the stand-in (`gaps.py`): constant 1.0/1.0, linear 1/2/3, exponential 0.5/1/1.5 (cap), all at once 1.13/1.62/2.22 then stopped by the 6 s; each try cut at 1 s.
Decided: nothing missing. (`tries: 1` must be said in the `api`, or the engine's own six requests come on top.)

## O31 Wait: +
Asks for: a pause of days, hours, minutes, seconds, milliseconds; ISO 8601 text; worked out by an expression.
Leash: `wait 1d2h3m4s500ms`, `wait pause`, `wait d * n`, `text.to_duration`, `wait until`.
Shown: `31-wait.leash`, 9 tests; for real `w.leash`: killed in the middle of 12 s and gone on with what was left; `P2D` parked.
Decided: nothing missing in the waiting. Not met to the letter: ISO texts with months or years (`P1M`, `P1Y`), which the schema's pattern allows, are refused; a calendar month is `wait until today.add_months(1)`, or put together from the date and the hour for "a month from this moment".

## O32 What comes next: +
Asks for: go on; leave this block; end the workflow; go to a task by its name.
Leash: order; `stages` with `go to NAME(...)`, a stage with no `go to` leaves the block; `return` from anywhere; `break`, `continue`.
Shown: `32-flow.leash`, 9 tests (back, forwards over a step, inner block left alone, within a loop's item, a try, a branch; end from a loop, a try, a branch). `bad-goto.leash`: a `go to` out of a loop is refused, as the page's names too are those of one block.
Decided: nothing missing.

## O33 Authentication: +/-
Asks for: basic, bearer, digest; OAuth2 with authority, grant (authorization_code, client_credentials, password, refresh_token, token-exchange), client (id, secret, assertion; basic, post, secret_jwt, private_key_jwt, none), request as form or JSON, issuers, scopes, audiences, username and password, subject and actor token with their type, endpoints (token, revocation, introspection); OpenID Connect; each inline, by name, or from a secret. The token may be a value of the run: the home page's first example has `bearer: token: ${ .token }`.
Leash: `key`, `basic`, `digest`, `oauth { token|issuer client secret secret_in signs kid assertion refresh user password subject actor scopes audience resource body issued_by }`, `account: per person` + `connect`, named at the top of a file.
Shown, all for real at the stand-in (`showtok.py` prints what it was sent): `33-auth.leash` (15 ways, 1 test), `33b-json.leash`, `33c-issuer.leash` (a token of another issuer is refused), `33d-code.leash` (authorization_code with PKCE through the server's page, then revoked).
Decided: "token: The bearer token to use" / `${ .token }`, and "subject: The security token that represents the identity of the party on behalf of whom the request is being made": every credential is a variable of the machine. A token that comes with the run (the caller's) can be neither the bearer nor the subject; `Authorization` as an input is refused (`gap-token.leash`). Also: `events` (HTTP or broker) takes a `key` only, no oauth, basic block or digest.

## O34 Secrets: +
Asks for: secrets known by name, used where a policy names them.
Leash: `key: NAME` and the like, from the environment, `.env`, `--env-file`; `leash doctor`; refused when written in the program or read by `env()`; `[secret:NAME]` in journals.
Shown: `34-secrets.leash`: test; for real: missing ones named before the first step; key, header, a program's `env`, `sign`; the service and the program said it back, and the journal has it 0 times.
Decided: nothing missing. (A secret cannot be put in a body or in one part of a path; the token an OAuth sign-in gave is not masked when a service says it back: see Wrong.)

## O35 Errors as things: +
Asks for: type (a URI), status, instance, title, detail; kept once and named; given by expressions.
Leash: `Failure { kind reason status code title tool step }`, an `fn` that gives one, `fail <Failure>`, `fail "..." as kind code title`, `work(x).failure`.
Shown: `35-errors.leash`, 5 tests (the page's not-implemented; all parts read by who runs it; handed up as it was); for real: `GET /runs/{id}` has the whole `failure`.
Decided: nothing missing. The type is `code`, the detail `reason`, the instance `step`. The answer of an `expose`d address has the words only.

## O36 CloudEvents: +
Asks for: id, source, type, time, subject, datacontenttype, dataschema, data, other attributes; some made by the engine if not given; the same to choose events by.
Leash: `emit s(v) { id source type subject time attributes }`, `events`, `webhook from cloudevents`, `received(x)`.
Shown: `36-events.leash`, 2 tests; for real: sent whole with every attribute, XML data, default source; heard structured, binary, batch, a duplicate once, filtered on data, on type, on source.
Decided: nothing missing.

## O37 Extensions: +/-
Asks for: `extend` call, composite, emit, for, listen, raise, run, set, switch, try, wait, all; `when`; tasks before; tasks after.
Leash: `around <kinds> when ... { ... proceed ... }`, at the top of the program or in a workflow; an `if` inside for a condition of the run.
Shown: `37-around.leash`, 3 tests (call, emit, for, try, listen, stages, run; a condition at run time), `37b-wait.leash`, 2 tests (`step`, and what it leaves out).
Decided: "enum: [ ... raise, ... set, switch ... all ]": there is no `around` for `fail`, `let`, `if` or `match`, and `around step` passes over them. And `around wait` or `around step` breaks every `listen` of the program (bug-around-wait.leash).

## O38 External resources and endpoints: +/-
Asks for: a resource with a name and an endpoint; an endpoint as an address, one with parts to fill in, one worked out, or one with an authentication policy (any of the five, inline or by name).
Leash: `type from "https://"`, `import "https://" as name`, `openapi:`, `proto:`, `asyncapi:`, files; `leash fetch --key HOST=VAR`; `url: "https://{a}..."`, paths `{x}`, `{+x}`, `Url` inputs, `hosts:` with a key.
Shown: `o38/` (2 tests; fetched for real with a key: schema, its `$ref`, a text, an OpenAPI document; a changed document is refused), `38-endpoints.leash` for real (path, query, `{+more}`, account in the url, address of the run with bearer and basic; a host that is not allowed is refused).
Decided: `externalResource.endpoint.authentication: referenceableAuthenticationPolicy`: a document is fetched with a bearer or a ready-made `Basic ...` header only, said on the command line; digest, OAuth2 and OpenID Connect are not to be had for it (`o38b/`: 401).

## O39 Schemas: +/-
Asks for: a schema written here or at a resource; its format (json by default, any other with a version).
Leash: `type X { ... require }`, `type X from r"""..."""`, `from "file.json#/place"`, YAML, an address, `.proto#Message`.
Shown: `39-schemas.leash`, 6 tests; `o39/try.py`: 55 cases, each with a good and a bad value.
Decided: "format: The schema's format": JSON Schema and protobuf only (no Avro, no XSD). And of JSON Schema: `contains`, `prefixItems`, `patternProperties`, `min/maxProperties`, `anyOf`/`oneOf` of plain values, several types in one, look-ahead patterns are read and not held to; a schema that is an array or a text at its root is refused.

Totals: 8 `+`, 4 `+/-`, 0 `-`.
