# Ratings of reader r1: Open Workflow Specification 1.1.0

## O12 Call AsyncAPI: +/-
Asks for: a document (at an address, signed in to) that says the broker; a `channel` (2.6) or `operation` (3.0); a server by name, with
variables; a protocol out of 19; publish: payload and headers; subscribe: a filter, `for` a time, an `amount`, `while` or `until` an
expression; for each message its tasks, under a name and with an index, and what they give; the correlation id of what comes; sign-in.
Shown by: `o12/` (3.0, MQTT, 4 tests; for real: mosquitto, published and heard, filter + three + index; `while`), `o12b/` (2.6, RabbitMQ, for real: name and
password, headers both ways, correlation id, quiet), `o12c/` (each protocol put to the compiler).
What decided: the `protocol` enum. `pulsar`, `stomp`, `mercure`, `anypointmq` are refused ("it speaks `pulsar`, which an `events` block does not").
Also: a broker of Kafka or RabbitMQ is signed in to with a name and a password alone, not with OAuth2 (`authentication`).
All the rest is there: `events { asyncapi server send hear }`, `listen timeout … { on … until … }`.
Minor: an operation is not named by its name (`placeOrder`), but by its place; which way a message goes (action: send/receive) is not held.

## O13 Call A2A: +
Asks for: the agent by its card (an address, signed in to) or by its endpoint (signed in to); eleven methods of the protocol; any parameters.
Shown by: `o13/main.leash` (test for the task that is not there), for real against `o13/a2a.py` (0.3): all eleven methods called and read (`every_method`, `listing`),
parameters whole (`body params`), a card at an address of its own, no card at all (`a2a: "0.3"`), a wrong key (401), a task that is not there (404).
A card at one host that sends to an agent at another is refused, for the key's sake: the program then writes the agent's own address and the version.
The agent's address is one per `api`, a variable at most ("an agent is at one address, its `url`"): `server` as an expression is counted under O38.

## O14 Call MCP: +
Asks for: seven methods (list and call tools, list and get prompts, list and read resources, list templates); their parameters, whole if wanted; a version of the
protocol; a timeout; over HTTP (endpoint, sign-in, headers) or stdio (command, arguments, environment); the client's name and version.
Shown by: `o14/main.leash` (1 test), and for real against `o14/srv.py` (the official Python library, 2.3): `every_method` calls all seven over HTTP and one over stdio, and the
server says back the client's name, the version, the header, the key, the arguments and the environment it was given; `too_slow`: a timeout (`transient`) and a tool that breaks.
Not there: which tool is called cannot be worked out in the run (the page lets `parameters` be an expression); a `match` over the tools does it. `transport.options` says nothing of what it holds.

## O15 Call a function, and a catalog: +
Asks for: a function of the workflow's own (a task under a name) called with a name/value mapping; one kept elsewhere for many workflows, the catalog being an endpoint with a sign-in.
Shown by: `o15/catalog` (a git repository of three versions), `o15/desk` (own + catalog, `^1`, 1 test), `o15/other` (two versions of one function in one program, 1 test);
for real: `o15/far` fetched over HTTP behind a name and a password (git's own credentials), locked, run against a stand-in log service.
A catalog is a git repository (tag, range, commit), not any web address; its functions are written in Leash; what they reach is said by who uses them.

## O20 Listen: +
Asks for: one event, any of several, all of them; a filter on every attribute of an event and on its data; which belong together (`correlate`, with an expected value or that of the first);
`any` until a condition or until other events (one, any, all); read as data, envelope or raw; for each its tasks, with a name, an index, an output.
Shown by: `o20/main.leash` (5 tests: the wrong source, the wrong patient, the wrong pair, the end that is not yet the end), and for real: seven runs under `leash serve`, eleven CloudEvents posted
(structured and binary, one sent twice): each run ended with what it should.
Two filters on events of one type in an `all` are not `a and a` (refused): two lines of the webhook say the event as two signals, by `where`. An end is always there (`timeout`, up to 10 years).

## O25 Run a workflow: +
Asks for: another workflow by namespace, name and version (`latest` unless said), with an input held to its schema; waited for, or not.
Shown by: `o25/main.leash` (2 tests), and for real: two versions of one workflow of another repository run by one program (`at "v0.1.0"`, `at ">=0.1.0"`), and a third time by `spawn`, which
went on by itself for three seconds after the parent had ended, with a journal of its own.
The version is that of the repository (a tag), looked up by `leash fetch` and locked: `latest` is the latest as of the last fetch, not of the moment of the call. A package may keep no state of its own.

## O33 Authentication: +/-
Asks for: basic, bearer, digest, OAuth2 (authority as a template of an address, its endpoints, five grants, a client known in five ways, form or JSON, issuers held to, scopes, audiences, user and password, subject and actor),
OpenID Connect; each written in place, under a name, or from a secret; for any endpoint.
Shown by, for real against `o33/idp.py` (which checks each request): `o33/main.leash` (basic, digest, bearer, client_credentials with secret in header, form, signed with the secret, signed with a private key, a given assertion; password without
secret and with; refresh; exchange with subject and actor and an audience; two audiences; an issuer that is not one of ours refused; discovery) and `o33/two` (JSON body; authorization_code with PKCE through `leash serve`, revoked; bearer, basic, digest given to the run).
What decided:
- `authority: $ref uriTemplate`: a sign-in's address takes no part to fill in ("`issuer: "https://{shop}.i.example"` is one address, the same for every call, and nothing is filled in"), nor may it be `per tenant`.
- an endpoint takes any policy; here `digest` is refused to an MCP server and to an agent (A2A), and `oauth` to a broker of Kafka or RabbitMQ (name and password alone).
- `endpoints.introspection` has no use here: a token got by `oauth` is never asked about (the stand-in was never asked); `endpoints.revocation` is used for `account: per person` alone.
By design: a password or a token written in the program is refused (a variable, or a `Secret` the run is given).

## O35 Errors as things: +
Asks for: an error with a type (an address), a status, an instance (where it came from), a title and a detail, each a fixed text or worked out; defined once and used by name; raised, and caught by any of these fields.
Shown by: `o35/main.leash` (5 tests) and `o35/inst` (1 test: an instance the program gives itself, caught by it); for real: all seven from `leash run . all`, four of them answers of a stand-in service
(problem documents of RFC 9457 with `type`, `title`, `status`; a JSON of another form): type = `code`, status, title, detail = `reason`, instance = `path` and `at`.
An error also says one of nine kinds, always; one kept by name is an `fn` that gives a `Failure`. The `detail` of a problem document comes inside `reason` with the whole answer around it, so it is matched by `contains`.

## O37 Extensions: +
Asks for: tasks played before, after, or both, for every task of one kind (call, composite, emit, for, listen, raise, run, set, switch, try, wait) or of any kind, where a condition holds; several of them.
Shown by: `o37/main.leash` (4 tests: a pair for each kind; a condition on what the program knows; the order of two; a step before that fails keeps the step from being played), `o37/all` (an `around step`: ask, task, spawn, parallel, race,
repeat, wait, remember, let, if, notify each have both ends; its last line fails on purpose, to print them), and for real under `leash serve`: the lines a stand-in log received, in order.
`around` at the top of a program is for all its workflows. No step is a bare group (composite): the group is a `try`, a `stages`, a `parallel` or a workflow that is `run`, each of which can be stood around.
Limits met: the condition reads the step, what it is given and the workflow's inputs, not what an earlier step found (refused: "at some of the steps it stands around, it is not there yet"); the found value is made an input of a second workflow, whose `around`
reads it. A loop, a question or a listen before the step goes in a workflow the `around` runs. The step always has its own turn (`proceed` cannot stand in an `if`), short of a `fail`. What an agent calls by itself is not a step.

## O38 External resources and endpoints: +/-
Asks for: a resource kept elsewhere (a schema, a document of a service, a `.proto`, a card, a script) with a name and an endpoint; an endpoint that is an address, an address with parts to fill in (RFC 6570), an expression, or an address with its authentication; a file.
Shown by, for real against five stand-ins that each want another sign-in: `o38/main.leash`: a schema behind basic (its `$ref` came along), a script behind digest, an OpenAPI document behind OAuth2, a `.proto` behind a key, an AsyncAPI document in the open,
a schema and a text in files, fetched, locked by sha256, checked, run (a wrong key: refused with 401 and the line). `o38/addr`: parts of the address (`{account}`, `{id}` escaped, `{+path}` not), inputs in the query, a list, an address from the environment,
an address worked out by the program with a name and a password (`hosts:`), and one that is not among the hosts refused.
What decided:
- the address of a resource is written out: `openapi: DOC_URL` ("expected a string"), `type O from ORDER_SCHEMA` (refused), and `"https://s.example/{version}/order.json"` is looked for as `/%7Bversion%7D/order.json`; the page lets it be a template or an expression. It is read by `leash fetch`, not in the run.
- no address with parts, nor one worked out, for an agent (A2A: "an agent is at one address"), nor for an `events` block; a variable of the machine at most.
- of the forms of RFC 6570 only `{x}` and `{+x}`: `{?x,y}`, `{/x}`, `{x*}`, `{x:3}` … "is not one of its inputs". What they do can be had: the query takes the other inputs by itself, or the program makes the address.

## O39 Schemas: +
Asks for: the schema of an input, an output or what is kept, written in the workflow or kept elsewhere (with a sign-in), in JSON Schema by default or in another format, with a version (`{format}:{version}`); values held to it.
Shown by: `o39/app` (3 tests; four schemas: a file in JSON Schema draft 7, one written in the program in 2020-12, one of Avro, one of Protobuf), and for real under `leash serve` against a stand-in: 8 runs, a bad input answered 400 with the rule it breaks,
a bad answer of a service and a bad result failing the run where they come in. `o39/cases.py`: 132 values held to 56 schemas (drafts 4, 7, 2019-09, 2020-12: `if`, `oneOf`, `prefixItems`, `unevaluatedItems`, `$dynamicRef`, `propertyNames`, 14 formats), beside the
python library `jsonschema`: two answered wrongly (`const: null`, an integer beyond 64 bits). A schema kept elsewhere, with its sign-in: `o38/main.leash`.
Limits met: Protobuf from a file or an address only, not written in the program; no XML Schema (the page names no format but json). The draft is what `$schema` says; an unknown one is not told, and draft 3's `required: true` is passed over in silence.
A slip in a schema (`"type": "objekt"`) is taken in silence: `bugs/schema-slips`.

Totals: 8 `+` (O13, O14, O15, O20, O25, O35, O37, O39), 3 `+/-` (O12, O33, O38), 0 `-`.
