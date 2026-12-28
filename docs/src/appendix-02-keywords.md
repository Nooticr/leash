# B. Keywords

This appendix lists the words of the Leash language. They come in three
kinds:

- **Reserved words** say something to the language wherever they stand.
  They are never the name of a value, a function, a type or an agent.
- **Words of one place** mean something only where a form expects them
  (`to` in `limit … to 20`, `note` at the start of a step) and are plain
  names anywhere else.
- **Names the engine gives**, such as `today` and `result`, are values that
  are there without being declared.

Each word links to the chapter that explains it. The
[Reference](appendix-01-reference.md#every-keyword) gives each its exact form.

## Reserved words

Do not use these as names. The compiler refuses the ones a value or a step
could be read as:

- `true`, `false`, `none`, `self`, `Self`, `if`, `else`, `match`, `for`,
  `in`, `let`, `fn`, `return`, `yield`, `not` and `and` never name anything
  a program declares: a value, an input, an `fn`, an agent or a workflow
  (`let if = 1` is refused: `` `if` is a reserved word of the language, and
  cannot name a value ``);
- the words that begin a step (`run`, `call`, `ask`, `say`, `wait`,
  `fail`, `ensure`, `emit`, `spawn`, `await`, `repeat`, `until`) never name a
  value, an input, an `fn` or the item of a loop. A
  workflow or an agent may still be called `ask`, since it is named where a
  step cannot begin (`run ask(...)`). `task`, `agent` and `workflow` may name a
  value or an input (`delegate(task: Text)`): callers send these words;
- the built-in types are never the name of a type (a `type Text { … }` is
  refused: `` `Text` is a type of the language ``).

The other words below are accepted as names (a value may be called `rule` or
`policy`), but an editor will not rename anything to one of them: treat
every word below as taken.

### Declarations

| Word | What it does | Chapter |
|---|---|---|
| `workflow` | declares a workflow: inputs, a typed result, steps | [Declaring a workflow](ch04-01-declaring.md) |
| `main` | the workflow started when none is named | [Hello, world!](ch01-02-hello-world.md) |
| `task` | work done by an agent, with a typed result | [Tasks](ch06-01-tasks.md) |
| `agent` | declares an agent; `agent:` names the one a workflow uses | [Declaring an agent](ch05-01-declaring.md) |
| `type` | declares a record, or a choice of a few words | [Records](ch07-01-records.md) |
| `enum` | declares a type that is one of several shapes | [Choices and `enum`](ch07-02-enums.md) |
| `fn` | declares a pure function | [Functions](ch03-03-functions.md) |
| `rule` | a named condition; in a policy, how far an agent acts alone | [`ensure`](ch06-02-ensure.md), [Autonomy rules](ch09-03-autonomy.md) |
| `trait` | what several types can do | [Generics, traits and methods](ch07-04-traits.md) |
| `impl` | the methods of a type | [Generics, traits and methods](ch07-04-traits.md) |
| `self` | inside an `impl`, the value a method is asked of | [Generics, traits and methods](ch07-04-traits.md) |
| `Self` | inside an `impl` or a `trait`, the type itself | [Generics, traits and methods](ch07-04-traits.md) |
| `tools` | declares a tool server; a task's list of tools | [Declaring tools](ch08-01-declaring.md) |
| `api` | declares tools that are plain HTTP requests | [Declaring tools](ch08-01-declaring.md) |
| `handlers` | the application's own hooks, reached by POST | [Declaring tools](ch08-01-declaring.md) |
| `signal` | declares something that can happen, with a type | [Signals](ch11-01-signals.md) |
| `policy` | what holds for every run: approvals, gates, limits | [Approvals and gates](ch09-02-approvals.md) |
| `team` | a goal, figures and targets shared by workflows | [Shared figures and team rules](ch11-04-figures.md) |
| `test` | plays a run with scripted agents and people | [Tests](ch14-01-tests.md) |
| `use` | declares roles, context values, the engine's tools | [Roles and `ask`](ch09-01-ask.md) |
| `import` | brings in a file | [Files and modules](ch13-01-files.md) |
| `public`, `private` | who may reach a declaration of a module | [Files and modules](ch13-01-files.md) |
| `expose` | puts a workflow at a path of the server | [Serving](ch15-02-serving.md) |
| `route`, `reply`, `body` | puts a workflow at a plain address: a page, a form, a JSON call | [Serving](ch15-02-serving.md#pages-and-calls-of-your-own-route) |
| `signed_in`, `claims`, `introspect` | takes callers who signed in elsewhere, reads inputs from who they are, and asks that place whether their token is still good | [Serving](ch15-02-serving.md#callers-who-signed-in-signed_in) |
| `access` | who may start, watch and answer a workflow | [Roles and `ask`](ch09-01-ask.md) |
| `answer` | in an `access`: who may answer one question, whoever it is put to | [Who may answer](ch11-08-people.md#who-may-answer-answer-finalise) |

### Steps

| Word | What it does | Chapter |
|---|---|---|
| `let` | gives a value a name | [Values and `let`](ch03-01-values.md) |
| `say` | a line for whoever follows the run | [The plan](ch04-02-the-plan.md) |
| `call` | the engine calls a tool itself | [Declaring tools](ch08-01-declaring.md) |
| `run` | plays another workflow and waits for it; in a test, the run to play | [Calling workflows](ch04-03-calling.md) |
| `start` | begins a workflow beside what follows | [Calling workflows](ch04-03-calling.md) |
| `await` | waits for a workflow begun with `start` | [Calling workflows](ch04-03-calling.md) |
| `spawn` | begins a separate run and goes on | [Calling workflows](ch04-03-calling.md) |
| `ask` | a question to a person | [Roles and `ask`](ch09-01-ask.md) |
| `wait` | waits for a while, or for a signal | [Waiting](ch11-02-waiting.md) |
| `connect` | acts on a person's own account at a service, once they have signed in there; `connect shop with token`: with a key the run is given | [On a person's own account](ch08-06-accounts.md), [With a key the run is given](ch08-07-given-keys.md) |
| `per run` | in the place of a key's variable: the run is given it | [With a key the run is given](ch08-07-given-keys.md) |
| `emit` | says that a signal happened | [Signals](ch11-01-signals.md) |
| `sent within` | after an `emit`: the step waits until the signal has gone out, and fails if it cannot | [Until it has gone](ch15-02-serving.md#until-it-has-gone-sent-within) |
| `post` | sets or adds to a team metric | [Shared figures and team rules](ch11-04-figures.md) |
| `try`, `try within` | several steps that are one piece of work, tried again together or gone on without; and how long they may take | [`on fail`](ch10-01-on-fail.md#several-steps-that-are-one-piece-of-work-try) |
| `fail` | stops the workflow, failed, with a reason, and with `as <kind> code "…"` where it says them | [`on fail`](ch10-01-on-fail.md) |
| `ensure` | a condition a result must meet | [`ensure`](ch06-02-ensure.md) |
| `return` | what the workflow hands back, at its end or from a branch | [Declaring a workflow](ch04-01-declaring.md) |
| `yield` | the value a block or a loop's round hands out | [Control flow](ch03-05-control-flow.md) |

### Control flow

| Word | What it does | Chapter |
|---|---|---|
| `if`, `else` | a branch, or one of two values | [Control flow](ch03-05-control-flow.md) |
| `match` | chooses by pattern, as a step or a value | [`match` and patterns](ch07-03-match.md) |
| `for`, `in` | a loop over a list | [Control flow](ch03-05-control-flow.md) |
| `parallel` | steps side by side, or branches with `and`; `for … parallel N` | [Side by side](ch11-05-side-by-side.md), [Control flow](ch03-05-control-flow.md) |
| `race` | ways side by side, joined by `or`: the first to end counts, and the others are stopped | [Side by side](ch11-05-side-by-side.md) |
| `repeat`, `until`, `untold` | a loop that ends on a condition; its tasks are told nothing of it | [Control flow](ch03-05-control-flow.md) |

### Failures and hooks

| Word | What it does | Chapter |
|---|---|---|
| `on` | begins a hook: `on fail`, `on error`, `on signal`, `on event`… | [`on fail`](ch10-01-on-fail.md) |
| `notify` | tells a role, in a hook or `on fail` | [`on fail`](ch10-01-on-fail.md) |
| `retry` | tries a failed task again | [`on fail`](ch10-01-on-fail.md) |
| `abort` | stops the run, in `on fail` or an `ask`'s choices | [`on fail`](ch10-01-on-fail.md) |
| `escalate` | `escalate to`: hands a failed task to another agent | [`on fail`](ch10-01-on-fail.md) |

### Tasks and checks

| Word | What it does | Chapter |
|---|---|---|
| `goal` | what a task asks; what a team works towards | [Tasks](ch06-01-tasks.md) |
| `prompt` | in place of `goal`: the words sent to the model as they are written | [Tasks](ch06-01-tasks.md#sent-as-it-is-written-prompt) |
| `by` | the agent of one task; the key of a queue or a watch | [Tasks](ch06-01-tasks.md) |
| `should` | a condition asked for once more and never refused; a criterion of a rubric that refuses nothing | [`ensure`](ch06-02-ensure.md) |
| `check` | inside `ensure`: the engine calls a tool to check | [`ensure`](ch06-02-ensure.md) |
| `judge` | inside `ensure`: a model judges | [Judges](ch06-03-judges.md) |
| `quorum` | how many judges, or how many people, must say yes | [Judges](ch06-03-judges.md), [Approvals and gates](ch09-02-approvals.md) |
| `rubric` | named criteria, each judged on its own | [Judges](ch06-03-judges.md) |

### Values and types

| Word | What it is | Page |
|---|---|---|
| `none` | no value, for an optional type | [Optional values](std/optional.md) |
| `true`, `false` | the two `Bool` values | [Bool](std/bool.md) |
| `Text` | the type of texts | [Text](std/text.md) |
| `Int` | the type of whole numbers | [Int](std/numbers.md) |
| `Number` | the type of numbers that need not be whole | [Number](std/number.md) |
| `Money` | the type of amounts with a currency | [Money](std/money.md) |
| `Duration` | the type of lengths of time: `90s`, `1h30m` | [Time and durations](std/time.md#durations) |
| `Secret` | the type of a key or a token that a run is given | [With a key the run is given](ch08-07-given-keys.md) |
| `Json` | the type of any JSON value | [Json](std/json.md) |
| `Bool` | the type of `true` and `false` | [Bool](std/bool.md) |
| `List` | `List<T>`, the type of lists | [List](std/list.md) |
| `Url`, `Audio`, `Image` | an address, a recording, a picture | [Approval and other built-in types](std/builtin-types.md) |
| `Video`, `Document`, `Model3D`, `File` | a video, a document, a 3D model, any file | [Approval and other built-in types](std/builtin-types.md#video-document-model3d-and-file) |
| `Approval` | a person's yes, from an `ask` | [Approval and other built-in types](std/builtin-types.md#approval) |
| `result` | in a test or an eval, what the run handed back | [Tests](ch14-01-tests.md) |
| `not`, `and` | reserved, and not operators: write `!` and `&&` | [Operators](appendix-03-operators.md) |

`Agent` is a built-in type too ([Approval and other built-in
types](std/builtin-types.md#agent)), but it is not on the reserved list.

## Words of one place

These mean something where a form expects them, and are plain names
anywhere else: a value may be called `note` or `limit`.

### Workflows, tasks and agents

| Word | Where, and what it does | Chapter |
|---|---|---|
| `agents` | a workflow's setting: several agents for one workflow | [Declaring a workflow](ch04-01-declaring.md) |
| `budget` | credits, time and money for one workflow | [Declaring a workflow](ch04-01-declaring.md) |
| `undo` | how a step is taken back when the workflow fails or is stopped; alone, the engine puts back the `note`, `remember` or `add` above it | [Putting right what was done](ch10-03-undo.md) |
| `system` | an agent's or a task's own instructions | [Declaring an agent](ch05-01-declaring.md) |
| `from` | an agent that starts from another | [Variants, fallbacks and agent values](ch05-03-variants.md) |
| `persona` | role, voice and language of an agent; the language is checked | [Declaring an agent](ch05-01-declaring.md) |
| `rules`, `forbid`, `disclose` | house rules attached to an agent: what must not hold, words added to every text | [Declaring an agent](ch05-01-declaring.md) |
| `skill`, `skills` | a folder with a SKILL.md, and the skills an agent may load | [Declaring an agent](ch05-01-declaring.md) |
| `quarantined` | an agent that reads untrusted text and answers only in the program's words | [Untrusted text and acting tools](ch08-02-untrusted.md) |
| `record` | an agent's setting: `record: result` keeps its words out of the run's journal | [Declaring an agent](ch05-01-declaring.md#record-result) |
| `reads` | what a task is given to read; a tool that only reads; in a `tools` set, the tools that only read | [Tasks](ch06-01-tasks.md), [Untrusted text and acting tools](ch08-02-untrusted.md) |
| `answer` | a task setting (`answer: [calc]`); in a test, a person's answer | [Tasks](ch06-01-tasks.md), [Tests](ch14-01-tests.md) |
| `best` | `best of N`: candidates, and another agent picks one | [Best of N, lessons and learning](ch06-04-learning.md) |
| `explore`, `at least`, `pick` | a task that explores (`explore: 3 at least 1`: how many have to pass), and the step that picks | [Best of N, lessons and learning](ch06-04-learning.md) |
| `learns`, `lessons`, `teaches` | what was refused before, kept and shown to a task | [Best of N, lessons and learning](ch06-04-learning.md) |
| `sample` | a judge that looks at a share of the results | [Judges](ch06-03-judges.md) |
| `with` | what a judge is shown besides the text | [Judges](ch06-03-judges.md) |
| `cascade` | judges asked one after another | [Judges](ch06-03-judges.md) |
| `isolated` | `for … isolated as`: a loop whose items fail alone | [Control flow](ch03-05-control-flow.md) |
| `as it comes` | `for s in reply.sentences as it comes`: a loop that begins while the answer is still being written | [Control flow](ch03-05-control-flow.md#an-answer-as-it-is-written) |
| `trip`, `never` | `for … isolated as lost trip 5`, `trip 5 in all`, `trip 10% of all`: when failures stop the loop and fail the run (never, unless said) | [Control flow](ch03-05-control-flow.md) |
| `work` | `work(look)`: what the agent of that task did: its calls, its log, and how far its answer had got | [Several agents](ch05-03-variants.md#what-the-one-before-did-worktask) |
| `previous`, `round` | what a name was the round before; the round's number | [Control flow](ch03-05-control-flow.md) |

### Tools and data

| Word | Where, and what it does | Chapter |
|---|---|---|
| `tool` | a tool contract inside `tools` or `api` | [Declaring tools](ch08-01-declaring.md) |
| `db`, `sql` | a set of tools that are statements on a database; the statement of one | [Databases](ch08-08-databases.md) |
| `require` | a condition on a tool call's arguments, on the inputs of a workflow, or before a task | [Declaring tools](ch08-01-declaring.md), [Tasks](ch06-01-tasks.md#what-must-hold-before-it-require), [What the inputs must meet](ch04-01-declaring.md#what-the-inputs-must-meet-require) |
| `fails` | in a tool contract: how a failure is classed | [Kinds of failure](ch10-02-kinds.md) |
| `untrusted` | text written by someone outside the program; in a `tools` set, the tools that answer it | [Untrusted text and acting tools](ch08-02-untrusted.md) |
| `as` | in `use:` of a `tools` set: the program's name for a tool its server names otherwise | [Declaring tools](ch08-01-declaring.md) |
| `acts` | a tool that changes something | [Untrusted text and acting tools](ch08-02-untrusted.md) |
| `once` | a tool that does a thing once: not again in a later attempt of the task; with `by <input>`, once for each value whichever run asks; in a `tools` set, the tools that do | [Declaring tools](ch08-01-declaring.md#done-once-across-attempts-and-across-runs) |
| `retries`, `idempotent` | `retries idempotent only` in a policy: a task that can be tried again is offered no tool that acts unless it is `once` | [Declaring tools](ch08-01-declaring.md#done-once-across-attempts-and-across-runs) |
| `spotlight` | marks the text from outside in what a model reads | [Untrusted text and acting tools](ch08-02-untrusted.md) |
| `pii`, `secret` | after a type: it holds personal data, a secret | [Protecting data](ch08-03-data.md) |
| `mask`, `allow`, `deny` | in a policy: what a model or tool may have of the data | [Protecting data](ch08-03-data.md) |
| `egress` | in a policy: the hosts the engine may speak to | [Protecting data](ch08-03-data.md) |
| `moderation`, `injection_scan` | where the engine's screens ask | [Untrusted text and acting tools](ch08-02-untrusted.md) |

### People, policy and approvals

| Word | Where, and what it does | Chapter |
|---|---|---|
| `label`, `show` | the question an `ask` puts, and what it shows | [Roles and `ask`](ch09-01-ask.md) |
| `provide` | in an `ask` or `on fail`: a person supplies the value | [Roles and `ask`](ch09-01-ask.md) |
| `timeout`, `then` | how long an `ask` or a wait lasts, and what happens after (`notify`, `abort`, `skip`) | [Roles and `ask`](ch09-01-ask.md) |
| `approve`, `reject` | in a policy: a person says yes to each call; in a test, the answers | [Approvals and gates](ch09-02-approvals.md) |
| `gate` | a condition every matching tool call must meet | [Approvals and gates](ch09-02-approvals.md) |
| `limit`, `to`, `per`, `total` | a ceiling on calls, money, tokens or rounds, by window or key | [Approvals and gates](ch09-02-approvals.md) |
| `starter` | `not starter`: the person who started the run may not approve | [Approvals and gates](ch09-02-approvals.md) |
| `queued`, `as asked` | the call is put to its approver by a run of its own; `queued as asked`: they may not change its inputs | [Approvals and gates](ch09-02-approvals.md) |
| `not` | in the brackets of an `ask`: these people may not answer it | [Work given to people](ch11-08-people.md) |
| `claim`, `begin`, `pass`, `release`, `note`, `draft`, `share`, `suspend`, `resume` | what a person does with an open question, or with an item of a queue, besides ending it | [Work given to people](ch11-08-people.md#in-whose-hands-it-is) |
| `release`, `pass … to`, `restart`, `fresh`, `anyway` | as steps: the program moves a question that is open, or an item somebody has in hand | [Work given to people](ch11-08-people.md#what-the-program-does-to-it) |
| `connected` | in a test, `given calendar not connected`: who is not signed in to a service | [On a person's own account](ch08-06-accounts.md) |
| `away`, `back`, `cover` | in a test: somebody is not there, and who stands in | [Work given to people](ch11-08-people.md#somebody-is-away) |
| `edits` | in a test, `answer queued … with approve edits (…)`: the inputs an approver changed | [Approvals and gates](ch09-02-approvals.md) |
| `else … after` | `else admin after 4h`: a backup role for a question nobody answered | [Approvals and gates](ch09-02-approvals.md) |
| `skip`, `fail` | after `timeout`: an unanswered call is let go with a reason, or is a no | [Approvals and gates](ch09-02-approvals.md) |
| `refused` | `refused skip`: a person's no is told to the agent, which goes on | [Approvals and gates](ch09-02-approvals.md) |
| `keep`, `redact`, `after` | how long journals and notes are kept; what is scrubbed | [Approvals and gates](ch09-02-approvals.md) |
| `autonomy` | `auto`, `notify` or `ask` before a task runs | [Autonomy rules](ch09-03-autonomy.md) |
| `auto` | acts alone | [Autonomy rules](ch09-03-autonomy.md) |
| `never`, `always`, `may change`, `propose rule`, `because`, `when` | rules the owner can adjust, and proposals to change them | [Autonomy rules](ch09-03-autonomy.md) |
| `every action`, `even untrusted` | one rule over every tool that acts; a bound whose role's choice holds for untrusted text | [Autonomy rules](ch09-03-autonomy.md) |
| `before`, `after` | hooks played before or after each task | [`on fail`](ch10-01-on-fail.md) |
| `around`, `proceed` | steps before and after each step of a kind, and the step itself among them | [`on fail`](ch10-01-on-fail.md#steps-around-each-step-around) |
| `step` | in an `around`: the step it stands around, `step.name`, `step.given`, `step.output` | [`on fail`](ch10-01-on-fail.md#steps-around-each-step-around) |
| `backoff`, `jitter` | in `on fail`: wait before each retry, doubled (`by 3`, `plus 5s`, `up to 1m`); each cut by a part of its own (`jitter`, `jitter full`, `jitter decorrelated`), or made longer (`jitter 1s to 5s`) | [Kinds of failure](ch10-02-kinds.md) |
| `retry for` | in `on fail`: tries for so long, `retry for 1h backoff 1m` | [Kinds of failure](ch10-02-kinds.md#until-it-works-retry-unlimited) |
| `failures`, `on fail as` | what is done about failures, said once and used by name | [`on fail`](ch10-01-on-fail.md#the-same-policy-in-several-places-failures) |
| `skip` | in the `on fail` of a `call`: goes on without its answer | [`on fail`](ch10-01-on-fail.md#a-call-that-fails) |

### Teams, signals and work over time

| Word | Where, and what it does | Chapter |
|---|---|---|
| `where` | `wait for signal … where`: only signals that match | [Waiting](ch11-02-waiting.md) |
| `and` | `wait for signal order and payment`: one of each, that belong together | [Waiting](ch11-02-waiting.md#two-signals-that-belong-together) |
| `listen`, `quiet` | hears several kinds of signal, one after the other, until one that ends it, a condition, a time or a silence | [Waiting](ch11-02-waiting.md#hearing-several-signals-until-it-is-over-listen) |
| `stages`, `go to`, `at most` | steps under names, one played at a time, and which comes next | [Waiting](ch11-02-waiting.md#going-from-one-state-to-another-stages) |
| `begin again` | ends the run and begins a fresh one of the same workflow in its place | [A run that lives for years](ch11-06-long-lives.md) |
| `one per` | one run at a time for each account, file or conversation | [One run for each](ch11-07-one-for-each.md) |
| `shows`, `show` | what others see of a run while it goes on | [One run for each](ch11-07-one-for-each.md) |
| `status`, `tell`, `cancel`, `cancel every` | how another run stands; a word to its agents; stopping it, or all of a workflow | [One run for each](ch11-07-one-for-each.md) |
| `follow`, `every` | calls a tool again and again until a condition holds | [Waiting](ch11-02-waiting.md) |
| `watch`, `changed` | looks at a tool on a clock and emits what is new | [Watchers and follow-ups](ch11-03-watchers.md) |
| `webhook`, `from`, `any` | an address GitHub, Stripe, Slack and others call; each call says a signal | [Serving](ch15-02-serving.md#what-another-service-says-webhook) |
| `verify` | in a `webhook`: the word a service first asks with, to know the address is yours | [Serving](ch15-02-serving.md#what-another-service-says-webhook) |
| `events`, `send`, `to` | where the program's signals go besides: a web address, or a message broker | [Serving](ch15-02-serving.md#events-between-programs-cloudevents) |
| `operation` | after `to` or `hear` in an `events` block: a place by the name of an operation of the AsyncAPI document | [Serving](ch15-02-serving.md#an-operation-by-its-name) |
| `hear`, `group` | in an `events` block: what the program listens to at a broker (Kafka, RabbitMQ, MQTT, SQS and others), and the servers that share it | [Serving](ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others) |
| `data`, `registry`, `subscribe` | in an `events` block: values in Avro or Protobuf, the registry of their schemas, and what is said first over a WebSocket | [Serving](ch15-02-serving.md#avro-protobuf-and-a-schema-registry) |
| `schedule` | begins a workflow on a clock | [Watchers and follow-ups](ch11-03-watchers.md) |
| `zone` | at the top: the time zone of the run's day; in a `schedule`, the zone of its clock | [Time and durations](std/time.md#the-day-the-run-began-today-and-started) |
| `gather`, `until`, `skip`, `urgent` | on a signal: wait and take several at once, or as soon as there is enough; pass some over; begin at once for some | [Waiting](ch11-02-waiting.md) |
| `metric`, `target` | a figure the team reads and moves | [Shared figures and team rules](ch11-04-figures.md) |
| `workspace` | several programs that work as one organisation | [Workspaces and the organisation](ch13-02-workspaces.md) |
| `memory`, `remembers` | what the program remembers of each subject | [Memory and sessions](ch12-01-memory.md) |
| `recall`, `remember`, `forget` | steps that read, write and erase what is remembered, without an agent | [Memory and sessions](ch12-01-memory.md#reading-and-writing-without-an-agent) |
| `session` | the last turns of each conversation | [Memory and sessions](ch12-01-memory.md) |
| `knowledge`, `knows` | text the program holds, found before a model is asked | [Knowledge](ch12-02-knowledge.md) |
| `reuse` | a task's result, used again by later runs with the same words | [Notes and carried work](ch12-03-notes.md) |
| `notes`, `note`, `anyway` | values kept between runs, and a write over another run's | [Notes and carried work](ch12-03-notes.md) |
| `queue`, `add`, `defer`, `close`, `ready`, `status` | work carried between runs, and where an item stands | [Notes and carried work](ch12-03-notes.md) |
| `for` | after a queue: the roles whose people work its items | [Work given to people](ch11-08-people.md#a-queue-that-people-work) |
| `else emit`, `then emit` | on an item: a signal said once, when it is late, and when it is closed | [Notes and carried work](ch12-03-notes.md) |
| `take` | in a test: a person takes an item of a queue | [Work given to people](ch11-08-people.md#a-queue-that-people-work) |
| `owned by` | after a queue: the agent whose workflows take its items | [Notes and carried work](ch12-03-notes.md) |
| `helped by`, `at most N taken`, `at most N attempts`, `evidence` | after a queue: who may add evidence and comments; how many items held at once; how many runs may fail on one before it is set aside; the type of the evidence | [Notes and carried work](ch12-03-notes.md) |
| `priority`, `due`, `assign`, `stage`, `next`, `evidence`, `comment` | on `add`, `defer`, `close`, `mark`: what a work item says | [Notes and carried work](ch12-03-notes.md) |
| `mark`, `hand`, `refuse`, `figures()` | change a work item; give it to another queue with terms; say no to one handed; the work figures | [Notes and carried work](ch12-03-notes.md) |
| `lock`, `at most N` | at the top: what one run holds at a time, or a few | [Locks and unique ids](ch12-04-locks.md) |
| `guards` | after a lock: what nobody touches without holding it | [Locks and unique ids](ch12-04-locks.md#what-a-lock-is-for-guards) |
| `when … as`, `on change … as` | in a workflow: a run begins as a condition comes to hold, or at each change of something kept | [Notes and carried work](ch12-03-notes.md#something-changed-when-and-on-change) |
| `kept` | after a signal: how long it is kept for a run that is not waiting yet | [Waiting](ch11-02-waiting.md#exactly-once) |
| `first N` | on a `for`: enough items are enough, and the rest are stopped | [Side by side](ch11-05-side-by-side.md) |
| `holds` | above the steps of a workflow: a `hold` around all of them | [Locks and unique ids](ch12-04-locks.md#a-workflow-that-takes-its-own-lock) |
| `begin at once` | in a question, or after the `for` of a queue: whoever has it has begun it | [Work given to people](ch11-08-people.md#one-piece-after-another) |
| `draft` | in an `ask`: what the answer starts as, for a person to correct; in a test, half an answer somebody wrote | [An answer that starts from what is there](ch09-01-ask.md#an-answer-that-starts-from-what-is-there-draft) |
| `fresh` | in a test, after `pass`, `release` or `begin`: with nothing of what was drafted | [Work given to people](ch11-08-people.md#in-whose-hands-it-is) |
| `hold`, `shared`, `within` | plays its block while the run holds a lock, alone or with others who only read; how long it waits | [Locks and unique ids](ch12-04-locks.md) |
| `one of` | in a `hold`: the lock of any one of a list, and `-> who` it was | [Who does the work](ch12-05-who.md) |
| `oauth`, `basic`, `digest`, `aws`, `oci` | in an `api`, `tools`, an `agent` or an `events` block, in place of a `key`: how one signs in there. At the top, with a name: the same, for all that name it (`oauth: erp`) | [Declaring tools](ch08-01-declaring.md#a-service-that-wants-more-than-a-key) |
| `issuer`, `client`, `renew`, `register`, `revoke`, … | in an `oauth`: where one signs in and is known, and where a token is renewed, a program asks for its name and an account is given back | [Declaring tools](ch08-01-declaring.md#a-service-that-wants-more-than-a-key), [On a person's own account](ch08-06-accounts.md) |
| `documents` | in a sign-in with a name: the hosts whose documents `leash fetch` reads with it | [Documents at an address](ch13-04-documents.md) |
| `tls` | at the top: the certificate shown at some hosts, and whose word is taken for theirs | [Declaring tools](ch08-01-declaring.md#a-service-that-wants-a-certificate-tls) |
| `parameters` | in an agent: what its provider takes and Leash has no word for | [Declaring an agent](ch05-01-declaring.md#settings) |
| `metadata` | in an agent, a set of tools, a step or a program: kept for people and tools, read by no model | [Declaring an agent](ch05-01-declaring.md#settings) |
| `seed` | in an agent: a seed for its model; in `random(...)`: what the draw hangs on | [Locks and unique ids](ch12-04-locks.md) |
| `handoffs` | in a task: the agents it may be given to while it is worked on, with `a -> b` who may give it to whom | [Agents that work together](ch08-05-together.md#handing-a-task-over-handoffs) |
| `questions` | in a task given to a `remote` agent: the workflow that answers what it asks | [When the other agent asks back](ch05-02-providers.md#when-the-other-agent-asks-back) |
| `conversation` | in the head of a workflow: the session all its steps speak in; `conversation: none` keeps a step out | [One conversation for a whole workflow](ch12-01-memory.md#one-conversation-for-a-whole-workflow) |
| `conversation` | in a task given to a `remote` agent: the conversation it goes on in | [The same conversation](ch05-02-providers.md#the-same-conversation-and-an-answer-as-it-comes) |
| `a2a`, `call_back` | in an `api`: its tools are calls of Agent2Agent; the webhook the agent calls when a task goes on. `a2a: yes` in an `expose`: other agents may call the workflow | [An agent that is a service](ch08-01-declaring.md#an-agent-that-is-a-service) |
| `speakers` | in a task: the agents and people that talk, led by the task's own agent | [Agents that talk](ch08-05-together.md#agents-that-talk-speakers) |
| `led by` | after `speakers`: the role that says who speaks next | [People in a talk](ch08-05-together.md#people-in-a-talk) |
| `concurrent` | in an agent: how many requests to its model may be under way at once | [Settings](ch05-01-declaring.md#settings) |
| `rest` | in an agent: how long it is left alone once its service has failed so often | [A service that is down](ch10-02-kinds.md#a-service-that-is-down-rest) |
| `can` | in an agent: what it is good for | [Who does the work](ch12-05-who.md#whoever-can-can) |
| `within`, `quiet` | on a task or a `call`: how long one attempt may take (after `try`, or on a `run`: several steps, or a workflow); on an agent, an `api` or `tools`: how long nothing may come | [Kinds of failure](ch10-02-kinds.md) |
| `tenant`, `quota` | the client businesses one program serves | [Tenants](ch15-04-tenants.md) |

### Tests and evals

| Word | Where, and what it does | Chapter |
|---|---|---|
| `expect` | what a test checks at the end | [Tests](ch14-01-tests.md) |
| `returns` | what a scripted task, tool or judge answers | [Tests](ch14-01-tests.md) |
| `hands over to`, `says` | an agent gives a scripted task to another; a speaker's words | [Agents that work together](ch08-05-together.md) |
| `given` | a context value, metric or note as the run begins | [Tests](ch14-01-tests.md) |
| `given queue … has` | items in a queue before a test's run | [Notes and carried work](ch12-03-notes.md) |
| `given db … holds`, `expect db` | a database of the test's own, for the program's queries to be tried on | [Databases](ch08-08-databases.md#its-queries-tried-in-a-test) |
| `given … held`, `held shared`, `held for` | another run holds a lock as the test begins | [Locks and unique ids](ch12-04-locks.md#testing) |
| `costs` | in a test: what the turn of a task's model costs, `task draft costs 0.10 USD returns …` | [Limits](ch09-02-approvals.md#a-workflows-own-limit-in-money) |
| `takes`, `so_far` | `task draft takes 5m so_far "Dear" returns …`: how long an answer is in coming, and what is written meanwhile | [Side by side](ch11-05-side-by-side.md) |
| `when` | a line that answers only where its condition holds | [Tests](ch14-01-tests.md#a-task-in-a-loop-when) |
| `events … fails`, `sends` | whether an `events` block hands over what a step waits to see sent | [Until it has gone](ch15-02-serving.md#until-it-has-gone-sent-within) |
| `later` | time goes by in a test | [Tests](ch14-01-tests.md) |
| `cancel` | the run is told to stop | [Tests](ch14-01-tests.md) |
| `snapshot`, `of` | after `expect`: the value is the one kept in a file of `snapshots/` | [Tests](ch14-01-tests.md#snapshots-expect-snapshot) |
| `eval`, `cases`, `times`, `against`, `because` | measures how often real models get it right | [Evals](ch14-02-evals.md) |
| `trial`, `tries`, `takes` | a share of the real runs with another agent, and what each gave | [Evals](ch14-02-evals.md) |

## Names the engine gives

These are values, not keywords: they are there without being declared, in
the places listed.

| Name | Is | Where |
|---|---|---|
| `today` | the day the run began, `YYYY-MM-DD`, in the program's `zone` (UTC if none) | anywhere in a workflow ([Time and durations](std/time.md#the-day-the-run-began-today-and-started)) |
| `started` | the moment the run began | anywhere in a workflow |
| `round` | the round of a `repeat`, which signal of a `listen` this is, or which of the `stages` gone through, from 1 | inside a `repeat`, a `listen` or `stages` |
| `result` | what the run handed back | in a test's `expect`, an eval |
| `case` | the case being played | in an eval |
| `worked_out` | what a task's tools answered | in a task's checks |
| `failure`, `source`, `failed_tool`, `failure_status`, `failure_code`, `failure_title`, `failure_step`, `failure_path`, `failure_at`, `failure_reason` | what failed, where, and why | in an `on fail` message ([Kinds of failure](ch10-02-kinds.md)) |
| `tenant` | the profile of the client business the run is for | in a program that declares tenants |
| `received` | the signals that began the run: `id`, `at`, `by`, `priority` | in a workflow that listens for a signal ([Waiting](ch11-02-waiting.md)) |

`uuid()`, `random(a, b)`, `random(list)`, `in_turn(list)`, `least_busy(list)`, `worked(list)`, `present(list)`, `run_id()`, `run_version()`, `this_run()`, `env("NAME")`, `seal(text, key: K)`, `unseal`, `sign`, `signed` and `now()` are steps, written `let id = uuid()` and `let at = now()`:
what they give is written on the run's journal, and is the same when the run is
played again ([Locks and unique ids](ch12-04-locks.md), [Who does the work](ch12-05-who.md), [Side by
side](ch11-05-side-by-side.md#what-time-it-is-now)).

The functions of the language (`range`, `min`, `max`, `json_at`…) are not
keywords either; they are listed in [Built-in functions](std/functions.md).
`range`, `min` and `max` cannot be the name of an `fn`; the others give way
to a program's own `fn` of the same name.
