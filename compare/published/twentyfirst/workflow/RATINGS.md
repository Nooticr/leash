# Ratings: Open Workflow 1.1.0 (`workflow.yaml`) and Amazon States Language (`states-language.txt`) in Leash

`leash test <file> --holes off` plays the tests; `real-*.py` play the real runs, against `standin.py` (port 30300) and the brokers of the machine.

| Item | Rating | Item | Rating |
|---|---|---|---|
| O12 Call AsyncAPI | +/- | S4 Data | +/- |
| O13 Call A2A | + | S7 Expressions | + |
| O20 Listen | + | S11 Retrying | + |
| O29 Try and catch | + | S22 Map state | + |
| O30 Retry policy | + | S25 Batching items | + |
| O33 Authentication | + | S29 Tolerated failures | +/- |
| O37 Extensions | + | S31 Functions | +/- |
| O38 External resources, endpoints | +/- | | |

10 `+`, 5 `+/-`, 0 `-`.

## O12 Call AsyncAPI: +/-

Asks for: a document (AsyncAPI 2.6 channel, 3 operation); a server by name with variables; a protocol of nineteen; a message with payload and headers; a subscription with a filter, `consume` for a time together with an amount, a while or an until; foreach with item, index, do, output; authentication. A task that fails faults, and can be caught.
Searched: asyncapi, broker, events, hear, operation, protocol, correlation, jms, solace, ibm mq, refused.
Shown by: `O12-asyncapi/main.leash`, 5 tests ("two that fit, and no third", "for so long, and no longer", "while they weigh one", "until one is lost"); `real-O12-mqtt.py` (document, server variables, operation, headers, message without a needed field refused); `real-O12-brokers.py` (there and back over NATS, AMQP 0-9-1, AMQP 1.0, Kafka, Redis streams, Redis channels, STOMP, Pulsar, SQS, Pub/Sub, MQTT), `brokers/ws2.leash` (WebSocket feed). `try/a26` holds a block to a 2.6 document.
Not met:
- `protocol: enum: [ ..., ibmmq, jms, ..., solace, ... ]`: refused by the compiler ("`solace` does not say how it is spoken to: `url:` of the block does, with a protocol that the broker takes"; `url: jms://...`: "is none: a broker's address begins with ..."). `try/solace`.
- "publish" as a task that may fail: the run hears `published` with the broker down (`brokers/down.leash`); `try` around the `emit` catches nothing. The engine goes on trying.
- "subscribe" to a queue where messages wait: the server takes them all as they come, whether a run listens or not, and a run begun afterwards gets none (`real-O12-queue.py`: three waiting, then the run: `[]`; the run, then three: all three).

## O13 Call A2A: +

Asks for: the agent by its card (an address with its authentication) or its server; eleven methods; parameters as an object or worked out.
Searched: a2a, agent card, rpc, push, call_back.
Shown by: `O13-a2a/main.leash` (all eleven, by the page's names; parameters whole; the card at an address of its own; an agent that has no card: `try/a2a-nocard.leash`), 2 tests; `real-O13.py` plays each method against stand-ins of 0.3 and 1.0, with a task that is not there (404) and a notification that wakes the run.
Beside: the reference says `ListTasks` is "not in 0.3"; it was sent as `tasks/list` and read.

## O20 Listen: +

Asks for: one, any, all; a filter on id, source, type, time, subject, content type, schema, any attribute and data, by a value or an expression; correlation with something expected, or with what the first event said; until a condition, or one, any or all of other events; the data, the envelope or the raw event; do something with each, its index, what it gives.
Searched: listen, wait for signal, received, cloudevents, until, correlate, round.
Shown by: `O20-listen/main.leash`, 10 tests, with one that nothing comes; `real-O20.py` serves it and posts CloudEvents, five runs at once, each waking for its own.
Beside: several events with an "all" are `wait for signal a and b and c`; the index is `round`, from 1.

## O29 Try and catch: +

Asks for: errors by type, status, title, detail, instance; `when`, `exceptWhen`; the error under a name; a retry, inline or by name; steps instead; where to go on.
Shown by: `O29-try-catch.leash`, 8 tests; `real-fail.py` (what is read of a problem document sent by a real service).

## O30 Retry policy: +

Asks for: when, exceptWhen; delay; constant, linear, exponential; a limit of attempts, of a time for one and for all; jitter from-to.
Shown by: `O30-retry-policy.leash`, 5 tests; `real-O30.py`, the seconds between calls: constant 1, 1, 1; linear 1, 2, 3; exponential 0.5, 1, 2; one second for each try; three seconds in all, stopped after two; jitter within 1-2 s and 2-4 s.
Beside: the number after `retry` is written out; it cannot be worked out (the page has an integer there).

## O33 Authentication: +

Asks for: basic, bearer, digest; OAuth2 with authority, grants authorization_code, client_credentials, password, refresh_token, token-exchange, five ways for the client to say who it is, form or JSON, issuers, scopes, audiences, name and password, subject and actor with their kinds, the addresses of the endpoints; OpenID Connect; each from a secret; a policy with a name.
Searched: oauth, issuer, secret_in, signs, assertion, subject, actor, audience, issued_by, account: per person, revoke, introspect, per run.
Shown by: `O33-auth/main.leash`, 3 tests (one who does not sign in, a token of another issuer); `real-O33.py` with what the sign-in received in `real-O33.out`: all grants, `client_secret_post`, `_basic`, `_jwt`, `private_key_jwt`, none, two audiences in JSON, a realm in the address, subject and actor, a person signing in through `/connect` and `/connected` with PKCE, the token taken back.
Beside: a password in the program is refused, it is always a secret. The word OpenID Connect is not in the book: it is `issuer:`. Asking an introspection endpoint is for those who call a Leash program (`introspect:`), not for a token it was given.

## O37 Extensions: +

Asks for: a kind of task out of thirteen or all; when; before; after.
Searched: around, extension, before, after, hook, proceed.
Shown by: `O37-extensions.leash`, 7 tests: each kind (composite as `parallel`, set as `let`, switch as `if`/`match`, raise as `fail`), a condition on the task's input and on the run's context, before that fails, a task that fails and has no after.
Beside: a `task`, a question or a loop before or after goes in a workflow that is `run`; `proceed` cannot stand in an `if`, so a step is kept from being played only by failing.

## O38 External resources and endpoints: +/-

Asks for: a resource with a name at an endpoint; an endpoint as an address, one with parts to fill in, or an expression, with its authentication.
Searched: fetch, documents, openapi, hosts, Url, egress, address, template.
Shown by: `O38-resources/main.leash`, 2 tests; `real-O38.py`: a schema with the schema it names, a text and an OpenAPI document fetched with a sign-in, a changed document refused, a file, `{?state,tags*}`, `{+path}`, a part of the base address, a whole address worked out in the run with its key.
Not met: "ExpressionEndpointURI ... An expression based endpoint's URI", for a resource (`externalResource.endpoint`): `openapi: ".../{version}/openapi.json"` gives "a document is read before the program runs, so what its address leaves open is the NAME of a variable that `leash fetch` reads" (`try/doc-run.leash`). A document can be read in the run as data, not used as the contract of a call or a type.

## S4 Data: +/-

Asks for: any JSON into the first state, from each to the next, and out; `{}` when nothing is given; a number, a text, a boolean alone; numbers as JavaScript has them.
Shown by: `S04-data.leash`, 4 tests, and real runs: 1.7976931348623157e308, 5e-324, 12345678901234567890, -0.0 go through as they are.
Not met: "Numbers in JSON generally conform to JavaScript semantics, typically corresponding to double-precision IEEE-854 values": to work with one, it is read as a `Number` of 15 digits under 1e15. 6.02e23 fails the run ("6.02e+23 is too large a Number"), in jq too; 1.5e-20 is read as 0 with no word (`try/num.leash`). Whole numbers are right as `Int` at least to 9007199254740991.

## S7 Expressions: +

Asks for: expressions in arguments, output, variables, waits, limits; functions of one's own; input, result, error, context; type error, wrong type, wrong value, no result, each an error that can be retried and caught.
Shown by: `S07-expressions.leash`, 13 tests.
Beside: `.at("x")` of a field that is not there gives none, not an error, until a type wants it. The number range is that of S4.

## S11 Retrying: +

Asks for: retriers in order, each with its errors, first wait, number, rate, longest wait, jitter, its own count; the defaults; not retried where 0; `States.ALL`.
Shown by: `S11-retry.leash`, 5 tests; `real-S11.py`: 3, 6; 3, 4 (capped); defaults 1, 2, 4; two retriers 1, 2, 5, then the error; rate 1.5: 2, 3, 4.5, 6.8.

## S22 Map state: +

Asks for: a list, or one worked out; what each is given, with its index and value; results in the order of the list; an empty list gives an empty list; a failure ends it all, and can be retried and caught.
Shown by: `S22-map.leash`, 5 tests; `try/map-real.leash` (three at once, answers out of order, results in order).
Beside: `parallel` takes 1 to 1000; there is no "no limit" (0 is refused).

## S25 Batching items: +

Asks for: at most so many, at most so many bytes, both, given or worked out; something that goes with each batch.
Shown by: `S25-batches.leash`, 6 tests (`chunks`, `chunks_by_bytes`; 0 and -1 fail).
Beside: one item larger than the limit is a batch by itself, and nothing is said.

## S29 Tolerated failures: +/-

Asks for: a number, a percentage between 0 and 100, both, given or worked out; it fails when more than so many failed.
Shown by: `S29-tolerance.leash`, 10 tests.
Not met: `trip p% of all` stops at p%, not above it. "A \"ToleratedFailurePercentage\" value of 100 means the interpreter will continue starting iterations even if all items fail": `trip 100% of all` fails when all do. "Its default value is zero, which means the Map State will fail if any (i.e. more than 0%) of its items fail": 0 is refused in the run, also when nothing failed. 20% of ten stops at the second failure, where the page stops at the third. It is right when worked out by hand: `trip (min(most, items.len * p / 100) + 1) in all`.

## S31 Functions: +/-

Asks for: Base64 both ways, five hashes, a shallow merge, a random number between two with a seed, a sum, splitting, a version 4 UUID.
Shown by: `S31-functions.leash`, 8 tests.
Not met: "return a version 4 universally unique identifier (v4 UUID) generated using random numbers": `uuid()` is of version 7, which begins with the time; `uuid(4)` is refused. A version 4 takes code of one's own.
