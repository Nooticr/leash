# Ratings of reader r4: P1 to P20 of the Open Agent Specification 26.3.1

Programs are beside this file. `srv/model.py` is my stand-in for an OpenAI-compatible model.

## P1 Components: `+/-`
Asks: id, name, description, `metadata` (any key, any value, "GUIs… position coordinates, size, color, notes") on every component; one definition used in many places, two with one id invalid; parts (tool, LLM config, plain values as an address or a prompt) kept in another file, given when loaded, loading refused when one is missing or of the wrong type, swapped (dev/prod) without a copy.
Shown by: `p01/` (three files; three tests) and real runs with `dev.env`, `prod.env`, `desk=weather_prod`, `--model other-model`: the stand-in got another model, key and address each time; without the file the run is refused with the six names missing. `try/d.leash`: "agent `w` is declared twice".
What decided: `metadata` stands on a program, a workflow, a step, a task, a call; an `agent`, an `api`/`tools` set and a `tool` refuse it (`try/a.leash`, `try/b.leash`: "an agent takes `provider`, … not `metadata`"). Everything else is there.

## P2 Inputs and outputs: `+/-`
Asks: title, type, description, default for each input and each output; JSON Schema types with nullable, unions, arrays, objects; what fits what: anything to string, integer to number and back, boolean to number and back, inside arrays and objects too; a wrapper shows a part of what is inside; declared against inferred is checked.
Shown by: `02-io.leash` (4 tests), `leash run … wrapper input_2='{"a":"x"}'` is refused.
What decided: (1) an output has no default: `output_2: Bool = true` in a type is refused ("a field has no value until one is given"), and the `"default": 7` of a JSON Schema's field is not given: `d.n` is none (test "types"; the model alone is told "Default: 7"; `leash analyze` says nothing of it). (2) of the conversions only Int to Number goes by itself; Int to Text, Number to Int, Bool to number and back, and all of them in a list are refused (`try/conv.leash`, 6 errors) and are written by hand (test "said by hand").

## P3 Placeholders: `+`
Asks: `{{request}}` in a prompt is an input `request` of type string, put in when it runs; no lists or objects needed.
Shown by: `p03/` (2 tests), real run against the stand-in: "Please help the user with this request: book a room"; a missing input: "input `request` is missing"; a placeholder nobody gives is refused by the compiler, in the program and in the imported file (`try/p3x.leash`, `try/p3y.leash`). The input is declared once beside the text and not inferred; what runs is the same.
Trap: `{{request}}`, as most templates write it, is accepted in an imported text and sends `{"request":"book a room"}` (`try/prompts/double.md`), with no word from `check` or `analyze`.

## P4 Agent: `+`
Asks: one definition used in many places with its system prompt (placeholders), model, tools, tool boxes found at run time (names that collide told apart), the model told of the tools by the engine; it works with or without the user until each output without a default is filled, held to its type; then it ends.
Shown by: `p04/` (3 tests) and for real: the stand-in was offered `square_root` (api), `lookup` and `box_square_root` (the MCP box had a `square_root` too), and `leash run --journal`, `leash answer` twice, gave `{"city": "Oslo", "nights": 3}` after two questions to the user. Transforms are P28's and not judged here.
Bug on the way: `speakers: [app]` with a person alone passes `leash check` and the agent is never given `hand_over`, in a test and for real (`try/sp.leash`); with a second agent in the list (`try/sp3.leash`) it works. I used a workflow with an `ask` as a tool.

## P5 A person in the loop, or not: `+`
Asks: the agent pauses before an act, or when it asks, for a person to look, approve or change the outcome; without it, it never waits.
Shown by: `05-loop.leash` (6 tests: approved, bettered, refused, asked by the agent, nobody answers, none in the loop) and for real: `leash run` stopped at the call (exit 2), `leash answer … approve|reject --reason`, went on. (A paused approval takes no change of the call's inputs; a queued one does, and a workflow with an `ask` around the call does.)

## P6 Specialised agent: `+/-`
Asks: a base agent as it is, plus more instructions merged with its own, plus more tools; person in the loop kept, put on or taken off; the inputs of both together; the outputs of the base.
Shown by: `06-special.leash` (3 tests).
What decided: `agent maths from expert` REPLACES `system:` and `tools:` ("starts from the base and replaces what it writes"; `try/spec2.leash`: "`t`'s agent was never told "expert in computer science""), so the page's "refined by merging them with the additional_instructions" and "extended with the additional_tools" are written again by hand (an `fn` for the words, the list of tools said twice). Adding is there only where the agent is used (a workflow's `system:`, a task's `tools:`), not in a definition of an agent. A `policy for` the base cannot be taken off: from in-the-loop to autonomous does not go.

## P7 Model configuration: `+/-`
Asks: model id, provider, API provider, kind of interface (`chat_completions` or `responses`), url, key, default generation parameters ("a dictionary of parameter names… values can be of any type"), other ones for one node, a retry policy (P8); key, certificate and CA files for mTLS; vLLM, Ollama, OpenAI, OCI (security token, API key, instance or resource principal), Gemini (AI Studio key, Vertex AI by service account or ADC).
Shown by: `p07/` (1 test) and for real: temperature, top_p, stop, seed, max_completion_tokens, a header and the key arrive; the step `by: steady` sent its own; a private CA by `SSL_CERT_FILE` works.
What decided: (1) only `/v1/chat/completions` is spoken: no `api_type: responses`. (2) The parameters are a fixed list: `frequency_penalty`, `top_k` or any other name is refused ("an agent takes `provider`, `model`, …"). (3) No client certificate for a model: against a stand-in that asks for one, "could not be reached … Broken pipe" (`p07/certs`, curl with the certificate gets in). (4) An agent takes a `key` or fixed `headers` only: OCI's signed requests and Vertex AI's service account need a gateway in between (`provider: http`).

## P8 Retry policy: `+/-` (one small part missing)
Asks: attempts, time for one request, first delay, factor, longest delay, jitter (none, equal, full, "full_and_equal_for_throttle" by default, decorrelated), every 5xx but 501, a table of statuses with their textual codes; an error when all fail; never again after a TLS error, nor 401/403, 400/422.
Shown by: `p08/` (3 tests) and for real against the stand-in, pauses measured: 503 three times then fine [0.67, 2.59, 2.22] s (1 s by 3 up to 4 s, up to half off); 429 with code `TooManyRequests` again, 429 with `InsufficientQuota` not; 409 again; 501, 401, 400 once; an answer slower than `timeout: 2s` asked again; an unknown certificate asked once (`p08/tls.out`). `on fail as patient` stands on the agent, one policy for many.
What decided: "full": t = random(0, min_wait * factor^n), and so the default "full_and_equal_for_throttle", cannot be said: `jitter` takes at most half off, or adds; `backoff 0s` is refused, the bound of `jitter 0s to …` cannot read how many attempts were made (`try/full.leash`, `try/full4.leash`). A loop with `random()` and `wait` would be code of its own. Also the sum with `jitter 0s to 1s` goes past `up to 2s` (2.21 s measured), where the page has min(…, max_wait).

## P9 Structured generation: `+`
Asks: several typed, described outputs filled by the model, in one request if wished, each a value of its own afterwards; held to their types; for a model without support, an error or another way.
Shown by: `p09/` (2 tests) and for real: the descriptions reach the model in the schema, `hp: "fast"` and `hp: -3` go back to it with the reason, then `car.hp + 1` is reckoned; the agent with `tool_calls: json` was sent `response_format: json_schema`.

## P10 Tools: `+`
Asks: tools run where the engine runs, the engine's own, tools the CALLER runs and answers (as OpenAI's function calling), remote ones, MCP; name, described inputs, several outputs bound apart; `requires_confirmation`; a flow as a tool.
Shown by: `p10/` (4 tests) and for real: `leash serve` on 23260 and a caller of mine (`p10/client.py`): the run stood `waiting` with `{"message": "read_sensor", "show": {"name": "read_sensor", "place": "attic"}, "schema": …}`, the caller ran it and posted the answer ("hot" was refused with 400, the right shape taken), the agent went on with `in_words` (a flow), `expr` (a program), then `refund` waited for the owner's yes, over a restart of the server; done. A client tool is a workflow whose body is an `ask` to the caller's role.

## P11 Remote tools: `+/-`
Asks: any method, url, query, headers, sensitive headers, a body as text, JSON or form, placeholders in all of them (the method too), a retry policy, inputs from an API's document; `url_allow_list`: exact scheme, host and port, and a prefix of the PATH.
Shown by: `p11/` (2 tests) and for real (`p11/log.jsonl`): path, query, header, secret header and key, JSON with places filled deep inside, text, form (`amount=12&to=Ana+%26+Co`), DELETE, 503 twice then taken. A path input cannot leave its place (`../customers/1` is sent as `..%2Fcustomers%2F1`).
What decided: the list of addresses. `policy { egress allow [...] }` names hosts alone: a port ("a host is named by its name alone") and a path are refused. A prefix is held by a `require to.starts_with("http://127.0.0.1:23250/orders/")` of one's own, and that is got round: `…/orders/../customers/1`, `…/orders/%2e%2e/customers/1` and a redirect from `/orders/redirect` were all asked at `/customers/…` for real. Also the method is written, never an input (`method "{m}"`: "is no method of a request").

## P12 MCP tools and tool boxes: `+/-`
Asks: one tool or a box from a server, found out as it runs; all, or a list of names (each MUST be there) or of signatures (own description wins; inputs MUST match the server's by name and type; confirmation per tool); confirmation for the whole box; a semantic retry when a configured tool is missing from the list, or a call says gone or unavailable for the moment, and not for auth, TLS, validation.
Shown by: `p12/` (2 tests) and `p12/run.sh` against my MCP server (`srv/mcp.py`): a call answered "Unknown tool", "temporarily unavailable" (as an error and as a result) was made again with the pauses of `on fail unavailable, capability, transient`; `use: all` found three tools and each waited for a yes; one of a box needs a yes and the other not; the model read "My own words: how many are left.".
What decided: (1) a signature is not held to the server's: with `tool search(query: Text, limit: Int)` against a server whose `limit` is a string, whose `query` is called `text`, or that wants a third input, the call goes out all the same, and `leash tools lock` and `check` say nothing of it (states `othertype`, `othername`, `onemore`). `tools.lock` only tells that a server changed. (2) `use: [weather]` that the server no longer lists is no error without a lock: the model is offered `weather` with an empty description and no inputs (log, turns 3 to 6). (3) The retry holds for calls, not for the list: with a lock the run ends at once ("its server has no tool of that name").

## P13 Built-in tools: `+`
Asks: tools the engine brings, named by type and set by a configuration (a site to search, a vector table with top_k); wrong names, wrong settings, an engine or a version it is not meant for are refused.
Shown by: `p13/` (2 tests) and for real: `web_search` with `allow: ["docs.shop.example"]` asked my stand-in `/search?q=lamp site:docs.shop.example` and left the other site out; a memory `recall by` an embedding agent, `top 2`, offered as a tool, asked `/embeddings` and gave the two nearest. Refused: `protocol: bing`, `web_serch`, an unknown setting, `leash: "9.1"`. The tools have no version of their own: the program's `leash:` holds them.

## P14 Flow: `+`
Asks: a graph with loops, one start, several ends; its inputs are those of the start, its outputs the union of the ends', with a default at the flow for what an end does not give (another one per end is allowed), one name one type; an end of its own branch name.
Shown by: `14-flow.leash` (4 tests): `stages` with an arrow back and two ends, `yield outs(output_a: …)` where `fn outs(output_a: Text = "default_value_a", output_b: Text = "default_value_b")` holds the defaults (a type's field takes none); round for ever stopped at `at most 9`; the flow as a step of another. A wrong arrow and a wrong type are refused.
Misleading on the way: the test's hint "one for the second is `task write when round == 2`" is wrong in `stages`, where `round` counts the stages (the second `draft` is round 3): `try/fl2.leash`; I wrote `when tried == 1`.

## P15 The conversation all share: `+/-`
Asks: one conversation handed implicitly to every node, sub-flow and sub-agent; each may add; messages with type, content, sender and recipient; the parent sees what the sub-flow said; an agent node that holds a flow runs apart.
Shown by: `p15/` (1 test) and for real: the second agent, in a nested workflow, was sent the first one's exchange as messages, the parent recalled both turns, the flow run apart was sent nothing. Within ONE task, `handoffs` and `speakers` share it by themselves, each voice under its name.
What decided: "implicitly passed to all the components" is not there: each task says `reads:`, `history:` and `remembers:` of a `session`, and each nested workflow is handed the key by hand. A turn is a pair `user`/`assistant`: no sender and recipient, no message on its own, 50 turns at most as written. All of it is untrusted, so a task that reads it and has a tool that acts is refused until `.vouch("…")` or an `approve` (`try/hist.leash`).

## P16 Data between nodes: `+`
Asks: an output given to an input (of another name, of a type that fits), static values, or the same names with no edges; several outputs into one input, the last played wins; an output is made before it is read, and where none was made the input's default holds.
Shown by: `16-data.leash` (7 tests): fields into inputs of other names, literals, defaults; two branches into one input by `yield`; "1 always, 2 perhaps" where the last wins; a loop back by `previous(n) ?? start`; arrows that carry values, with `seen: Int = 0` the first time. `try/before.leash`: "`y` is read before anything produces it". A name is given once (`try/ov.leash`), so there is no variable that nodes overwrite: the `if … yield` says which one counts; in `stages` what a later stage needs is carried by each arrow.

## P17 Control edges and branching: `+`
Asks: one next step per branch; a table from values to branches with a `default`; a sub-flow with several ends gives as many branches.
Shown by: `17-branch.leash` (7 tests): `match` with several values to a branch and `_`; an `enum` as what the sub-flow ended with; a missing case is refused by the compiler (`try/mm.leash`).

## P18 Parallel flows: `+`
Asks: several flows at once, one start and one join; inputs of one name shared, outputs joined, two of one name refused; care with questions to people and with shared writes in the branches.
Shown by: `p18/` (3 tests) and for real: the how-to's four tools, each a second long, were asked in the same moment and the text written at 1.01 s. `try/par.leash`: "two steps of this `parallel` block produce `v`"; `try/par2.leash`: a branch cannot read another's. A question in one branch is allowed and works; a branch that fails ends the run.

## P19 Map, parallel map, reducers: `+`
Asks: a flow played for each item; an input iterated or the same for all; lists of one length, else an error; each output gathered by append, sum, average, max or min; the same in parallel.
Shown by: `p19/` (4 tests) and for real: four articles in a row, then `parallel 3`, the second sooner and in the order of the list. `for … yield`, `.sum`, `.average`, `.max`, `.min`, `.zip`; `ensure articles.len == weights.len` says the error (`zip` alone stops at the shorter without a word).
Note: `std/list.md` ("Numbers in a list") does not have `average`; only `std/number.md` names it.

## P20 LLM node, API node, tool node: `+/-` (only for what P11 lacks)
Asks: LLM node: a prompt with places, a model, generation parameters of its own, one round, the raw text or typed outputs. API node: all that a remote tool has, `url_allow_list` and a method with places among it, inputs and outputs read from the service's document, parts of the answer as outputs. Tool node: one tool played with no model.
Shown by: `p20/` (3 tests) and for real: the raw node sent exactly the prompt with `max_tokens: 30, temperature: 0.0` and gave the model's words as they came; the other sent the JSON schema; `operation "getOrder"` found method, path and places in `orders.yaml`; an `HttpReply` gave status, header and body; an MCP tool as a step. `leash tools add … --from openapi` writes the inputs and outputs (`try/add/shop.leash`).
What decided: `url_allow_list` ("https://example.com/orders/ allows only the /orders/ subtree") and a method given as an input, as under P11; and "optionally generation parameters" are P7's fixed list. The three nodes themselves lack nothing.

## Totals
`+` 11 (P3 P4 P5 P9 P10 P13 P14 P16 P17 P18 P19), `+/-` 9 (P1 P2 P6 P7 P8 P11 P12 P15 P20), `-` 0.
