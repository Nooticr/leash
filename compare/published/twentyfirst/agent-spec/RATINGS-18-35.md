# P18-P35 of the Open Agent Specification 26.3.1, in Leash 2.8.0 (910ad1750)

Rated from the book. `test` = `leash test`, no network; `real` = `leash run` / `serve` / `eval` / `trace` against stand-ins on 127.0.0.1 (`standin/`).

## P18 Parallel flows: `+`
Asked: several flows at once, all waited for; inputs of one name merged if of one type, refused if not; outputs of one name refused; one next step; no order promised; what not to do inside: questions to the user, writes to shared state ("take special precautions ... avoid").
- `18-parallel/main.leash`: "all four are there when the message is written", "one that fails fails the whole, and no message is written". Real: four calls of 1 s in 1.0 s.
- Refused by the compiler: `refused/18-same-output`, `18-type`, `18-reads-other`.
- `18b-parallel-care.leash`: a question in a branch holds no other branch; `+=` adds up. Two plain writes of one note fail the real run (never a silent loss).
- Bug beside it: the test "two writes side by side" passes and every real run fails; `check` and `analyze` say nothing, even in `refused/18-direct-clash.leash`.

## P19 Map and parallel map, reducers: `+`
Asked: a flow for each item; lists of one length iterated together, else an error; a scalar is shared; reducers append (default), sum, average, max, min per output, numbers only for the last four; parallel form.
- `19-map-reduce.leash`: "one after the other", "side by side, in the order of the list whatever ends first", "lists of two lengths fail the run", "an empty list". Real: 3.0 s in turn, 1.04 s with `parallel 8`.
- The equal length is one `ensure` line; the average of Ints is rounded to an Int.

## P20 LLM node, API node, tool node: `+/-`
Asked: LLM: prompt with placeholders, one round, text or structured output, generation parameters. API: url, method, spec address, body, query, headers, each with placeholders; sensitive headers; allow list of addresses; retry policy (attempts, delays, factor, jitter, statuses with codes; 401/403/400/422 not; certificate errors MUST NOT). Tool: a tool as a step.
- `20-nodes/main.leash`: five tests (text, structured, asked again for the statuses named, 401 not, 503 with another word not). Real: query, header, form, raw body, `egress allow` with a path prefix refusing other paths and `..`, no key in the journal. `20b-openapi/`: operation of an OpenAPI file, its types compared at compile time.
- Not met: "http_method: The HTTP method. Allows placeholders" (`refused/20-method.leash`: "`method "{m}"` is no method of a request"); "api_spec_uri ... Allows placeholders". A program writes one tool a method.
- Not met: "Runtimes MUST NOT treat TLS/certificate verification errors as retryable": `20c-tls-retry.leash`, `20e-tls-plain.leash` (journal: `tool.resent {"times": 3, "why": "... invalid peer certificate: UnknownIssuer"}`, 6 s) and `20d-tls-agent.leash` (6 s before it fails).

## P21 Agent node and flow node: `+`
Asked: an agent as a step, several rounds with the user, given inputs, handing in the outputs; the same agent in several places; a flow as a step, with one branch for each of its ends.
- `21-agent-flow-node.leash`: five tests, among them "it waits for the user in the middle of the conversation", "a limit on the outputs", "branches of the inner flow". Real: paused, answered, ended.

## P22 Catching exceptions of a subflow: `+`
Asked: caught, branch of its own, the subflow's branches otherwise; defaults for its outputs; `caught_exception_info`, null without one.
- `22-catch.leash`: "caught, and the default is given", "nothing raised: no exception info", "the exception branch", "the flow's own way". Real with an MCP server over stdio that raises.

## P23 Input and output messages: `+`
Asked: an agent's message added to the conversation, with placeholders; stop until the user writes; the words added and returned.
- `23-messages.leash`: "said, asked, answered, and all of it is of the conversation", "it stands still until the user speaks", "nobody answers". Real with `leash answer`.

## P24 Remote agents: `+/-`
Asked: A2A: address, connection (timeout, headers, verify, client certificate and key, CA, retry policy), session (timeout, poll_interval, max_retries); OCI agent: endpoint, client configuration with four ways to sign in (API key, security token, instance principal, resource principal), retry policy.
- `24-remote/main.leash`: "a price", "busy, then a price", "polled every second, ten times at most". Real over https with a client certificate; timeout cancels the remote task; an OCI request signed by API key checked by the stand-in.
- Not met: "poll_interval, defining the interval in seconds between polling attempts": no such setting (`refused/24-poll`), the engine's own is 0.25, 0.5, 1, 2, 4 s; only a loop over `api { a2a: yes }` has one.
- Not met: OCI by security token, instance principal, resource principal (`refused/24-oci-token`, `24-oci-principal`: "`oci` holds `tenancy`, `user`, `fingerprint` and `key`").

## P25 Swarm: `+`
Asked: first agent talks to the user; one-way pairs of who may call whom; never / optional / always; the whole conversation goes with a hand-over, and the receiver is the user's contact.
- `25-swarm.leash`: three tests, one each. Refused: a way that is not declared (`refused/25-no-way.txt`). Real run of the optional form.

## P26 Manager and workers: `+`
Asked: a manager gives tasks to workers that use their own tools and report back; workers never talk to the user.
- `26-manager.leash`: four tests (the page's refund example, a large one confirmed, a worker that fails, two workers). Real.

## P27 Datastores: `+/-`
Asked: collections with a fixed schema; SQL; Oracle (TLS, mutual TLS with a wallet, tnsnames), Postgres (user, password, url, six sslmodes, sslcert, sslkey, sslrootcert, sslcrl); an in-memory drop-in for development; secrets not exported.
- `27-datastore/main.leash`, `27-sqlite.leash`: "the schema holds what comes back", "in memory". Real: Postgres 16 with TLS, verify-full and verify-ca against my own authority, an unknown one refused; rows of the wrong type refused.
- Not met: "OracleDatabaseDatastore" (`refused/27-oracle`: "`kind` is `postgres`, `mysql` or `sqlite`, not `oracle`").
- Not met: "sslcert", "sslkey", "sslcrl": "unknown option `sslcert`"; a server that wants a client's certificate cannot be reached (`refused/27-tls-db`).
- Not met: "a drop-in replacement for them (InMemoryCollectionDatastore)": `memory` is another kind of step, `sqlite::memory:` is not found, `kind:` is fixed in the program. Tests answer for the database instead.

## P28 Transforms: `+/-`
Asked: messages over a size summed by a model of its own, with an instruction, a template for the summary, a cache with size, lifetime and name; conversations over so many messages or characters summed but for the last N, with the same cache.
- `28-transforms.leash`: seven tests. By settings: a tool's long answer (`long_answers`), a long conversation inside one task (`long_conversation ... keep`), a cache over runs with a lifetime (`reuse: 1d`, `leash reuse ... clear`). Real.
- Not met by a setting: "Summarizes messages exceeding a given number of characters" for what a user says (`refused/28-long-user-message.txt`); "reduce long conversation history" that a session or `history:` brings from earlier runs (`refused/28-long-history.txt`). The program writes the step, or folds `recall ... leaving`.
- Not met: "max_cache_size", "summarized_message_template".

## P29 Versions: `+/-`
Asked: a version in each configuration, the newest taken without one; patches add nothing; breaking changes pass "a deprecation cycle of one year", with a notice in the specification and release notes; removed features announced.
- `29-versions/main.leash`. `program ... { leash: "2.8" version: ... }`; a waiting run ends on the version it began with (real); `leash versions plan`; `/// Deprecated:` for the program's own workflows, types and tools.
- Not met: "All breaking changes must go through a deprecation cycle of one year", "a deprecation notice must be provided": the book promises none for the language. The change log's "Upgrading from 2.8.0" says 51 of 56 examples and 273 of 276 listings play unchanged, so what was valid is refused in the next version without a time to change.

## P30 Authentication: `+/-`
Asked: discovery from an issuer or explicit endpoints (authorize, token, refresh, revoke, userinfo); client registered before, by metadata document, dynamically; how the client proves itself; redirect_uri; scopes, and by challenge or fixed; PKCE required / method plain or S256; resource; tokens never shown, bound to a person; state checked; a confirmation that names the server and what for.
- `30-oauth/` (2 tests), `30-plain.leash` (2), `30b-client-forms.leash` (1), `30-serve/`. Real against my own authorization server: discovery from a 401, registration, PKCE S256, a forged state refused, another browser refused, the confirmation page, refresh, revocation, private_key_jwt, metadata document, accounts file 0600, no token in a journal.
- Not met: `method: "plain"` (`refused/30-plain`); "redirect_uri" (`refused/30-redirect`; fixed at `/connected` on the server's address).
- Broken: `issuer: discover` with any `policy { egress allow ... }` blocks every call (`bugs/oauth-discover-egress.leash`).

## P31 MCP transports: `+`
Asked: stdio (command, args, env, cwd), SSE, streamable HTTP, both also with key, certificate and CA; session name, version, timeout; headers, sensitive headers, auth, retry policy.
- `31-mcp/main.leash`: "all five"; real over all five, and refused without the certificate. `31b-timeout.leash`: "given up", real after 1 s.

## P32 Plugins: `+/-`
Asked: components others add, "new components or variants of the built-in", with name and version; a subtype "must then have the same unmodified attributes as the parent type and can only add new attributes".
- `32-plugin/repo` (a git package) and `32-plugin/app/main.leash`: "a step, a tool and an agent of the plugin"; version range, lock file with commit and sha256, allowances. Real.
- Not met: a package brings agents, tools, workflows, types; no new kind of thing (a provider of models, a store, a transform, a step with settings of its own), and no type or step that extends another (`refused/32-subtype`: "expected `{`, found `from`").

## P33 Sensitive fields: `+/-`
Asked: left out of what is exported and held as a reference; given when loaded; configurations that hold them inline load too; the list of fields.
- `33-sensitive/main.leash`. Real: keys, certificates, headers, `Secret` inputs by the name of a variable, a missing one refuses the run, `[secret:NAME]` in journals, none in `doc`, `explain`.
- Not met: "If developers have already inlined the sensitive information ..., runtimes and SDKs should allow loading these configurations too": refused (`refused/33-inline-key`, `33-inline-header`, `33-inline-key-file`). A deliberate choice, and still not what is asked.
- Bugs: the value of a header with an ordinary name comes back to the program and the model in clear (`bugs/header-secret-shown.leash`); a password in a `url:` is accepted (`refused/33-inline-url.leash`).

## P34 Tracing: `+/-`
Asked: spans for model, tool, agent, swarm, manager, flow, node, nested, in ns; events in them (request, response, chunks, confirmation, start and end with inputs and outputs, branch, message added, state snapshot, exception, question to a person); processors told of the start, of each event and of the end; several at once; never in the run's way; sensitive values left out unless asked for.
- `34-trace/main.leash`, real with `leash serve --trace A --trace B` and two collectors (`standin/otlp-*.jsonl`, `standin/otlpshow.py`): run, workflows, tasks, attempts, model turns, tools, the question and who answered, the hand-over, the failure with its status; `trace: no` leaves a task out; no word of the user without `--trace-words yes`; each collector its own key; one that was down is sent all later and the run did not wait.
- Not met: "on_start: called when a Span starts", "on_event": a collector gets a span only when it has ended. A hook (`on event task.started { call ... }`) or `GET /runs/{id}/events` tells of beginnings, and then with the words, unmasked.
- Not met: "StateSnapshotEmitted", the "outputs" of a flow and an agent, the "inputs" of an inner flow, "branch_selected", the "tools" sent with a request: in no span, even with `--trace-words yes` (the run's own inputs are). "LlmGenerationStreamingChunkReceived": the book names none (no streaming model tried).
- Bug: a call in a workflow run with `on fail`, or in a loop, hangs under the caller, not under the workflow (`bugs/trace-parent.leash`).

## P35 Evaluation: `+/-`
Asked: samples with an id; a data set from lists, tables, traces, sources read over IO; metrics by rule or by a model, with retries and on_failure raise / none / zero / own; an evaluator with a bound on computations at once; results per sample and metric with details (time, tokens, retries, why), as a table; aggregators (mean, harmonic mean, pass@k, own), repeat, ensemble; intermediates worked out once.
- `35-eval/main.leash`, `35b-eval-failures/main.leash`, real with `leash eval --out`: the page's exact match, strict and relaxed, a judge three times, three judges with the mean, the harmonic mean and pass@3, bars, exit status, the four answers to a failure, one intermediate for two metrics. `leash eval --against`, `trial`, `eval live` were read, not tried.
- Not met: "Samples should be identified by an id": the report says `case 3`, and the id is not in it, nor in the JSON. No single sample by its id.
- Not met: "supports async access to enable IO-bound sources": cases come from a file, a folder of runs or the program (`refused/35-cases-url.leash` passes `check` and then ends in "No such file or directory").
- Not met: "max_concurrency controls how many metric computations run at once": `--parallel N` counts runs; with a judge of three in parallel, `--parallel 4` had 12 at once.
- Not met: "Preserve transparency by returning details (timings, retries, token counts, justifications) in results": per sample and metric they are only in the judge's journal beside the report. Harmonic mean and letters without their marks are written by the program.

Totals: 8 `+` (P18 P19 P21 P22 P23 P25 P26 P31), 10 `+/-`, 0 `-`.

`appendix-07-patterns.md`, read afterwards, gives only a total for this specification (15 of 35 in full) and names no item, so there is nothing in it to agree or disagree with item by item.
