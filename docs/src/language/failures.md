# Hooks, failures and what the compiler refuses

## The specification: hooks

<!-- spec:begin "7. Hooks" level=3 -->

### 7. Hooks

```
before task     { log audit }                          // observes
after workflow  { notify owner "Finished" }
on event task.done { call on_task_done }               // listens to the feed
on fail { retry 2 then ask owner "…" { retry | provide | abort } }
on fail auth { ask owner "Reconnect {source}" { retry | abort } }   // by kind of failure (below)
gate tool_call linkedin.* { require quota.week < 400 } // blocks
on error    { notify owner "Failed" call alert_ops }   // this workflow ends failed
on finalize { call archive_run }                       // this workflow ends, done, failed or stopped
on cancel   { log stopped  call release_seat }         // this workflow is stopped before its end
```

`on fail` is written in the order it is played: `retry` (one), then any
`escalate to`, then the `notify`s, then one `ask` or `abort`. Any other order
is refused.

```
on fail {
  retry 2
  escalate to senior
  notify owner "…"
  abort
}
```

(`then` between the steps is optional: one line, or one step a line.)

`on fail` is written in a workflow, in a task, or in an agent ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)). A task
plays the nearest: its own, else its agent's, else the workflow's around it.

**`escalate to agent`.** Once the task's agent is out of attempts, the task
goes to the named agent, and is given everything that was refused so far.
That agent has as many attempts, unless it has an `on fail` of its own,
which is then played from there ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), the climb). It may be given its inputs
where it is named: `escalate to senior(company, "high")`. Several can be
written, each the next one up. It is how a
small model does what it can and a larger one takes what it could not: the
checks are the same for both, and a person hears only when the last has
failed. A person's no to a call, or a shut gate, ends the task without going
up: another agent would not get past them.

#### Failure kinds: `on fail` by kind

A failure has a kind. A credential that lapsed, a service that is briefly
down and a call that was written wrongly are not mended the same way, and an
`on fail` that treats them alike retries a 401 twice and tells a person
nothing they can use. The engine reads each failure of a tool or a model into
one of eight kinds, and `on fail` can say what each does:

```
on fail transient { retry 3 backoff 2s }
on fail auth      { ask owner "Reconnect {source}" { retry | abort } }
on fail quota     { wait 1h  retry }
on fail validation, capability { notify owner "{failed_tool}: {failure_reason}"  abort }
on fail { retry 2  notify owner "…"  abort }          // every other failure, as before
```

**The kinds** (a closed set: any other name after `on fail` is refused):

| Kind | What it is | Read from |
|---|---|---|
| `transient` | passing: asked again later it works | 408, 425, any 5xx; a timeout, a dropped or reset connection, "try again", "overloaded" |
| `auth` | the credential is missing, expired or refused | 401, 403, 407; "unauthorized", "forbidden", "invalid api key", "token expired", "reconnect" |
| `quota` | a limit is reached; there is room later, not now | 402, 429; "rate limit", "quota", "too many requests", "payment required" |
| `validation` | the call was malformed: the same call fails the same way | 400, 409, 413, 415, 422; "invalid argument", "missing required", "bad request" |
| `capability` | the tool cannot do this | 404, 405, 410, 501; "not supported", "not implemented", "unknown tool" |
| `unavailable` | the tool is not connected, or its server is not there | "not connected", "disconnected", a connection refused, a host name not found |
| `output` | the model's own result was refused: not of its type, an `ensure` that does not hold, no result in its turns | the engine, not the words of a service |
| `other` | none of these (a gate that is shut, a person's no, a limit of the policy) | |

The status is read first, then the words (a 502 that says "not connected" is
`unavailable`); what neither places is `other`. A tool's failure is read from
what the tool said, a model's from what its provider said, the same way
(a model that answers 401 is `auth`, one that answers 429 `quota`).
`output` is the only kind that is not a service's: it is the one a task's
`ensure` produces.

**A tool declares its own reading.** Where the engine's is not right for a
tool, its declaration says so, with as many `fails` as it needs. A status or
words (matched anywhere in what the tool said, without regard to case), then
`as` a kind, or `as ok`:

```
tool add_note(id: Int, text: Text) -> Text once post "/notes/{id}" "Add a note."
  fails 409 as ok                       // the note was already there: that is the answer
  fails "plan limit" as quota           // whatever the status
  fails 423 as transient
```

`as ok` is not a failure: what the service said (at most 300 characters,
read as JSON when it is) is the tool's answer, to the agent and to a `call`
step alike. A `fails` outranks the engine's reading and the first that matches
holds.

**What an `on fail` can hold.**

- `on fail <kind> { ... }` is written beside the plain `on fail`, in a workflow,
  an agent or a task, in any order; several kinds may share one
  (`on fail transient, quota { ... }`). A kind is written once in a level.
- In a section, in this order: `retry n` (or `retry` alone, for one), with
  `backoff 2s` after it; `wait 1h` (or `wait` alone: as long as the service
  asked in `Retry-After`, or a minute); then `notify`, then one `ask` or
  `abort`. `escalate to` is the plain block's. A section need not tell
  anyone: when its retries are spent and it says nothing more, the task
  fails with that reason, and the run tells whoever began it as for any
  failure.
- `wait` and `backoff` are written only in a section for a kind
  (`on fail transient { retry 3 backoff 2s }`); the plain `on fail` refuses
  them.
- `wait` and `backoff` hold the work **before each retry**. The wait before
  retry *n* is the `wait`, plus the `backoff` doubled each time
  (`backoff 2s` is 2s, 4s, 8s, ...; at most an hour for the backoff). Each
  is written in the journal as it begins (`wait.started` at `<step>#retry<n>`,
  with the kind, the retry and `ms`), so a run killed while it holds waits
  only what is left. A hold of more than five minutes does not keep a
  process asleep: the run is **parked**, as for a long `wait` ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)), and
  goes on when the moment comes. `wait` and `backoff` are refused for
  `output`: a model's result is not held back.
- The retries of a section are those of its kind: `on fail transient { retry
  3 }` is three more tries after transient failures, however many other
  failures the task has had. The plain `on fail` counts the failures that no
  section took charge of.

**Which one plays.** For a failure of a kind, the levels are read nearest
first, as always: the task's own `on fail`, its agent's, then the workflows
around it. A level that has a section for the kind plays it. A level that has
a plain `on fail` and no section for the kind plays the plain one, and the
levels beyond it are not read. A level that has only sections for other kinds
says nothing of this one, and the next is read. So a program that writes no
section is exactly as it was, and a section in a workflow does not take a
task's plain `on fail` from it.

**A tool failure that ends the attempt, and one that does not.** A tool that
fails is told to the agent, which goes on, as it always did. When the policy in
force has a section for the failure's kind, it instead ends the attempt: the
section is played, not the model. `validation` is how the model hears the
contract: the next attempt is told what failed and, for a tool the program
declares, what the tool takes. A model that fails (its provider answered an
error) always ends the attempt, and has its kind.

**What a message reads.** The `notify` and `ask` of an `on fail`, plain or by
kind, can read: `failure` (the kind, as text: `auth`), `source` (the tool set,
`crm`, or the agent's provider for a model), `failed_tool` (`crm.add_note`,
empty for a model), `failure_status` (the HTTP status, empty if none) and
`failure_reason` (what it said). A name the program has of its own is the
program's. The kind is also on the journal's `task.attempt_failed`,
`task.failed` and `tool.returned`, in `leash status` (`cost.failures` counts
the refused attempts by kind), in the lines of `leash status`'s tree (`[auth]
...`) and in the trace (`leash.failure.kind`). A loop that sets items aside
can read it: `isolated as lost with kind` makes each item of `lost` a
`(Int, Text, Text)`, (position, reason, kind), and `item.failed` carries it.

**A question is one for a source.** An `ask` in a section is put once for the
kind and the source (`fail:auth:crm`) however many tasks meet the failure: a
credential that lapsed under three tasks of a parallel loop is one question
to the owner, and its answer is each task's.

**A tool that is not connected is not called again.** The first time a tool
says it is not connected (kind `unavailable`), the engine gives up on it for
the run: `tool.broken` is written, and from then on the tool is not offered to
a model at the start of an attempt (and not on later turns, for a model whose
tools the engine writes into the prompt), a call to it anyway (from a model
that was offered it earlier in the same attempt, from a `call` step) is
answered by the engine without reaching the tool (`tool.denied` with
`broken`), and `leash status` lists it under `cost.tools_broken`. The journal
holds it, so a resumed run and a replay keep it. A section for `unavailable`
ends the attempt on the first of these.

**The engine's own retries.** A service that answers 429, 500, 502, 503 or
529 is asked again by the engine itself before the run hears of it (up to six
tries of an `api` tool, four of a model, waiting `Retry-After`, or 2s, 4s,
... , at most 20 seconds a try). That is the transport's patience and it is
unchanged: only what is still failing after it is read as a kind, and an
`on fail transient` with `backoff` is for the longer wait that follows it.
One difference, for a program that writes an `on fail quota`: a service that
asks for more than 20 seconds (`Retry-After`) is not waited for in process
and not asked again at once; its failure, with `(retry after 3600s)` in what
it said, goes to the program, whose `wait` holds the work as long as it
says. For any other program the engine waits as it always did. A test, or an
embedding, that wants no sleeping says so with `Engine::without_sleeping()`.

**What is kept.** The plan is fixed before the run as ever: a section is part
of the file and of its plan. Nothing the kinds add is decided by the clock or
by chance except the moment a hold ends, which is written before it begins.
A run played again from its journal calls no model and no tool: the failure
that took place, its kind, the holds and the answers to its questions are
read back, and `tool.broken` is read back as well.

`on event` listens to what happens inside the workflow. It does not see the run
begin or end around it (`before workflow`, `on finalize` and `on error` are for
that), nor what hooks themselves do.

**What a hook's message reads.** A hook of a workflow is played at every
step below it, so its message may name anything the workflow reads or
produces: its inputs, the context, what any of its steps gives a name to.
What is not there yet when the message is written shows as `{?}`. A name
that nothing in the workflow bears is refused, with the closest one. A
task's own `on fail` reads what the task can read; an agent's reads what
the agent is given; what a `timeout` tells people reads what its step can.

`before`, `after`, `on event`, `on fail` and `gate` hold for everything the
workflow contains. `on error` and `on finalize` hold only for the workflow that
declares them, and do not fire while it waits for a person. `on error` observes
the failure; it does not turn it into a success.

`on cancel` is played when the run is told to stop ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) while the
workflow is under way: once, for each such workflow, the innermost first.
It tidies up and tells; it does not go on with the work, so it holds only
`log`, `notify` and `call`. `on finalize` is played after it, with the
status `cancelled`; `on error` is not: a run that was stopped did not fail.
`on event` does not listen to `run.cancelled` or `workflow.cancelled`:
`on cancel` is the hook for that.

`call name` sends a POST to the `handlers` block that declares the name, with
the hook, the step, the status, the reason, the output and the visible values.
The call is written to the journal first: it leaves at most once per run. A
handler's error is an event (`handler.failed`).

<!-- spec:end -->

## The specification: what the compiler refuses

<!-- spec:begin "10. What the compiler refuses" level=3 -->

### 10. What the compiler refuses

- a task written out with no `ensure`; a task resting on `judge` alone (a
  `rubric` is a `judge`); a `rubric` that is not declared, that has no criterion
  or only `should`s, or says one twice; `learns:` of a store that is not
  `lessons`, of a task with no `ensure`, with `last` outside 1 to 20; `teaches:`
  of a task that does not learn; `remembers:` of a `lessons` store;
- a task with no agent, in a program that has several or whose one agent
  takes an input; a task written with its goal alone and given no name
  (`let name = task "..."`), or that says its goal again between its
  braces;
- a text opened with three quotes and not closed with three; a text file
  imported with inputs that never reads one of them, or reads a name it is
  not given;
- an agent given too many values, too few, or one of the wrong type; one
  named bare that takes an input nothing gives; a workflow that names its
  agents twice, or one agent twice; an agent whose `system` text reads
  anything but its inputs and imported texts; an input used for a setting
  that takes none (`key: secret`); an agent whose `on fail` escalates to
  itself, or agents whose policies hand a task round in a ring;
- a value given by a name the workflow or the agent does not have, given
  twice, or in order after one given by name; an input with no default
  passed over;
- a value that holds an agent and is then given values, or is named like
  an agent of the program; anything but an agent where one works;
- a task that rests on the `on fail` of its agent, when that agent is a
  value that may be an agent with none: one named anywhere the value comes
  from, or, when a task, a person or a tool chooses it, any agent of the
  program;
- an input of a nested workflow that does not say its value;
- a `notify` or an `ask` whose message reads a name nothing bears where it
  is played;
- a schedule that gives an input the workflow does not have, or a value
  that is not written out;
- an `on fail` that neither tells nor asks anyone;
- an agent, tool, role, type, handler or imported text that is not declared;
- a skill whose folder is missing, outside the program, a link, or holds no
  valid SKILL.md; an agent with a skill that is not declared ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents));
- a `memory` whose type is not a record, whose `by` field is missing or is not
  a text or a number, or has a field with no blank; a task that `remembers`
  a subject it did not read, a field the record does not have, or
  untrusted text in a field not marked `untrusted` ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access));
- a name read before it is produced;
- an autonomy looser than the parent's, an access wider than the parent's;
- a workflow that starts itself; a workflow that does not produce its output;
- a step written after `return` (it would never be played);
- two steps of the same name in a workflow; a type that contains itself;
- a method that does not exist (`.size(…)`), an event that does not exist
  (`on event task.finished`), a `gate` that matches no declared tool;
- a test that speaks of what does not exist, or expects nothing;
- a `start` with no `await` in the same block, a result read before its
  `await`, an `await` out of turn;
- a workflow that would begin itself again, through a `spawn` or a ring of
  signals;
- a `schedule` or an `on signal` in a nested workflow, for a role that may not
  run it, or on a workflow with an input nobody would be there to give;
- a cron that never comes, a time zone that does not exist;
- a `rule` that reads anything but what it is given, calls a tool, or asks
  itself; a rule asked with the wrong number or type of values;
- a line of the `policy` that could never apply: a tool or a role that does
  not exist, a money limit in a currency no agent is priced in, or with an
  agent that has no price; two `sign journals with` lines;
- an `eval live` with no `judge` or no `score`, a judge that is not an agent
  of the program, a workflow that does not exist, a share not above 0% and up
  to 100%, a score named twice;
- a task offered a tool that the `policy for` an agent denies, where that agent
  may perform it ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *Policy for one agent*); a `policy for` an agent that does
  not exist; a `quorum` of fewer than two people, or a `by` role outside it;
  a limit `per` a key the tool does not take; a `business_hours` outside a
  gate of the policy, or a time zone that does not exist;
- data in flight ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)) and egress ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)): a `mask`, `deny` or `allow` line that
  names an agent, a tool or a kind that does not exist, masks `secrets`, or is
  an `allow` with no `deny` to be an exception to; a `call` that gives a tool
  data its policy shuts out of it, and a task that reads such data and is
  offered the tool; a literal address of a tool set, handler or agent that
  `egress` does not allow, a host that is no host, a task offered a tool an
  agent that may perform it may not reach;
- injection hardening ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)): an agent that is `quarantined` and is offered a
  tool, has a result that can hold text outside `untrusted` fields, is
  `remote`, has skills or escalates; a `spotlight` that marks nothing
  untrusted; a task that reads private data and untrusted text and is offered
  a tool that reaches the network, with no `approve` in front;
- a signal emitted with the wrong type, a listener whose first input is not
  the signal, a metric posted with the wrong type, a `target` that is not a
  condition on the metrics;
- in a workspace ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)): a member that is not there, a `use` of a name another
  member does not make `public`, a signal declared by two members, a signal
  heard that no member emits and `outside` does not list, a ring of signals
  from one member to another and back, a `public` name made of one that is not;
- `explore` without `pick`, or with fewer than 2 or more than 8 candidates;
- a text that is not one of a type's choices, a choice said twice; any text
  given where one of a few texts is wanted, unless it is written out and is
  one of them; two such types compared with each other; a type named like
  one of the language's own;
- a task that `requires` a tool it does not list; an `example` of another
  type than the result's;
- house rules ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)): an agent that attaches a `rules` set that does not exist,
  or names one twice; a persona field two sets or an agent say differently
  of, or a persona language the engine cannot check; a rule that does not
  read as a check of a `Text` over `out`, or reads anything else of the
  program; rules on an agent none of whose tasks gives a `Text`; a persona on
  a `remote` agent; a `seed` on an Anthropic agent, any model setting on a
  `remote` agent or `temperature` or `top_p` out of range; a `moderation` or
  `injection_scan` block with both or neither of `url` and `tool`, a protocol
  the engine does not speak, or a tool that does not take `text: Text` and
  answer a `Text`;
- `escalate to` an agent that is not declared, or out of its place;
- a `fix` that calls a tool or gives another type than the result's;
- a set of tools named `leash`, a test that says what one of the engine's own
  tools answers, a task whose result is named like one of its tools;
- a tool of an MCP server given a contract with no `describe` or no `input`,
  a contract on a handler, two inputs of one name; `use tools` naming a tool
  the engine does not bring;
  a `call` that does not give a tool what its contract takes;
- under `tools verified only`, a tool with no contract, no test or no lock;
- a `call` of a tool that acts given a value untrusted text reached, and a
  task that reads untrusted text, or may read the answer of an `untrusted`
  tool, offered a tool that acts, unless the policy has a person approve it;
  a `.vouch` with no reason written out; a tool that says both `acts` and
  `reads`, or either twice; a `require` with no `else` words, one that reads
  anything but the tool's inputs or is not a condition; a `call` written out
  in full that does not meet one; a `limit total` of a tool, or an input of
  it, that does not exist or is not an `Int`;
- an `expose` that is not in a workflow of the file, whose path is not
  plain words under `/`, is one of the server's own, ends in `runs` or
  `socket`, or lies inside another's; one with no role, a role that is not
  declared or may not run the workflow; one that is neither `open` nor has
  a `key`, or both; a `key` that is not the name of a variable; a `limit`
  below one or per anything but a second, minute, hour or day; an origin
  that is not `scheme://host`; a `wait` outside 1s to 10m; on a workflow
  that needs a context, or one whose input holds an agent and has no
  default;
- a `remote` agent with no `url`, or given `model`, `system`, `thinking`,
  `max_tokens` or `tool_calls`; a `timeout` on an agent that is not
  remote, or outside 1s to 24h; `tools`, `requires` or `answer` on a task
  done by a remote agent;
- an `fn` that reads anything but its inputs, gives another type than it
  says, names one thing twice between its braces, begins with a capital, or
  is named like something else; one called with the wrong number or type
  of values, or named where an agent works;
- an `enum` with no shape, a shape said twice or said by two enums, one
  that begins with a small letter, carries one part twice or a part named
  `is`, or is named like a type, a rule or an `fn`; a shape given the wrong
  parts; a part read with a `.`; an enum built like a record;
- what may be none read as if it were there (`.len`, `+`, a comparison with
  a value, the plain type wanted); `??`, `?.` or `== none` asked of what is
  never none; `T??`; `Approval?`;
- an `if` that gives a value and has no `else`, or two sides of different
  types; a condition that is not true or false;
- a `match` that leaves a value with no arm, an arm no value can reach, a
  pattern that is not of the type matched, a shape that is not of any enum
  or taken with the wrong parts, a `|` whose sides give different names,
  arms of different types; as a step, a last arm with an `if`;
- a tuple of fewer than two values, a part read past its end or of what is
  not a tuple, one taken apart into the wrong number of names or while it
  may be none, an agent kept in one;
- a type that takes types written without them, with too many or too few,
  or given a larger one of itself without end; a type taken under the name
  of a type or a trait of the program, or twice; anything read of a type an
  `fn` takes that not every type has; one name given two types in one call;
- a method that does not take `self` first, is named like one of the
  language's own or like another method of its type, is asked of a type
  that has none of that name, of what may be none, or of a value whose type
  nothing says; one given too many values, too few, one of the wrong type,
  a value by name or `x => …`; an `impl` of a type that is not declared, of
  a list or a tuple, or of one `Page<Lead>` rather than every `Page<T>`;
- a trait declared twice, with no method, with one said twice, or taking a
  type; an `impl` of a trait that leaves out a method the trait only names,
  writes one otherwise than the trait says it, adds one the trait does not
  have, or answers twice; a trait written where a type goes; an `fn` used
  with a type that does not answer to what it asks, or that passes on a
  type of which it asked nothing;
- a type that holds itself with no way for a value to end.

Errors show the line and, for a misspelt name, the closest one.

<!-- spec:end -->
