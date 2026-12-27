# Open Agent Specification 26.3.1 in Leash 2.8.0 (910ad1750)

Compiler: `/tmp/claude-0/s/058474719369/scratchpad/tgt2/debug/leash`. Stand-ins: `stand/stand.py` (model, HTTP API, MCP), started and stopped by `stand/with.sh`.
Rule: `+` all of it, said directly, shown; `+/-` a part missing, rebuilt, or another program needed; `-` the heart cannot be done.

## P1 Components — `+`
Asks for: a unique id (two of one id: refused), name, description (optional), free metadata kept through load and save; one definition used in
several places; a component or a single value (an address, a prompt) kept apart and given at load time, load fails without it; the definition used can be
exchanged for another of the same kind (dev/prod model) with the rest unchanged; more may be given than is used; secrets are references.
Shown: `01-components/` (main, models, api, prompt each in a file). Tests "one agent and one tool in two workflows", "the production model takes the place
of the other one"; real runs with `dev.env` and `prod.env` (`dev.log`, `prod.log`): same plan fingerprint, other address, model, key, tool host. With nothing
given: "this machine is missing 6 variable(s)", nothing run. `probes/dup.leash`, `probes/missing.leash`: refused.
Limits seen: a single tool has no `metadata` of its own (its set has: `probes/meta_tool.leash`), nor has a type.

## P2 Inputs and outputs — `+`
Asks for: title, type, default, description for each; string, number, integer, boolean, array, object, null, nested, maps, nullable; subtype fits; anything to
string, integer<->number, boolean<->number, also inside lists and records; a wrapper exposes some of the inner ones; wrong names or types: invalid.
Shown: `02-inputs-outputs.leash`, 6 tests (the page's example with its defaults, given values, a wrong output refused, each conversion, the same in JSON Schema with
`anyOf` and `null`), and real refusals at the command line (`input_2={"a":"x"}`, `nope=1`). Conversions are written where they are made (`"{x}"`, `.round`,
`if b { 1 } else { 0 }`, `n != 0`), but for Int -> Number and T -> T?, which need nothing (`probes/fit*.leash`).

## P3 Placeholders — `+`
Asks for: `{{request}}` in a text is an input of type string, filled in at run time; complex types not required.
Shown: `03-placeholders/`: goal, system prompt, a prompt in a file; a list in a text; braces in a value are not read again; an input nobody gives: refused
("input `tone` is missing"). A place that is declared nowhere is refused by name at check (`probes/ph.leash`, `probes/ph2.leash`): the input is written once, with its type.

## P4 Agent — `+`
Asks for: system prompt, model, tools, tool boxes merged with a say on name collisions, a person or not, transforms (long messages and long conversations summed
up); goes on until its outputs are filled (those with a default may be left out); defined once, used in several flows; tools told to the model by the runtime.
Shown: `04-agent/`, 6 tests; real run (`play.sh`, `stand.log`): the agent asks the guest, the run waits, the answer comes, its own tool and the box's tool of
the same name (`house_free_nights`) are called, an answer with `nights: 0` is refused in the same conversation, the default `breakfast` is filled in.
Limit seen: `long_conversation` does nothing in a talk with `speakers` (`probes/talk_long.leash`); it works where the person is asked through a workflow offered as a tool.

## P5 A person in the loop, or not — `+`
Asks for: stops before a key action or decision so that a person reviews, approves or modifies; or the agent asks; without it nobody is waited for.
Shown: `05-person-in-the-loop.leash`, 7 tests: approved, refused, nobody answers, changed, the agent asks, the outcome put right by a person, nobody in the loop.
Limit seen: `edits` (approve this call with other inputs) is for `queued` calls only; a call the agent waits for is changed by a workflow that asks (`checked_refund`).

## P6 Specialised agent — `+`
Asks for: base + more instructions (with places, whose inputs join the base's) + more tools; person in the loop as in the base, or switched either way; same outputs.
Shown: `06-specialised-agent.leash`, 4 tests. Autonomous from a base that asks (`loans_alone`), held from a base that does not (`loans_held`).
Limit seen: what a `policy for <base>` holds, a variant cannot let go (`probes/loosen.leash`): then the variant starts from a common ancestor without the policy.

## P7 Model configuration — `+/-`
Asks for: model id, provider, kind of interface (chat completions, responses), address, key by reference, any generation parameters, for one call too; key, certificate and CA
files (mTLS); vLLM, Ollama, OpenAI; OCI GenAI (compartment, on demand or dedicated, conversation store, sign-in by API key, security token, instance principal,
resource principal, from a profile file); Gemini by AI Studio key, by Vertex AI with a service account file or the machine's own credentials (ADC).
Shown: `07-model/`, one real run of seven agents (`stand.log`, `tls.log`): chat, other parameters for one call, responses, mTLS with a CA of one's own, OCI request
signature by API key with compartment and store headers, AI Studio, Vertex by service account.
Not met: `auth_type: Literal["SECURITY_TOKEN", "INSTANCE_PRINCIPAL", "RESOURCE_PRINCIPAL", "API_KEY"]`: the first three (`probes/oci_token.leash`, `oci_inst.leash`: "`oci` holds
`tenancy`, `user`, `fingerprint` and `key`"), and `auth_profile`/`auth_file_location` (`oci_conf.leash`); "runtimes may rely on Google Application Default Credentials", "a local
file path to a Google Cloud JSON credential file" (`goog.leash`): the two values must be taken out of the file by hand. `chat_template_kwargs` is refused among `parameters`.

## P8 Retry policy — `+`
Asks for: attempts, timeout of a request, first wait, longest wait, factor, jitter (none, equal, full, full for 5xx and equal for 4xx, decorrelated), any 5xx but 501, statuses
with their textual code; then an error that ends the execution; never for TLS errors, not for 401/403/400/422.
Shown: `08-retry/` with `tries: 1`: 6 tests; real runs `mix`, `down`, `notimpl`, `auth`, `invalid` (requests counted and timed in the logs); a certificate nobody
knows is asked once. The conversation goes on at the lost turn: the tool is not called again.
Limit seen: without `tries: 1` the engine itself asks an unknown certificate three times (`probes/tls_default.leash`), which the page forbids.

## P9 Structured generation — `+`
Asks for: typed outputs with descriptions that are sent to the model; each property an output of its own; the values are checked, never trusted; a model that cannot do it: an error, or
another way to the same end.
Shown: `09-structured/`, 3 tests (each property used by itself; a text where a number was wanted and a missing one refused; a well-formed wrong value refused). Real runs: by a tool call
(`native.log`: types and descriptions in the schema), by `response_format: json_schema` (`ignores_plain.log`), by `json_object` when the schema is refused (`only_schema_refused.log`), by reading the
JSON out of prose (`ignores_words.log`). A server that refuses every `response_format` fails the task (`refuses_words.json`), which the page allows and the book does not say (ch16-03, line 226).

## P10 Tools — `+`
Asks for: name, description, typed inputs and several outputs, each bound by itself; run by the engine; run by the client, which gives the result back; confirmation before use.
Shown: `10-tools/`, 6 tests, and a real run with `leash serve` and a client (`client.py`): the server parks the run, the client reads `pending`, does `get_location` and `show_text`, answers over
HTTP; a tool that fails at the client is said to the agent. `10b-confirm-client-tool.leash`: a yes before a client tool, and before a call the flow makes itself.
The client tool is a workflow with one `ask` to the role of the application.

## P11 Remote tools — `+/-`
Asks for: url, method, query, headers, secret headers, body (a text as it is, JSON, a form), OpenAPI document; placeholders in all of these texts; a list of allowed addresses (scheme, host, port exact; path by prefix;
query and fragment not looked at); a retry policy.
Shown: `11-remote/` (8 tests; real run of 7 requests: JSON, text, form, PUT, PATCH, DELETE, PROPFIND; `stand.log`); the page's four addresses, also `..`, `%2e%2e`, another port, `localhost`: `11-remote`, `11b-remote-http.leash`.
Not met: "we allow users to use placeholders … in all the string attributes of the RemoteTool (i.e., url, http_method, api_spec_uri, and in the dict values of data, query_params, headers": the method is a fixed word
(`probes/methodenum.leash`), so one tool for each and a `match` (`11c-any-method.leash`); a header is the same in every request or is an input whole (`probes/hdr.leash`); a body has the inputs as its fields or is one input whole, so what stands around them is built by the
program before the call (`probes/bodyrec.leash`, `bodytext.leash`). An `http://` address can be in the program's `egress allow`, not in the `hosts` of one tool set.

## P12 MCP tools and tool boxes — `+`
Asks for: one tool; all; some by name (missing: invalid); a description of one's own; inputs that must be those of the server; confirmation for the box or for one; the list fetched just before use; a retry of its own when a tool is missing from the list or
said to be gone for the moment, not for sign-in, TLS, validation or signature.
Shown: `12-mcp/`, 4 tests; real runs: `one_gone` (Unknown tool: `capability`; temporarily unavailable: `transient`; both tried again by the policy), `list_gone` (missing twice, then there: the list asked three times), `never` (4 retries, then failed), `box` (names,
collision, a yes for the box). `12c-mcp-stdio/`: a server started here; our description is what the agent reads. `12-mcp-locked/`: signature changed: `leash tools check` says it, the run does not begin.
Limits seen: a tool result marked `isError` with the text "Tool fx-rate not found" is kind `other`; without a `tools.lock` a contract that is not the server's is called all the same (`changed.log`).

## P13 Built-in tools — `+`
Asks for: tools of the engine by name, a configuration, the engine (and its version) they are meant for, all three validated; the two examples: a search held to one site, a vector retrieval over a table with a top k.
Shown: `13-builtin/`, 4 tests and a real run (`stand.log`): `web_search` with `allow` (the two other sites are dropped, `docs.example.com.evil.example` too), `knowledge … index: meaning` top 2, a memory with `recall by` as the tool `vector_retrieval_tool`. `leash: "2.8"` in
`program` holds the engine's version; wrong name, configuration, version, input: refused at check.
Limit seen: a program has one `web_search`; two agents cannot each have a site of their own ("a program has one backend for it").

## P14 Flow — `+`
Asks for: one start with inputs and defaults, nodes, edges, loops, several ends, each with the name of its branch; outputs that one end does not give have a default, else invalid; one name, one type; another default for one end; a flow as a node.
Shown: `14-flow.leash`, 5 tests (the page's end_node_a and end_node_b; a loop of two nodes, three ends, `outer` goes on by the end). `probes/no_default.leash`: refused; `probes/twotypes.leash`: refused; `probes/endless.leash`: `at most 3` ends it.

## P15 The shared conversation — `+/-`
Asks for: every node, agent and sub-flow reads and adds to one conversation, both ways; messages with type, content, sender, recipient; a flow run as an agent's component has one of its own; an agent node talks in several rounds.
Shown: `15-conversation.leash`, 4 of 5 tests; a real run (`15-real/stand.log`). `conversation: talk` in the head of each workflow; `names` says who spoke; a workflow that does not say it hears nothing.
Not met: "Sub-agents and sub-flows … should append in the same conversation all the messages that are generated during their execution"; "the Flow that contains them should have access to all the messages generated before and during the execution of the sub-flow/sub-agent". Of a task with
`speakers`, the language's own way to talk, only the goal and the result are added: what agent and person said is lost to the rest (test "what was said within a talk is heard after it" fails). The program adds it with `remember talk(conversation) { user: work(greet).log … }`
(`by_code`), or has each question asked by a workflow offered as a tool (`by_tool`). No recipient is kept. At most 1000 turns.

## P16 Data between nodes — `+`
Asks for: an output to an input; static values; outputs nobody reads; by name; an input whose output was never made takes its default, without one it is invalid; several outputs into one input, the last played counts.
Shown: `16-data.leash`, 7 tests; `probes/early.leash`: read before it is made, refused. A name is given once: what a loop changes travels as an input of the next stage, through each stage on the way (`round_and_round`), never as a public variable.

## P17 Control edges and branching — `+`
Asks for: from a branch of a node to one next node; `next` by default; a value mapped to a branch, several values to one, `default` for the rest; a flow with several ends gives as many branches.
Shown: `17-branching.leash`, 7 tests (the page's password and language graphs, a mapping as data). `probes/missing_branch.leash`: an end nobody goes on from is refused.

## Totals
`+` 14 (P1-P6, P8-P10, P12-P14, P16, P17), `+/-` 3 (P7, P11, P15), `-` 0.
