# Reader r5: Open Agent Specification 26.3.1, P21 to P35

## P21 Agent node and flow node: `+`
Asked: an agentic component as a step: it holds a conversation of several rounds, is given its inputs, gives its outputs; defined once and used in several places and flows;
a flow run that way is isolated. A flow as a step: given its inputs, gives its outputs, runs as if written there (same conversation), and has one way out for each of its ends.
- `21-nodes/main.leash`, test "the agent talks until it has its outputs, the flow branches by its end": a top-level `task` played twice by `run`, talking with the customer through a workflow
  offered as a tool until its record is whole (and past its checks); a workflow played twice, whose two ends are the shapes of an enum taken by `match`; the talk shared by a `session`, or not at all when unsaid.
- For real: `leash run --journal` + `leash answer` against a stand-in model (`21-nodes/model.log`): the third agent's request holds what the others said.
- Trap on the way: `speakers: [customer(person)]` (a talk with one person and no other agent) is accepted and never plays: `bug-1-speakers-only-a-person/main.leash`.

## P22 Catching exceptions of a subflow: `+`
Asked: a subflow run so that what it raises does not end the run: a branch of its own for the failure, the outputs' defaults, `caught_exception_info` (none when nothing failed), the subflow's
own ends otherwise; whatever raises it (tool, model, API, a guardrail); not a stop; the information kept short and safe; some classes left to go up.
- `22-catch/main.leash`, 8 tests: `run f() -> x { on fail auth { abort }  on fail { skip } }`, `work(x).failure` (kind, step, code, reason), `match` on the ends. A stop (`cancel`) is not caught, a 401 goes up,
  a mistake of the program itself (a place out of a list) is caught.
- For real: the shop is not there (nothing listens on the port): the other branch is taken.

## P23 Input and output messages: `+`
Asked: an agent's message, with placeholders, put in the conversation (OutputMessageNode); an optional message, the run stopped until the user's words come, those words given as a text and
put in the conversation as the user's (InputMessageNode).
- `23-messages/main.leash`, tests "it says, waits, and the agent knows both", "it waits": `say`, `ask visitor -> wish: Text`, and a `session` the agent reads.
- For real: `leash serve` on 23302 through the workflow's own door; the server killed (`kill -9`) while the user was thinking, begun again, both answers given, and the stand-in model was sent the four messages on their sides.
- Remark: what goes into the conversation is said by the program (`remember talk(t) {...}` after each `say` and `ask`), it does not go there by itself; `label:` of an `ask` must be there (a blank will do) and holds no value: the words with placeholders go in `show:`.

## P24 Remote agents: `+/-`
Asked: an agent at an address over A2A (message, task, polling, conversation, its questions back); its connection: timeout, headers, verify, `cert_file` and `key_file` of the client, the CA, a retry policy;
session: timeout, poll interval, most tries; any other remote agent; Oracle's agent endpoint with OCI's own sign-in (API key, session token, instance or resource principal: all signed requests).
- `24-remote/main.leash`, 2 tests, and for real against a stand-in of A2A 0.3 (`24-remote/a2a.py`, log `24-remote/a2a.log`): the card found, headers and key sent, a 503 tried again after a pause with jitter, the task polled until done,
  the second task in the same conversation (`conversation: work(quote).conversation`), its question answered by a workflow (`questions:`), one that never ends given up after `timeout: 2s` and told to stop (`tasks/cancel`).
  Over TLS with a CA of our own: refused without it, works with `SSL_CERT_FILE` (one for the whole process, not one a connection).
- Not met 1: "key_file ... Path to the client's private key file", "cert_file ... Path to the client's certificate chain file". A server that wants a client certificate answers `CertificateRequired`, and there is nowhere to say one
  (`24-remote/mtls/main.leash`: "an agent takes `provider`, ... not `cert`"; only NATS has one, by `LEASH_NATS_CERT`).
- Not met 2: "OciAgent ... adds OCI-specific authentication": `24-oci/main.leash` makes OCI's signature itself (`sign` with the private key works), and the engine will not send it: "`extra` holds "Authorization", which is not its to say as a header",
  and `connect ... with` takes no text the program made. A signing gateway beside Leash is needed.
- Poll interval: the engine's own for a `remote` agent (0.25 s, doubling to 2 s); said by the program only with `api { a2a: yes }` and `follow ... every`.

## P25 Swarm: `+/-`
Asked: a first agent who speaks with the user; one-way relationships (who may call whom); handoff `never` (ask and be answered, the first agent stays with the user), `optional` (either), `always` (only the whole
conversation, with all that was said); after a handoff the new agent speaks with the user from then on; any agentic component in it.
- `25-swarm/main.leash` (the page's doctor, dermatologist, pharmacist): "never: ..." (each agent's own `tools:` hold the workflows that ask the others: one way each), "optional: ..." (`handoffs:` beside them, the next message goes to
  whoever has the patient, `work(reply).by`), "always: ...". For real against a stand-in: the pharmacist gets all that was said, and `hand_over` (`25-swarm/model.log`).
- Not met: "Each relationship ... represents a one-way communication link from caller_agent to recipient_agent", for a handoff. `handoffs: [a, b]` is one list for whoever has the task: the pharmacist, from whom no relationship leads,
  is offered `hand_over` to the dermatologist and back to the doctor (test "a link that was never drawn is there", and the real run). Nothing narrows it: not in the agent ("whom an agent may give its work to is said in the task"),
  not by `policy for pharmacist { deny tools leash.hand_over }` ("matches no declared tool"), not by `when`. It takes a graph of one's own (`stages`, a task a desk, an enum for who is next, the history passed on by hand).
- Also: "Agents in Swarm can be any AgenticComponent": a `remote` agent cannot be handed the conversation (it can be asked, through a workflow).

## P26 Manager and workers: `+`
Asked: a manager agent (its prompt with inputs) who speaks with the user, assigns work to workers in words, waits for their reports and sums up; workers with their own prompts and tools, who cannot speak with the user; any agentic
component as manager or worker; confirmation of the refund.
- `26-managers/main.leash` (the page's customer service), tests "the manager asks, assigns, and sums up" and "a worker that fails is news for the manager, not the end": each worker is a workflow in the manager's `tools:`, described by its `///`; one of them
  is a `remote` agent; only the manager has `ask_customer`; the refund waits for the owner.

## P27 Datastores: `+/-`
Asked: collections, each with a fixed schema of its entity; one in memory for development and a relational one as a drop-in for it (Oracle over TLS and mutual TLS with a wallet; Postgres with `sslmode` disable to verify-full, client certificate and key, own root CA, revocation
list) that supports SQL; user, password, keys never written out; "enables agentic systems to store and access data".
- `27-datastore/main.leash`: "a collection is written, read, asked and cleared" (`memory ... by key`, `remember/recall where/forget`, typed, nested record) and "a query is a tool, and its rows are records" (`db` with `sql "..."`; real run on an SQLite file, an injected `' or '1'='1` finds nobody).
- `27-pg/main.leash` + `27-pg/try.sh`: for real against a Postgres 16 of my own on 23310: `sslmode=disable` ok; `require` ok once `SSL_CERT_FILE` holds the CA; `prefer` with a server of an unknown CA fails instead of going on plain;
  a row that is not the type fails the call ("Row.email: expected Text, got none").
- Not met: "store": a `db` only reads ("a query of a db reads, and begins with `select` or `with`", "`add_user` of db `shop` only reads: it is neither `once` nor `acts`"): what is to be written goes through a service or an MCP server beside it. `kind: oracle`: "`kind` is `postgres`, `mysql` or `sqlite`, not `oracle`".
  `sslmode=verify-ca/verify-full`, `sslcert`, `sslkey`, `sslrootcert`: "its connection string is not one Postgres reads: invalid value for option `sslmode`" (my database that wants a client certificate was not reachable; psql with the same string was). No revocation list. The in-memory one is no drop-in: `memory` and `db` are two constructs, with other steps.
- The book has no page on `db` at all: the word stands only in ch13-03's list of what a package brings ("its `tools`, `api`, `db` and `handlers`"); I found it by the compiler's messages.

## P28 Transforms: summaries of long messages and long conversations: `+/-`
Asked: declared on an agent, applied to its messages before its model reads them: (a) any message longer than N characters summed up by another model, with its instructions and a template for the summary; (b) the conversation once it is over N messages or N characters, the last M left as they are;
both kept in a cache in a datastore, with a greatest size, a lifetime and a name.
- `28-summary/main.leash`: "a long message is summed up once, and its summary is given again" (a task of a small model, `reuse: 7d` is the cache; `task.reused`) and "what leaves the window is in the summary, the last three turns stay" (`session ... window 3 turns summarized`, `reads: [chat(id) leaving]`, a `memory` for the summary).
  For real against a stand-in, 7 runs (`28-summary/model.log`): the fourth message sends one turn to the small model, the desk reads the summary and three turns.
- What decided: it is the program's work, not the agent's: every workflow that uses the agent writes the `if message.len > ...`, the call of the task, the call of `fold` and the reading of its memory. The book: "The engine does not decide when to summarize, and asks no model on its own".
  "max_num_messages ... threshold": how many turns wait cannot be asked (`recall chat(id) leaving -> waiting`: "says what it is called from here on ... found `leaving`"), so the small model is asked after every message, with an empty list too (seen in the log), or a count is kept by hand.
  Messages within one task (long answers of tools) are not reached at all: there the engine cuts or takes away (`context:`), no model sums up. "max_cache_size": `reuse` has a lifetime, no greatest size.

## P29 Versions, and what older ones promise: `+/-`
Asked: a program says at its top which version of the language it is written for; nothing said means the current one; an engine says which it plays; what breaks goes through a year with a notice first; patch versions add nothing.
- `29-version/main.leash`, test "it says what it is, and which Leash plays it": `program { leash: "2.7" }` played by 2.8; `other-2.9`, `other-26.3.1` ("written for Leash 2.9 or later, and this is Leash 2.8.0") and `other-1.0` ("where what it says may mean something else: once its tests pass here, write `leash: "2"`") are refused in a line. Not said = the one installed.
- Not met: "All breaking changes must go through a deprecation cycle of one year. Whenever a breaking change is introduced, a deprecation notice must be provided". The book says only that a later 2.x plays a 2.x program and that Leash 3 refuses it; it gives no notice period, `leash analyze` has no finding for a word that is to go, and nothing in the language marks a workflow or a tool of one's own as deprecated for its callers.
- Also: "create configurations with the minimum version supported by all the components": `leash: "2.0"` with words of later versions passes without a word, so a wrong minimum is found only by the older engine.

## P30 Authentication: `+/-`
Asked: a sign-in declared once and used by tools, nodes, agents: an issuer that is asked for its addresses, or each address written; the client registered beforehand (its way of proving itself), by a metadata document, or registering itself; redirect address, scopes and who chooses them, PKCE (required or not, S256 or plain),
a resource; tokens fetched, renewed, taken back, bound to a person, never shown; the person asked before anything is trusted.
- `30-auth/main.leash`, tests "the run waits for the person, and goes on", "nobody came"; for real with `leash serve` (23321), my identity provider `30-auth/idp.py` (23320) and a person played by curl (`30-auth/try.sh`, logs `idp-*.log`): discovery with a registered client; addresses written with a public client; self-registration
  (`POST /register`, then `client_id=reg-...`); PKCE S256 and `state` in each; `/token` with Basic; a token of 3 seconds renewed by `refresh_token` before the second call; `DELETE /accounts/found/ana` told `/revoke`; client credentials with `resource`. A provider whose metadata names another issuer: nobody signs in.
  Tokens stand in `runs/accounts/` alone (mode 700), in no journal, no log.
- Not met: PKCE `required: True`, "the runtime must refuse to proceed if PKCE cannot be used/verified via discovery metadata": with metadata that has no `code_challenge_methods_supported`, or only `plain`, the sign-in goes on with S256 (`try.sh with_found nopkce`, `plain`); no setting for it (`pkce: no` is unknown), no `plain`.
  `scope_policy: "use_challenge_or_supported"`: an MCP server that answers 401 with `scope="stock.read"` and a protected-resource document is never asked for either; with no `scopes:` none is asked for (`31-tls/try.sh`, `31-tls/idp.log`). So the issuer must be written, it is not found from the server.
  `registration_endpoint`: not to be written; an issuer that does not say it cannot be registered with ("does not say its `registration_endpoint`"; "has a `client: register` and no `issuer`"). `refresh_endpoint` of its own: no.
  "warn when dynamic registration will create/modify client state": the page the person sees says the host, the purpose and the scopes, not that the program registers itself, nor the address of the service it is for.

## P31 MCP transports: `+/-`
Asked: a server started as a program (command, arguments, environment, folder); SSE; streamable HTTP; headers, secret headers, a sign-in, a session's name, version and timeout, retries; each of the two remote ones with the client's certificate and key and the server's own CA.
- `31-mcp/main.leash`, test "a set is a set, whatever carries it"; for real against `31-mcp/mcp.py`: stdio (`by_stdio`: folder, arguments, `PLACE` and the token given, a variable not named is not there), streamable HTTP (`by_http`: session id, protocol 2025-06-18, headers, `client: { name version }`, two 503 answered by a third try) and SSE of 2024 (`by_sse`).
  With a sign-in: `31-tls`, `signed`.
- Not met: `key_file`, `cert_file`: there is no client certificate for a tool server. The stand-in that asks for one: "received fatal alert: CertificateRequired" (curl with the certificate is let in). `cert:`, `cert_file:`, `tls {}`: "expected `url`, `ucp`, `command`, ... not ...".
  `ca_file` for one server: only `SSL_CERT_FILE` for the whole process, "it takes the place of the machine's". `retry_policy`: a `tools` set takes no `tries` (an `api` does), the number of tries is the engine's.

## P32 Plugins: `+/-`
Asked: components that others add, new ones or variants of the ones there are (nodes, tools, models, stores), each with the name and version of its plugin, read by the SDK and executed by logic that the plugin adds to the runtime; a subtype has all of its parent's settings and adds its own.
- `32-plugin/desk/main.leash` reads the package `32-plugin/repo` (a git repository made by `32-plugin/build.sh`, three versions): test "a step, a tool, an agent and a type of the package"; `leash fetch` takes 1.3.0 for `^1.2`, writes `packages.lock` (address, commit, sha256); a changed file is refused;
  `desk2` (2.0.0, whose tool speaks to another host) is refused with the host to allow.
- Not met: "custom components ... the execution logic of the plugin component must be added in a runtime": a package is Leash alone. No new kind of step (`step weather(...)`: "expected a declaration: `use`, `import`, ..."), no new provider ("unknown provider `bedrock` (anthropic, openai, local, http or remote)"), store or trigger can be added:
  what Leash cannot say runs beside it as a service (`provider: http`, an MCP server by `command`, `handlers`) in the engine's own protocols. A package may not hold state ("`memory`, `session`, `queue`, shared `notes`, `knowledge` are refused in one"). "Variants ... with the same attributes as the parent and new ones": `agent x from y` changes settings that exist, and adds none.

## P33 Sensitive fields: `+/-`
Asked: (1) keys, secret headers, credential files are left out of what is written out, a reference stands in their place; (2) they are given when the program is loaded, a missing one fails; (3) a configuration with the key written in it loads too.
- `33-secrets/main.leash`, test "the names are enough for a test"; for real with `echo.py`, a service and a model that say every key back: the program holds `WRITER_KEY`, `SHOP_KEY`, `"X-Partner-Token": PARTNER_TOKEN`; `--env-file` (or the environment, `.env`) gives them; `leash doctor` lists the four that are MISSING and `run` does not begin without them;
  journal, `plan --format json`, `doc`, `explain`, `trace` hold none of the four values (`[secret:SHOP_KEY]` stands where the service said it back); a key the run is given is a `Secret` (`token=ANA_KEY`), in the journal as `secret:...`.
- Not met: (3) "If developers have already inlined the sensitive information into their configurations, runtimes and SDKs should allow loading these configurations too": refused, on purpose ("the key itself is never written in a program"; "`X-Api-Key` carries a key, and a key is never written in a program").
  The page's list also has `key_file`, `cert_file`, `ca_file` of a model or a tool server: no such setting (see P24, P31).
- Remark: a key that a service says back in an answer that succeeds is hidden on the journal only: the first `leash run` printed `auth Bearer shop-key-abcdef99`, and the model was sent it in its goal (`33-secrets/echo.log`); the same run read again prints `[secret:SHOP_KEY]`.

## P34 Tracing: `+/-`
Asked: a span for each thing that runs (model turn, tool, agent, swarm, manager and workers, flow, node), nested, with start and end; events in them (requests, answers, pieces of a stream, a yes asked and given, a failure, a person's answer, a message added, a snapshot); processors that are told of each span's start and end and each event,
several of them; what is sensitive masked or left out unless one says otherwise; nothing waits for a processor.
- `34-trace/main.leash`, test "it is all played"; for real (`34-trace/try.sh plain`, `words --trace-words yes`): `leash serve --trace` to a collector of my own that came up only in the middle: 21 spans in one tree (`34-trace/show.py`): run, workflow, `invoke_agent`, attempt, `chat`, `execute_tool`, the worker's workflow under the manager's tool call, the two questions with who answered,
  the failures with their status; it joins the caller's `traceparent`; the task that says `trace: no` is not in it; the collector's absence held nothing up. `GET /runs/{id}/events` gives each event as it happens; `on event task.done { call heard }` told my own service three times.
- Not met: "on_start: called when a Span starts": the collector is sent a span once, after its end; whoever wants the start reads the live feed of each run, whose words are the journal's. "span_processors=[...]": one address: of two `--trace` the last is taken, in silence. Pieces of a stream are no event of the trace.
  "Mask or omit sensitive fields by default when exporting": without `--trace-words` the trace still had what a service said in its refusal (`HTTP 404 from GET ...: {"error": "no order of ana@x.example, 4111 1111 1111 1111"}`; the page marks `exception_message` sensitive) and the arguments of the call a person was asked about
  (`leash.ask.message=Allow this call to shop.refund? {"id":"o-1"}`). With `--trace-words yes` a mask of the policy is not kept: see the bug.
- **Bug** `bug-2-trace-words-unmasked/try.sh`: the book: "What a policy masks stays masked". `mask emails before model`: the model is sent `Greet [email#1]`, the trace's `gen_ai.input.messages` says `Greet ana@x.example`.

## P35 Evaluation: `+/-`
Asked: a data set (samples with an id and any fields, from a list or a table, or distilled from traces); metrics, exact or by a model, each giving a value and details, with retries and what stands when it fails (raise, none, zero, one's own); a metric repeated, or done by several judges, brought together by a mean or another rule; what several metrics need worked out once;
an evaluator with a ceiling on what runs at once; results for each sample and metric, as data.
- `35-eval/main.leash`, test "each metric of each sample; a judge that fails gives none, and is left out"; for real against three stand-in judges: `leash run 35-eval measure samples=@data.json` gives for each sample exact 0/1, a judge three times (0.67), three judges together (0.67), how many votes, their reasons.
  `leash eval 35-eval --parallel 2 --out report.json`: the page's three samples twice each through the program: `exact 4/6 66.7% (at least 60%: met)`, the misses with their journals, cost, time, all as JSON; exit 1 under the bar.
- What decided: "a metric returns its value": a `score` of an `eval` is yes or no and reads `case` and `result` alone; a number is not one ("is 1, not true or false"), a judge cannot stand in it ("an eval takes `run`, `against`, `cases`, `times`, `answer` and `score`, found `by`"), `eval live` has "no score is a number". So the metric by a model, `RepeatMetric`,
  `EnsembleMetric`, the aggregator, `on_failure`, and the table of values are a workflow of one's own: two loops, a `mean` written by hand, a record for the row. "Distilling execution traces" into a data set: runs become tests (`leash test --from`), not cases. Several judges with a `quorum` exist, but in a task's `ensure`, where they refuse a result; they give no value to report. The ignoring of accents (`ignore_glyph`) is not in the standard texts.
- **Bug** `bug-3-score-not-checked`: a score that is a number, or names a function that does not exist, passes `check` and `analyze`; `leash eval` plays (and pays) every case first, then says so among the misses, and exits 0.

## Totals: `+` 4 (P21, P22, P23, P26), `+/-` 11, `-` 0

## Not tried for real
Oracle, MySQL, a wallet; a real identity provider, client metadata documents, signed client assertions; OCI beyond the refusal of its header; P26 as a program of its own against a model (the same shape ran for real in `34-trace`); `eval live`, `trial`, `leash score`; MCP with a `tools.lock`; gRPC or protobuf collectors.
