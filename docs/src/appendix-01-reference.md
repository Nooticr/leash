# Syntax reference

This page lists every construct of Leash: what you write, what it means, and
one small example. Every example on this page is a whole program that
`leash check` accepts, except those under
[Common mistakes](#common-mistakes-the-compiler-refuses), which it refuses on
purpose. Copy one, change it, and run `leash check` on it.

The full rules are in [SPEC.md](https://github.com/nooticr/leash/blob/main/SPEC.md).
Each entry links to its section there. Where this page and the SPEC differ,
the compiler is right, and the SPEC is the next place to look.

## Leash in one screen

### A complete program

A support desk. One agent sorts each message. A person approves refunds. A
test plays the whole run with no model and no key.

```leash
// A support desk: one agent sorts each message, a person approves refunds.

agent desk {                                   // who does the work
  provider: local                              // a model served on this machine
  model:    hub::text::qwen_0_5b               // from the engine's catalogue
}

use roles { owner }                            // who exists

type Kind = "refund" | "question"              // one of a few words
type Message { id: Text, body: Text }          // a record

workflow main(inbox: List<Message>) -> Text {
  agent: desk                                  // does every task below
  on fail { retry 2  notify owner "A message was left unsorted"  abort }

  replies = for m in inbox {                   // a loop gives a list
    kind: Kind = task sort {                   // a model's work, typed
      goal: "Is this a refund request or a question? {m.body}"
      unchecked: ok                            // a choice: no text to check
    }
    reply = if kind == "refund" {              // a branch gives a value
      ask owner -> ok: Approval { label: "Refund this order?"  show: m.body }
      yield "{m.id}: refund sent"
    } else {
      let answer = task "A short, friendly answer to: {m.body}" {
        ensure answer.words >= 5    else "a sentence, not a word"
        ensure answer.words <= 60   else "at most sixty words"
      }
      yield "{m.id}: {answer}"
    }
    yield reply
  }

  say "{replies.len} message(s) handled"      // a line for whoever watches
  return replies.join("\n")
}

test "a question gets an answer, a refund gets a yes" {
  run main(inbox: [Message { id: "m1", body: "Where is my parcel?" },
      Message { id: "m2", body: "Please refund order 7." }]) as owner
  task sort when m.id == "m1" returns "question"
  task sort returns "refund"
  task answer returns "Your parcel left this morning and arrives tomorrow."
  answer ok with approve
  expect done
  expect result.contains("m2: refund sent")
}
```

```sh
leash check desk      # what the compiler refuses
leash test desk       # play the tests, with no model
leash run desk inbox='[{"id": "m1", "body": "Where is my parcel?"}]'
```

What to notice:

- The file reads top to bottom. The order of the text is the order of the run.
- A `task` is work for a model. Its result has a type, and `ensure` says
  when it is done. The engine checks; the model does not.
- `on fail` says who is told when a task gives up. Every failure ends with a
  person told or asked.
- `if`, `match` and `for` give values. A block hands its value out with `yield`.
- A `test` says what each task and each person answers, and plays the real
  engine on it.

### Every keyword

| Keyword | Meaning | Section |
|---|---|---|
| `access` | who may start, watch and answer a workflow | [access](#access) |
| `add` | put an item in a queue, ready now | [Queue steps](#queue-steps-add-defer-close) |
| `after` | a hook played after each task or the workflow | [before and after](#before-and-after) |
| `agent` | declare an agent; `agent:` names the one a workflow uses | [agent](#agent) |
| `agents` | several agents for one workflow | [Workflow settings](#workflow-settings) |
| `answer` | a task setting (`answer: [calc]`); a test or eval line | [Task settings](#task-settings), [test](#test) |
| `allow` | in a `policy for` an agent: the only tools it may use; in a policy, an exception to a `deny` of data | [Policy for one agent](#policy-for-one-agent), [Data in flight](#data-in-flight) |
| `anyway` | `note x = v anyway`: write over another run's write | [note](#note) |
| `api` | a set of tools that are plain HTTP requests | [api](#api) |
| `approve` | in a policy: a person says yes to each call | [policy](#policy) |
| `around` | steps before and after each step of a kind | [around](#around) |
| `ask` | a question to a person (a step, or an `on fail` action) | [ask](#ask) |
| `autonomy` | `auto`, `notify` or `ask` before a task runs | [autonomy](#autonomy) |
| `always` | `answer t with approve always`: yes, and from now on | [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `await` | wait for a workflow begun with `start` | [start and await](#start-and-await) |
| `before` | a hook played before each task or the workflow | [before and after](#before-and-after) |
| `break` | leave the loop around: no later item is begun | [break and continue](#break-and-continue) |
| `budget` | credits, time and money for one workflow | [Workflow settings](#workflow-settings) |
| `by` | the agent of one task; the key of a queue or a watch | [Task settings](#task-settings) |
| `call` | the engine calls a tool itself; a hook calls a handler | [call](#call), [Hook actions](#hook-actions) |
| `check` | inside `ensure`: the engine calls a tool to check | [ensure](#ensure) |
| `close` | end an item of a queue, `done` or `blocked` | [Queue steps](#queue-steps-add-defer-close) |
| `connect` | act on a person's own account at a service from here on, once they have signed in there | [connect](#connect) |
| `continue` | end the item of the loop under way and go on with the next | [break and continue](#break-and-continue) |
| `delegates` | a task setting: the agents a task its agent makes may be given to | [Task settings](#task-settings), [Tasks and workflows an agent makes](#tasks-and-workflows-an-agent-makes) |
| `db` | a set of tools that are statements on a database | [db](#db) |
| `defer` | put an item in a queue, ready later | [Queue steps](#queue-steps-add-defer-close) |
| `disclose` | words the engine puts at the end of every text of an agent | [House rules](#house-rules) |
| `else` | the other branch; the words of an `ensure` or a `require`; `else wait` after a limit, or a task's `require`; `else skip` | [if](#if), [ensure](#ensure), [Limits over time and by key](#limits-over-time-and-by-key) |
| `emit` | say that a signal happened | [emit](#emit) |
| `evidence` | what proves a work item done; after a queue, its type | [Work items](#work-items-mark-hand-refuse) |
| `ensure` | a condition the result must meet | [ensure](#ensure) |
| `enum` | a type that is one of several shapes | [enum](#enum) |
| `escalate to` | hand a failed task to another agent | [escalate to](#escalate-to) |
| `eval` | measure how often real models get it right | [eval](#eval) |
| `egress` | in a policy: the hosts the engine may speak to, and no private address | [egress](#egress) |
| `expose` | put a workflow at a path of the server | [expose](#expose) |
| `fail` | stop the workflow, failed, with a reason | [fail](#fail) |
| `fails` | in a tool contract: how a failure is classed | [fails](#fails) |
| `fn` | a pure function | [fn](#fn) |
| `follow` | call a tool again and again until a condition holds | [follow](#follow) |
| `for` | a loop over a list | [for](#for) |
| `forbid` | a house rule: the condition must not hold of the result | [House rules](#house-rules) |
| `from` | an agent that starts from another | [from](#from) |
| `gate` | a condition every matching tool call must meet | [gate](#gate) |
| `goal` | what a task asks; what a team works towards | [Task settings](#task-settings), [team](#team) |
| `handlers` | the application's own hooks, reached by POST | [handlers](#handlers) |
| `hand` | give a work item to another queue, with terms to take and finish it | [Work items](#work-items-mark-hand-refuse) |
| `helped by` | after a queue: agents that add evidence and comments to its items | [queue](#queue) |
| `held` | in a test: `given account("A") held`, another run holds a lock | [lock](#lock) |
| `hold` | play a block while this run holds a lock | [hold](#hold) |
| `deny` | in a `policy for` an agent: tools it may not use; in a policy, data a model or a tool may not have | [Policy for one agent](#policy-for-one-agent), [Data in flight](#data-in-flight) |
| `if` | a branch, or a value | [if](#if), [if and match as values](#if-and-match-as-values) |
| `impl` | methods of a type | [impl](#impl) |
| `import` | bring in a file | [import](#import) |
| `injection_scan` | the engine's tool that scans a text for orders to a model, and where it asks | [moderation and injection_scan](#moderation-and-injection_scan) |
| `isolated as` | a loop whose items fail alone | [for](#for) |
| `judge` | inside `ensure`: a model judges (`judge by <agent>`, `judge by [a, b] quorum N` or `cascade`, `sample`, `with`, `judge … rubric NAME`) | [ensure](#ensure), [rubric](#rubric) |
| `best of` | a task setting: N candidates, another agent picks the best | [best of](#best-of) |
| `let` | give a value a name; at the top, name a model | [let](#let), [Models by name](#models-by-name) |
| `knowledge` | text the program holds, found before a task's model is asked | [knowledge](#knowledge) |
| `learns` | a task setting: shown what was refused before, from a `lessons` store | [Task settings](#task-settings), [lessons](#lessons) |
| `lessons` | what was refused, kept for the task that learns from it | [lessons](#lessons) |
| `knows` | a task setting: the knowledge it is given | [Task settings](#task-settings), [knowledge](#knowledge) |
| `limit` | in a policy: a ceiling on calls, turns, money, rounds | [policy](#policy) |
| `lock`, `guards` | what one run holds at a time, or a few; what nobody touches without it | [lock](#lock) |
| `makes` | a task setting: how many tasks and workflows its agent may make | [Task settings](#task-settings), [Tasks and workflows an agent makes](#tasks-and-workflows-an-agent-makes) |
| `match` | choose by pattern, as a step or a value | [match](#match), [if and match as values](#if-and-match-as-values) |
| `mark` | change what a work item says (priority, due, stage, next, evidence…) without taking it | [Work items](#work-items-mark-hand-refuse) |
| `memory` | what the program remembers of each subject | [memory](#memory) |
| `metric` | a figure the team reads and moves | [team](#team) |
| `moderation` | where the engine's `moderate` tool asks | [moderation and injection_scan](#moderation-and-injection_scan) |
| `note` | write a value kept for the next run | [note](#note) |
| `notes` | declare the values a workflow keeps between runs; at the top, under a name, notes every workflow shares | [notes](#notes) |
| `notify` | tell the people of a role, and go on; also an action of a hook or `on fail` | [notify](#notify), [Hook actions](#hook-actions) |
| `on fail` | what happens when a task fails | [on fail](#on-fail) |
| `on change` | begin a run each time something kept has changed | [when and on change](#when-and-on-change) |
| `on error`, `on finalize`, `on cancel` | hooks at the end of a workflow | [on error, on finalize, on cancel](#on-error-on-finalize-on-cancel) |
| `on event` | a hook on the run's events | [on event](#on-event) |
| `on ready` | begin a run when a queue has work ready | [on ready](#on-ready) |
| `on signal` | begin a run when a signal is emitted | [on signal](#on-signal) |
| `mask` | in a policy: the model reads placeholders for emails, phones and the like; the engine puts the values back | [Data in flight](#data-in-flight) |
| `never` | in a rule of the policy: the call is refused | [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `may change` | in a rule of the policy: who may move it, and how far | [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `every action` | in a rule of the policy: every tool that acts | [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `even untrusted` | after a `may change` line: the role's choice holds for calls that carry untrusted text | [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `package` | another program's folder, from git `at` a tag, branch or commit, or from a folder; its public names under its name, and the tools and agents it may bring | [package](#package) |
| `parallel` | steps side by side, or branches with `and`; `for … parallel N` | [parallel](#parallel), [for](#for) |
| `persona` | role, voice and language of an agent, told to its model; the language is checked | [House rules](#house-rules) |
| `per` | a window or a key of a limit: `per hour`, `per customer(to)` | [Limits over time and by key](#limits-over-time-and-by-key) |
| `pii` | after a type: it holds personal data (`pii(email)`); the compiler follows it | [pii, secret and spotlight](#pii-secret-and-spotlight) |
| `policy` | what holds for every run; `policy for <agent>` for one agent | [policy](#policy), [Policy for one agent](#policy-for-one-agent) |
| `quarantined` | an agent that reads untrusted text and can only answer in the program's words | [quarantined](#quarantined) |
| `record` | an agent's setting: `record: result` keeps its words out of the journal | [record](#record) |
| `quorum` | in an `approve`: this many different people must say yes | [Separation of duties](#separation-of-duties) |
| `priority`, `due`, `assign`, `stage`, `next`, `comment` | on `add`, `defer`, `close` or `mark`: what a work item says | [Work items](#work-items-mark-hand-refuse) |
| `post` | set or add to a team metric | [post](#post) |
| `propose rule` | a step: the run proposes a change to a rule; a person decides | [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `previous` | what a name was in the round or item before | [previous and round](#previous-and-round) |
| `work` | what the agent of a task did, for the steps after it | [work](#work) |
| `private`, `public` | who may reach a declaration of a module | [Modules, public and private](#modules-public-and-private) |
| `owned by` | after a queue: the agent whose workflows take and close its items | [queue](#queue) |
| `at most N attempts` | after a queue: how many runs may fail on an item before it is set aside (3 if not said) | [queue](#queue) |
| `at most N taken` | after a queue: how many of its items may be held at once | [queue](#queue) |
| `queue` | work carried between runs | [queue](#queue) |
| `quota` | what one tenant may use of a server: runs per window, concurrent runs, weight, money | [tenant](#tenant) |
| `race` | ways side by side, joined by `or`: the first to end counts, and the others are stopped | [race](#race) |
| `refuse` | the receiver of a handed item says no: it goes back, reopened | [Work items](#work-items-mark-hand-refuse) |
| `received` | in a workflow begun by signals: the id, moment and priority of each | [on signal](#on-signal) |
| `received(x)` | what the signal of the value `x` says of itself: `id`, `subject`, `source`, `type`, `time`, `expires`, `attributes`, and `trail`, all that led to it; none where no signal gave it. Of the item of a loop over `queue.ready` too | [emit](#emit) |
| `remembers` | a task setting: what it proposes to write to a memory | [memory](#memory) |
| `teaches` | in an `ask`: what the person says is kept as an example for a task | [lessons](#lessons) |
| `repeat` | a loop that ends on a condition | [repeat](#repeat) |
| `require` | a condition on a tool call's arguments, on the inputs of a workflow, before a task; inside a gate | [require](#require), [of a workflow](#require-of-a-workflow), [of a task](#require-of-a-task), [gate](#gate) |
| `release`, `pass`, `restart` | the program moves a question that is open, or an item somebody has in hand | [release, pass, restart](#release-pass-restart) |
| `retry` | try a failed task again | [Hook actions](#hook-actions) |
| `return` | what the workflow hands back | [return and yield](#return-and-yield) |
| `rubric` | named criteria, each judged on its own: `ensure judge by expert rubric brand_voice` | [rubric](#rubric) |
| `rule` | a named condition; in a policy, how far an agent acts alone on a tool | [rule](#rule), [Rules the owner can adjust](#rules-the-owner-can-adjust) |
| `rules` | a named set of house rules; `rules: [a, b]` on an agent attaches them | [House rules](#house-rules) |
| `route` | put a workflow at a plain address of the web: a page, a form, a JSON call | [route](#route) |
| `run` | play another workflow and wait for it; a test's run | [run](#run), [test](#test) |
| `secret` | after a type: it holds a secret; the compiler follows it | [pii, secret and spotlight](#pii-secret-and-spotlight) |
| `say` | a line for whoever follows the run | [say](#say) |
| `schedule` | begin a workflow on a clock | [schedule](#schedule) |
| `session` | the last turns of each conversation | [session](#session) |
| `shared` | hold a lock with others who only read | [hold](#hold) |
| `signal` | something that can happen, with a type | [signal](#signal) |
| `skill` | declare a skill: a folder with a SKILL.md, in the format of Agent Skills | [skill](#skill) |
| `skills` | an agent's setting: the skills it may load | [skill](#skill) |
| `spotlight` | after `untrusted` (or on an agent): mark the text from outside in what a model reads | [pii, secret and spotlight](#pii-secret-and-spotlight) |
| `sql` | the statement of a tool of a `db` | [db](#db) |
| `spawn` | begin a separate run and go on | [spawn](#spawn) |
| `start` | begin a workflow beside what follows | [start and await](#start-and-await) |
| `task` | work done by an agent | [task](#task) |
| `team` | goal, metrics and targets shared by the workflows | [team](#team) |
| `tenant` | the typed profile of each client business a program serves, read as `tenant.field`; in a test, which tenant the run is for | [tenant](#tenant) |
| `test` | play a run with scripted agents and people | [test](#test) |
| `together` | keep and say what several steps write, all of it or none | [together](#together) |
| `tool` | a tool contract inside `tools` or `api` | [Tool contracts](#tool-contracts) |
| `tls` | the certificate a program shows at some hosts, and whose word it takes for theirs | [tls](#tls) |
| `tools` | a tool server, or programs of the machine; a task's allowlist | [tools](#tools), [Programs of the machine](#programs-of-the-machine) |
| `trait` | what several types can do | [trait](#trait) |
| `type` | a record, or one of a few words | [type](#type), [Choice types](#choice-types) |
| `untrusted` | text written by someone outside the program | [untrusted, acts and reads](#untrusted-acts-and-reads) |
| `use` | declare roles, context values, the engine's tools | [use roles and use context](#use-roles-and-use-context), [use tools](#use-tools) |
| `uuid()` | an id nobody else has, the same when the run is played again | [uuid()](#uuid) |
| `in_turn(list)` | the one of a list whose turn it is, over all the runs | [in_turn()](#in_turn) |
| `least_busy(list)` | the one of a list of people who has the least open | [least_busy()](#least_busy) |
| `present(list)` | those of a list of people who are not away | [present()](#present) |
| `worked(list)` | what each of these people has open and has done | [worked()](#worked) |
| `random(a, b)`, `random(list)` | a whole number drawn between two, or one of a list; the same when the run is played again, and with `seed:` in every run | [random()](#random) |
| `run_id()` | the name of the run itself | [run_id()](#run_id) |
| `run_version()` | the version of the program that the run is of | [run_version()](#run_version) |
| `this_run()` | what a run knows of itself: its id, workflow, start, and what its program says it is | [this_run()](#this_run) |
| `env("NAME")` | a setting of the machine, read once and kept on the run's record | [env()](#env) |
| `seal(text, key: BOX_KEY)`, `unseal(sealed, key: BOX_KEY)` | a text only who holds the key can read, and the text again, or `none` | [seal(), unseal()](#seal-unseal) |
| `sign(text, key: BOX_KEY)`, `signed(text, mark, key: BOX_KEY)` | a mark only who holds the key can make, and whether it is that mark | [sign(), signed()](#sign-signed) |
| `events()` | how much the run has on its record so far | [events()](#events) |
| `now()` | the moment a step is reached, the same when the run is played again | [now()](#now) |
| `wait` | do nothing for a while; wait for a signal | [wait](#wait), [wait for signal](#wait-for-signal) |
| `watch` | look at a tool on a clock and emit what is new | [watch](#watch) |
| `webhook` | an address another service calls, whose calls say a signal | [webhook](#webhook) |
| `web_search` | where the engine's `web_search` tool asks, and the protocol it speaks | [web_search](#web_search) |
| `within` | how long a `hold` waits for its locks; how long a handoff may take | [hold](#hold), [Work items](#work-items-mark-hand-refuse) |
| `workflow` | a container of steps with a typed result | [workflow](#workflow) |
| `yield` | the value a block hands out | [return and yield](#return-and-yield) |
| `zone` | at the top: the time zone of the run's day (`today`); in a schedule, the zone of its clock | [zone](#zone), [schedule](#schedule) |

## How to read this page

Each construct has:

- a **form**: what you write. `<name>` is a place you fill in. `[ ... ]`
  is a part you may leave out. `...` means more of the same.
- **Meaning**: what the engine does, and what the compiler refuses.
- **Example**: a whole program. `leash check` accepts every one of them.
- a link to the SPEC section with the full rules.

Two words recur:

- A **role** is a kind of person (`owner`, `ops`). Roles are declared with
  `use roles { ... }`. People are told, asked and allowed things by role.
- A **step** is one line of a workflow's plan: a `task`, a `call`, a `let`,
  an `ask` and so on. Steps run in the order they are written.

Most examples use a model from the engine's catalogue,
`hub::text::qwen_0_5b`: it needs no key. `leash check` does not call any
model.

## Files and names

### Programs and files

```leash
// <dir>/main.leash, and any other <file>.leash under <dir>
```

**Meaning.** A program is a directory with an entry file, `main.leash`.
Every `.leash` file under that directory is part of the program, imported or
not. A folder with a `main.leash` of its own is another program and is not
read. Hidden folders, `target` and `node_modules` are not read either.
`leash check <dir>` or `leash check <dir>/main.leash` checks the whole
directory.

The top of a file holds declarations only: `agent`, `type`, `workflow`,
`policy` and the rest. Steps live inside workflows. There are no global
variables or constants: at the top of a file `let` only names a model. A
fixed value shared by several workflows is an `fn` with no inputs:
`fn vat_percent() -> Int = 20`.

**Example.**

```leash
workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### Comments

```leash
// a comment for people, to the end of the line
/// a field's description, told to the model that fills the field in
```

**Meaning.** `//` starts a comment that runs to the end of the line. There is
no block comment. `///` before a field of a `type`, or after it on its line,
describes the field: the model that fills in that type is told it. The same
holds for a shape of an `enum` and for each value a shape carries. See
[Field descriptions](#field-descriptions).

**Example.**

```leash
// The program's notes for people.
type Line {
  item: Text,         /// its code when it has one, like BX-40
  /// digits, a dot and two decimals: "1250.50"
  unit_price: Text
}

main {
  say "nothing to do"   // a line for whoever runs it
}
```

[SPEC §5, What a field is for](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-field-is-for-)

### Names and reserved words

**Meaning.** A name is letters, digits and `_`, and starts with a letter or
`_`. Any alphabet works (`rédacteur`). Types, enum shapes and traits start
with a capital by convention, and an `fn` must start with a small letter.

These words are the language's and are never names (but a value or an input may be called `task`,
`agent` or `workflow`):

`workflow` `task` `agent` `type` `enum` `fn` `rule` `tools` `api`
`handlers` `signal` `policy` `team` `test` `use` `import` `public`
`private` `let` `run` `call` `ask` `say` `wait` `fail` `ensure` `return`
`yield` `if` `else` `match` `for` `in` `parallel` `repeat` `until` `start`
`await` `spawn` `emit` `post` `expose` `access` `on` `notify` `retry`
`abort` `escalate` `goal` `by` `check` `judge` `quorum` `rubric` `none` `true` `false`
`Text` `Int` `Bool` `Url` `Audio` `Image` `Video` `Document` `Model3D`
`File` `List` `Approval` `trait` `impl` `self` `Self` `result` `main` `not`
`and` `break` `continue`.

Other words mean something in one place only (`to`, `note`, `notes`,
`queue`, `owned`, `add`, `defer`, `close`, `ready`, `status`, `anyway`, `urgent`, `memory`, `remembers`,
`knowledge`, `knows`, `session`, `limit`, `then`,
`returns`, `label`, `system`, `skill`, `skills`, `loaded`, `snapshot` …) and are plain names anywhere else.

Some names are given by the engine: `today` and `started` (the day and the
moment the run began), `round` inside a `repeat`, `case` and `result` in an
eval, `worked_out` in a task's checks, and `failure`, `source`,
`failed_tool`, `failure_status`, `failure_code`, `failure_title`, `failure_step`, `failure_path`, `failure_at`, `failure_reason` in an `on fail` message.

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### Modules, public and private

```leash,fragment
public <declaration>
private <declaration>
<module>::<path>::<name>
```

**Meaning.** A file at the top of the program's directory shares the
program's top namespace. A file in a folder is a module named by its path:
`workflows/email.leash` is `workflows::email`. A name is looked for in its
own module, then in each folder above, up to the top. Anything else is
reached by its path: `workflows::email::welcome_mail`.

A file whose declaration has the file's own name is reached by the path
alone: `tasks/classify.leash` declaring `public task classify(...)` is
`run tasks::classify(body)`, and `task tasks::classify returns ...` in a test.
The long path `tasks::classify::classify` still works, and is the name the
journal shows. The short one is read only where nothing is declared under
that path itself. One task or one workflow per file reads this way
([`examples/modules`](https://github.com/nooticr/leash/tree/main/examples/modules/)).

What a module declares is seen by that module and the modules below it.
`public` before a `workflow`, `task`, `agent`, `type`, `enum`, `rule`, `fn`,
`trait`, `tools`, `api`, `signal`, `handlers` or a model's `let` lets any
module reach it by its path. `private` says the default aloud. What the top
of the program declares is seen everywhere. An `impl` is neither: a method
goes wherever its type goes.

From the command line and the server, only a workflow at the top of the
program, or a `public` one of a module, can be started.

**Example.**

```leash
public workflow welcome_mail(name: Text) -> Text {
  return "Welcome, {name}."
}

private rule polite(t: Text) = t.words >= 1

main {
  run welcome_mail("Ana") -> mail
  return mail
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### import

```leash,fragment
import "<file>.leash"
import "<file>" as <name>
import "<file>" as <name>(<input>: <type>, ...)
import "<file>.json" as <name>: <type>
```

**Meaning.** A `.leash` file under the program's directory is read without
an import; `import "x.leash"` still works. `import "x.md" as name` brings in
the text of any file under a name. It is a value like any other: an agent's
`system: name`, or `{name}` inside a text. The file is taken as it is.

With inputs, the file is a template: inside it, `{input}` is one of the
inputs, and `\{` writes a brace. The compiler refuses an input the file never
reads, and a name the file reads that is not an input. `name(a, b)` is then a
text, written wherever a text goes.

With a type, the file is JSON and the name is a value of that type: `import "staff.json" as staff: List<Staff>`. What the file holds is held to the
type by the compiler. It is part of the program: a run goes on with what the file held as it began.

An import stays inside the program's directory. A text may also be kept at an address, `import "https://…" as name`: `leash fetch` reads it and locks what it
says ([documents](ch13-04-documents.md)). `import "{TONE_URL}" as tone` names the variable that holds the address, which `leash fetch` alone reads.

**Example.** With `prompts/welcome.md` holding:

```text
Write one warm sentence to {name}, who just joined {company}.
```

```leash,fragment
import "prompts/welcome.md" as welcome(name: Text, company: Text)

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: writer
  note: Text = task greet {
    goal: welcome(name, company)
    ensure note.contains(name)   else "the sentence names the person"
  }
  return note
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### package

```leash,fragment
package <name> from "<git address>" at "<tag, branch or full commit>"
package <name> from "<folder>"
package <name> from ... {
  tools:    [<set>, <module>::<set>(<its tool> as <name here>)]
  agents:   [<agent>]
  hosts:    ["<host or *.pattern>"]
  env:      [<VARIABLE>]
  programs: ["<program or image>"]
  folders:  ["<folder or SQLite file>"]
}
<name>::<module>::<public name>
```

**Meaning.** Another program's folder, read with this one under a name: its
files are modules under it (`support::tasks::classify` is its
`tasks/classify.leash`), and only what it declares `public` is reached. It is
declared in the program's `main.leash`. A package from git needs `at`: a
tag, a branch, a full commit, or a range (`^1.2`, `~1.2`, `>=1.2.0, <2`) that
takes the highest version tag in it. `leash fetch` fetches that one commit (no
history), keeps its files for the whole machine too (`LEASH_PACKAGES`), puts its files in
`.leash/packages/<name>-<commit>/` and writes `packages.lock` (address, `at`,
commit, sha256 of the files). `leash check`, `test`, `run` and the rest read
the lock and those files and never the network: a package not fetched,
declared otherwise than the lock says, or whose files changed is refused,
with `leash fetch` to run. A package from a folder is read as it is and is
not locked: it is for working on it.

A package's agents, models, roles, policy, tools and tests stay with it: its
tasks run under the agent of the program's workflow that runs them and under
the program's policy, and a workflow of the package that names its own agent
is left out. So is one that uses a tool the package declares for itself, until
the program declares that tool too or lets the package bring it.

Between its braces, `tools` and `agents` say what of its own the package brings,
and `hosts`, `env`, `programs` and `folders` all that this may reach: what is
missing there is refused, with the lists to write. The sets are used by the
package's own workflows; one it declares `public` is the program's to use too.
What it brings is under the program's policy. `(search as crm_search)` gives a
tool another name here, where two have the same.

A package reads its own names
and those of the packages it declares, never the program's. Packages may
need packages: a ring, or two versions of one, is refused. A package's
commit is part of the plan: a run goes on with the code it began with.

**Example.** ([`examples/packages`](https://github.com/nooticr/leash/tree/main/examples/packages/):
the packages are the folders `lib/greetings` and `lib/calendar`, each a program of its own)

```leash,fragment
package greetings from "lib/greetings"
// package support from "https://github.com/acme/leash-support" at "v1.2.0"

package calendar from "lib/calendar" {
  tools: [days]
  hosts: ["calendar.example"]
  env:   [CALENDAR_KEY]
}

use roles { owner }

agent writer {
  provider: http
  url:      "http://agent.invalid"
}

main(name: Text = "Ana", country: Text = "FR") {
  agent: writer
  run greetings::tasks::welcome(name) -> note
  run calendar::next_holiday(country) -> holiday
  return "{note} The next day off: {holiday}. {greetings::signature()}"
}

test "the packages' tasks and tools are scripted like the program's own" {
  run main(name: "Ana") as owner
  task greetings::tasks::welcome returns "Welcome aboard, Ana!"
  tool holidays returns [{ date: "2027-01-01", name: "New Year" }]
  expect called holidays(country: "FR") 1 times
  expect result == "Welcome aboard, Ana! The next day off: New Year. The Atelier Nord team"
}
```

[SPEC §1, Packages](https://github.com/nooticr/leash/blob/main/SPEC.md#packages-code-from-another-repository)

## Values and expressions

Expressions are pure and small: they compute, they never call a model or a
tool (except `check` and `judge`, which live only in `ensure`). Anything
heavier is a task or a tool.

### Literals

```leash,fragment
42   -7                         // Int: a whole number
0.87   -2.5                     // Number: one that need not be whole
18.50 EUR                       // Money: an amount and its currency
"text with {value} inside"      // Text
"""
  several lines
  """                           // Text of several lines
true   false                    // Bool
none                            // no value, for an optional type
[1, 2, 3]                       // List
{ name: "Ana", size: 3 }        // a record with no declared type
Lead { name: "Ana", size: 3 }   // a value of the type Lead
(lead, 3)                       // a tuple
30s  1h30m  3d  1s500ms         // Duration: a length of time
```

**Meaning.**

- An `Int` is whole, 64 bits, and `7 / 2` is `3`. A `Number` is written with
  a point or an exponent (`6.02e23`, `1e-9`) and worked out in decimal: `7.0 / 2` is `3.5` and `0.1 + 0.2` is
  `0.3`. It keeps 15 digits, however large or small it is. An `Int` may stand where a `Number` is expected;
  the other way takes `.round`, `.floor` or `.ceil`.
- A record is written `Type { field: value, ... }`. A field named alone
  takes the value of the name: `{ name }` is `{ name: name }`.
  `{ ...other, field: v }` copies every field of `other`, then sets more. A
  field may be named in quotes, as JSON names it: `{ "for": "applicants" }`.
- Commas between list items and record fields are optional. Write them when
  items share a line.
- A tuple holds two values or more, each of its own type.
- A `Duration` is whole numbers and their units, `d`, `h`, `m`, `s`, `ms`, the larger first. It is
  added to another, multiplied by a number, compared by its length (`60s == 1m`) and handed to a
  step that waits ([Durations](std/time.md#durations)).

**Example.**

```leash
type Lead { name: Text, size: Int }

main {
  let n = 42
  let ok = n > 10 && true
  let names = ["Ana", "Louis"]
  let lead = Lead { name: "Nord", size: 40 }
  let bigger = Lead { ...lead, size: 50 }
  let loose = { name: "Sud", count: n }
  let pair = (lead, 3)
  say "{n} {ok} {names.len} {bigger.size} {loose.count} {pair.1}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Text and interpolation

```leash,fragment
"... {<expression>} ..."
"\{ a brace \}"
```

**Meaning.** In a text, `{...}` holds any expression, and its value is
written in. `\{` and `\}` write braces. A brace that cannot start a value is
a plain brace: one at the end, one before `}` (`"{}"`), one before a JSON key
(`"{\"n\": {n}}"`). A value inside braces may hold a text of its own, on the
same line: `"{note ?? "none given"}"`. `\n` is a new line, `\"` a quote, `\u{E9}` the character
of that number (é).

A value that may be `none` shows as `none`. An agent shows as its name.

A raw text, `r"..."`, is read as written: no escape, no value between
braces. Write patterns this way: `r"\d{4}-\d{2}"`. `r"""..."""` may hold
several lines.

**Example.**

```leash
main(name: Text = "Ana", note: Text? = none) {
  let n = 3
  say "Hello, {name.upper}! You have {n * 2} messages."
  say "Note: {note ?? "none given"}"
  say "JSON: {\"name\": \"{name}\"} and a brace: \{"
  say "Year: {"Invoice 2027-03-08".capture(r"(\d{4})-\d{2}") ?? "?"}"
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program), [SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Text of several lines

```leash,fragment
"""
  <line>
  <line>
  """
```

**Meaning.** A text between three quotes. The line the opening quotes end
and the line the closing quotes stand on are not part of it, nor is the
margin its lines share. So it is indented with the code around it. A single
`"` inside is part of the text, and `{name}` inserts a value. A text opened
with three quotes and not closed with three is refused.

**Example.**

```leash
main(notes: List<Text> = ["sales up", "one outage"]) {
  let prompt = """
    A report with exactly these headings, each written `## Title`:
    Summary, Risks, Next steps.

    Notes:
    {notes.join("\n")}
    """
  say prompt
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### Operators

| Operators, from loosest to tightest | Meaning |
|---|---|
| `a \|\| b` | or |
| `a && b` | and |
| `==  !=  <  <=  >  >=` | compare (one per expression: `a < b < c` is refused) |
| `a ?? b` | `a`, or `b` when `a` is none |
| `+  -` | add, subtract; `+` also joins two texts or two lists (`[first, ...others]` is `[first] + others`) |
| `*  /  %` | multiply, whole division, remainder |
| `!x`  `-x` | not, minus |
| `x.f`  `x?.f`  `x.m(...)`  `x.0` | field, field if there, method, tuple part |

**Meaning.** `==` and `!=` work on any two values of one type, records and
lists included. Comparing a number with a text is refused. Use brackets to
group: `(a + b) * c`. `!`, `&&` and `||` take `Bool` only; the words `not`
and `and` are reserved but are not operators.

**Example.**

```leash
main(a: Int = 7, b: Int = 2, note: Text? = none) {
  let whole = a / b               // 3
  let rest = a % b                // 1
  let both = a > b && !(a == 0)
  let words = ["a"] + ["b", "c"]
  let size = note?.len ?? 0
  say "{whole} {rest} {both} {words.len} {size} {"ab" + "cd"}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Optional values

```leash,fragment
<value> ?? <fallback>
<value>?.<field>
<value>?.<method>(...)
<value> == none
<value> != none
```

**Meaning.** A type followed by `?` (`Text?`) is that type or `none`. The
compiler keeps the two apart: what may be none cannot be read as if it were
there (`.len`, `+`, `>`, or passing it where the plain type is wanted).

- `x ?? y` gives `y` when `x` is none.
- `x?.f` reads a field or calls a method when `x` is there, and gives none
  when it is not.
- After `if x != none { ... }`, `ensure x != none`,
  `if x == none { fail "..." }`, or to the right of `x != none &&`, the compiler knows `x` is
  there and it reads as the plain type.
- `.first` and `.last` are `T?` (none on an empty list), and `Text.int` is
  an `Int?` (none on a text with no number): follow them with `??`, `?.` or
  `.or(...)`. `.sum` is an `Int`: 0 on an empty list.

Refused: `??`, `?.` or `== none` on what is never none; `T??`;
`Approval?`.

**Example.**

```leash
type Lead { company: Text, note: Text? }

main {
  let lead = Lead { company: "Nord" }        // note is none
  let size = lead.note?.len ?? 0
  let shown = lead.note ?? "nothing said"
  if lead.note != none {
    say "the note has {lead.note.len} characters"
  }
  say "{size} {shown}"
}
```

[SPEC §5, A value that may not be there](https://github.com/nooticr/leash/blob/main/SPEC.md#a-value-that-may-not-be-there-t)

### Lambdas

```leash,fragment
<list>.<method>(<name> => <expression>)
<list>.<method>((<a>, <b>) => <expression>)
<list>.<method>(<name> => { let <x> = ...  <value> })
```

**Meaning.** A lambda is written only as the argument of a list method
(`map`, `filter`, `all`, `sort_by` …). `(a, b) => ...` takes a tuple apart.
A lambda's body may be a block: its `let`s, then the value on the last line.
Braces that hold fields (`x => { x, double: x * 2 }`) are a record, not a
block. A program's own methods do not take lambdas.

**Example.**

```leash
type Line { qty: Int, unit_cents: Int }

main {
  let lines = [Line { qty: 2, unit_cents: 150 }, Line { qty: 1, unit_cents: 999 }]
  let totals = lines.map(l => { let cents = l.qty * l.unit_cents  cents.to_money })
  let ranked = [("Nord", 40), ("Sud", 3)].map((name, size) => "{name}: {size}")
  say "{totals.join(", ")} / {ranked.join(", ")}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### if and match as values

```leash,fragment
if <condition> { <value> } else { <value> }
if <condition> { <value> } else if <condition> { <value> } else { <value> }
match <value> {
  <pattern> => <value>
  <pattern> if <condition> => <value>
}
```

**Meaning.** Wherever a value goes, `if` gives one of two values and `match`
one of several. An `if` that gives a value has an `else`, and both sides have
one type. A branch may start with `let`s of its own. A `match` must cover
every value: every choice of a choice type, every shape of an enum, `true`
and `false`, `none` for an optional. For numbers and free text, end with
`_ => ...`. Arms go one to a line; on one line, separate them with `,`.

When a branch holds steps (a `task`, an `ask` …), it is a step instead: see
[if](#if) and [match](#match).

**Example.**

```leash
type Kind = "billing" | "bug" | "question"

main(total: Int = 12, kind: Kind = "bug") {
  let tone = if total > 10 { "formal" } else { "warm" }
  let cost = match kind {
    "billing" => 10
    "bug" | "question" => 5
  }
  let size = match total {
    0 => "none"
    n if n < 10 => "few"
    _ => "many"
  }
  say "{tone} {cost} {size}"
}
```

[SPEC §5, if and match give a value](https://github.com/nooticr/leash/blob/main/SPEC.md#if-and-match-give-a-value)

### Patterns

| Pattern | Takes |
|---|---|
| `"bug"`, `3`, `-1`, `true`, `none` | that value |
| `Sent(to, at)` | that enum shape; its parts in order, each a pattern again |
| `Sent(to: who)` | that shape; the named parts, the others left alone |
| `(0, name)` | a tuple; each part a pattern again |
| `name` | anything, and calls it `name` in the arm |
| `_` | anything, and names nothing |
| `a \| b` | what either takes; both give the same names |
| `<pattern> if <condition>` | the pattern, when the condition holds |

**Meaning.** The first arm that takes the value is played. An arm with an
`if` does not count as covering anything. An arm that no value can reach is
refused, and so is a `match` that leaves a value out (the refusal names it).

**Example.**

```leash
enum Outcome {
  Sent(to: Text, at: Int)
  Bounced(reason: Text)
  Skipped
}

main {
  let out = Sent(to: "ana", at: 12)
  let label = match out {
    Sent(to, at) if at > 10 => "late to {to}"
    Sent(to, _)             => "to {to}"
    Bounced(reason: why)    => "bounced: {why}"
    Skipped                 => "skipped"
  }
  let pair = match (true, false) {
    (true, _)      => "first"
    (false, true)  => "second"
    (false, false) => "neither"
  }
  say "{label} {pair}"
}
```

[SPEC §5, if and match give a value](https://github.com/nooticr/leash/blob/main/SPEC.md#if-and-match-give-a-value)

### Built-in functions

| Function | Gives |
|---|---|
| `range(a, b)` | `List<Int>`: the numbers `a` to `b`, both included, 10,000 of them at most |
| `min(a, b)`, `max(a, b)`, `abs(n)`, `pow(n, e)` | `Int` |
| `div_round(a, b)` | `Int`: `a / b` to the nearest, a half away from zero |
| `scaled(text, places)` | `Int?`: the number a text writes, times ten to the places (`scaled("1 060,00 €", 2)` is `106000`) |
| `decimal(n, places)`, `grouped(n, places)` | `Text`: `decimal(106050, 2)` is `"1060.50"`, `grouped(106050, 2)` is `"1,060.50"` |
| `add_days(date, n)`, `days_between(a, b)`, `weekday(date)` | on dates written `YYYY-MM-DD` |
| `above(name)`, `under(name)` | whom one of the program's [people](ch11-08-people.md#who-the-people-are) answers to, nearest first, and who answers to them |
| `date_in(text)` | `Text?`: the first date a text writes, as `YYYY-MM-DD` |
| `padded(n, width)` | `Text`: `padded(7, 3)` is `"007"` |
| `json(value)` | `Text`: the value as JSON |
| `json_at(text, path)` | `Text?`: what a JSON text holds at a dotted path |
| `csv_rows(text)`, `csv_header(text)` | `List<List<Text>>`: the rows under the header, which is left out; `List<Text>`: the header. Commas between the fields, or the semicolons or tabs that the header has more of |
| `labelled(text, label)` | `Text?`: what follows `Label:` (the whole label, then `:` or `=`) on the first line that has it |
| `read(path)` | `Text`: a file of the program's directory (text, PDF, `.docx`, or a workbook of one sheet, as CSV) |
| `read_as(path, letters)` | `Text`: a text file in other letters than UTF-8 (`"windows-1252"`) |
| `sheet(path, name)`, `sheets(path)` | `Text`: one sheet of a workbook (`.xlsx`, `.ods`), as CSV; `List<Text>`: the names of its sheets |
| `files(pattern)`, `file_exists(path)` | `List<Text>`, `Bool` |
| `Type.from_csv(text)` | `List<Type>`: CSV rows as records, by column name |
| `Type.from_json(text)`, `List<Type>.from_json(text)` | `Type`, or a list of them: a JSON text held to the type |
| `Type.from_xml(text)`, `List<Type>.from_xml(text)` | `Type`, or a list of them: an XML document read by the names of the type's fields |
| `previous(name)` | inside a loop: see [previous and round](#previous-and-round) |
| `work(task)` | `TaskWork`: what the agent of a task did: see [work](#work) |
| `today`, `started` | the day (`YYYY-MM-DD`, in the program's [zone](#zone)) and the moment (UTC) the run began |

**Meaning.** A program's own `fn` of the same name comes first, except for
`range`, `min` and `max`, which cannot be taken.

**Example.**

```leash
type Row { name: Text, cents: Int }

main {
  let total = div_round(5, 2)                          // 3
  let cents = scaled("£1,340.00", 2) ?? 0              // 134000
  let shown = grouped(cents, 2)                        // "1,340.00"
  let due = add_days("2027-03-30", 15)                 // "2027-04-14"
  let rows = Row.from_csv("name,cents\nNord,1200\nSud,800")
  say "{total} {shown} {due} {weekday(due)} {rows.len} {range(1, 5).sum} {today}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Methods on Text

A method with nothing to give may be written with or without `()`:
`t.is_empty` or `t.is_empty()`. Methods chain: `name.trim.lower.words`.

| Method | Gives |
|---|---|
| `.len`, `.words` | `Int`: characters, words |
| `.lower`, `.upper`, `.trim`, `.trim_start`, `.trim_end` | `Text` |
| `.contains(x)`, `.starts_with(x)`, `.ends_with(x)` | `Bool` |
| `.contains_any(list)` | `Bool`: holds at least one text of the list, letter for letter |
| `.language` | `Text`: `"de"`, `"en"`, `"fr"`…, or `"und"` when too short or too mixed to tell |
| `.in_language(code)` | `Bool`: it is in that language, or cannot be told (`"und"`) |
| `.split(sep)`, `.lines`, `.to_words`, `.to_chars` | `List<Text>` |
| `.replace(a, b)`, `.without(chars)`, `.repeat(n)`, `.digits` | `Text` |
| `.first_words(n)` | `Text`: the first `n` words |
| `.strip_prefix(p)`, `.strip_suffix(s)`, `.labelled(label)` | `Text?` |
| `.find(t)`, `.count_of(t)` | `Int?` (from 1), `Int` |
| `.int`, `.to_int`, `.to_cents`, `.to_scaled(places)` | `Int?`: the number it writes |
| `.numbers` | `List<Text>`: the numbers it holds, as values (`"24,200.00"` holds `"24200"`) |
| `.to_date` | `Text?`: the first date it writes, as `YYYY-MM-DD` |
| `.to_duration` | `Duration?`: what it writes, `"1h30m"` or `"PT1H30M"` |
| `.currencies` | `List<Text>`: currency codes it mentions |
| `.host` | `Text`: the host of an address |
| `.is_empty`, `.is_blank`, `.is_digits`, `.is_int`, `.is_number`, `.is_decimal(places)` | `Bool` |
| `.is_date`, `.is_email`, `.is_url`, `.is_upper`, `.is_lower`, `.is_iban` | `Bool` |
| `.to_iban`, `.iban_country`, `.iban_printed` | IBANs |
| `.add_days(n)`, `.days_until(other)`, `.weekday` | on a date `YYYY-MM-DD` |
| `.add_months(n)`, `.add_years(n)`, `.add_workdays(n)`, `.workdays_until(other)`, `.is_weekend`, `.month_start`, `.month_end`, `.week_start`, `.year_of`, `.month_of`, `.day_of`, `.iso_week`, `.moment_at("09:00", zone)`, `.formatted(pattern)`, `.later_by(d)`, `.time_until(other)` | on a date `YYYY-MM-DD` ([Time](std/time.md)) |
| `.is_moment`, `.later_by(d)`, `.time_until(other)` (a [`Duration`](std/time.md#durations)), `.add_minutes(n)`, `.add_hours(n)`, `.minutes_until(other)`, `.seconds_until(other)`, `.is_before(other)`, `.day_in(zone)`, `.time_in(zone)`, `.next_at("02:00", zone)`, `.next_cron("0 */2 * * *", zone)` (`.is_cron`: whether a text is one) | on a moment `2027-01-01T23:30:00Z`, as `started` is |
| `.to_upper`, `.to_lower` | `Text` |
| `.paragraphs`, `.sentences`, `.headings`, `.section(title)`, `.pieces(n)` | see [Large texts](#large-texts) |
| `.matches(p)` | `Bool`: a pattern (a regular expression) is found in it |
| `.find_all(p)`, `.captures(p)`, `.split_by(p)` | `List<Text>`: the pieces a pattern finds (its first group when it has one), the groups where it is first found, the pieces between |
| `.capture(p)` | `Text?`: the first group where the pattern is first found |
| `.replace_all(p, with)` | `Text`: each piece found replaced, `$1`, `$2` its groups |
| `.slice(from, n)`, `.first_chars(n)`, `.last_chars(n)`, `.shortened(n)` | `Text`, counted in characters, from 1 |
| `.pad_start(width, c)`, `.pad_end(width, c)`, `.capitalized` | `Text` |
| `.line_count` | `Int` |
| `.sha256`, `.sha384`, `.sha512`, `.sha1`, `.md5`, `.to_base64`, `.url_encoded` | `Text` |
| `.from_base64`, `.url_decoded` | `Text?` |
| `.from_html` | `Text`: the words of an HTML page |
| `.elements(name)` | `List<Text>`: each element of a name in an XML text, a feed's items for one ([XML and feeds](std/text.md#xml-and-feeds)) |
| `.element(name)`, `.attribute(name, key)` | `Text?`: the words of the first element of a name, and what one of its attributes says |
| `.escape_html`, `.to_html` | `Text`: to put in a page, as it is or from the Markdown it is in ([Written as HTML](std/text.md#written-as-html)) |

**Example.**

```leash
main(raw: Text = "  Invoice 2027-03-08: EUR 1,060.50 ") {
  let t = raw.trim
  let n = t.words
  let amount = t.to_cents ?? 0
  let due = t.to_date?.add_days(30) ?? "?"
  let shout = t.upper.replace("INVOICE", "BILL")
  say "{n} words, {amount} cents, due {due}: {shout} {t.contains("EUR")}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Methods on Int

| Method | Gives |
|---|---|
| `.is_zero`, `.is_positive`, `.is_negative`, `.is_even`, `.is_odd` | `Bool` |
| `.abs`, `.signum`, `.pow(e)`, `.div_round(b)`, `.min(b)`, `.max(b)`, `.clamp(lo, hi)` | `Int` |
| `.to_decimal(places)`, `.to_grouped(places)` | `Text`: `106050.to_grouped(2)` is `"1,060.50"` |
| `.to_money` | `Text`: cents written `"4,920.09"` |
| `.padded(width)` | `Text` with zeros in front |

**Example.**

```leash
main(cents: Int = 492009) {
  let shown = cents.to_money                  // "4,920.09"
  let capped = cents.clamp(0, 100000)
  say "{shown} {capped} {cents.is_odd} {7.padded(3)}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Methods on Number

| Method | Gives |
|---|---|
| `.is_zero`, `.is_positive`, `.is_negative` | `Bool` |
| `.round`, `.floor`, `.ceil` | `Int` |
| `.rounded(places)`, `.abs`, `.min(b)`, `.max(b)`, `.clamp(lo, hi)`, `.pow(e)` | `Number` |
| `.sqrt` | `Number?` |
| `.fixed(places)`, `.grouped(places)` | `Text`: `1060.5.grouped(2)` is `"1,060.50"` |
| `.percent(places)` | `Text`: `0.875.percent(1)` is `"87.5%"` |

**Example.**

```leash
main(right: Int = 7, asked: Int = 8) {
  let share = right.to_number / asked
  say "{share.percent(1)}, {share.rounded(2)}, {share.round}"
}
```

[Number](std/number.md) has them all, with what each does at its limits.

### Methods on Duration

| Method | Gives |
|---|---|
| `.in_seconds`, `.in_minutes`, `.in_hours`, `.in_days` | `Number`: `(90s).in_minutes` is `1.5` |
| `.in_ms` | `Int` |
| `.in_units`, `.to_iso` | `Text`: `"1h30m"`, `"PT1H30M"` |
| `.abs`, `.min(b)`, `.max(b)` | `Duration` |

**Example.**

```leash
main(visit: Duration = 45m, visits: Int = 3) {
  let day = visit * visits
  say "{day}, {day.in_hours} hours"
}
```

[Time and durations](std/time.md#durations) has its operators, and where one stands.

### Methods on lists

Lists count from 1: `.at(1)` is the first item.

| Method | Gives |
|---|---|
| `.len`, `.is_empty` | `Int`, `Bool` |
| `.first`, `.last` | `T?`: the item, or none on an empty list |
| `.at(n)` | `T`: the item; a place out of range stops the run |
| `.sum` | of a `List<Int>`, `Int`: 0 on an empty list |
| `.min`, `.max` | of a `List<Int>`, `Int?` |
| `.contains(x)` | `Bool` |
| `.all(x => …)`, `.any(x => …)` | `Bool` |
| `.filter(x => …)`, `.map(x => …)`, `.flat_map(x => […])`, `.filter_map(x => …)` | `List` |
| `.count(x => …)`, `.sum_by(x => …)` | `Int` |
| `.find(x => …)`, `.position(x => …)` | the first item that holds, or none; its place from 1 |
| `.max_by(x => …)`, `.min_by(x => …)` | the item that gives the most, the least |
| `.sort`, `.sort_by(x => …)`, `.reverse`, `.unique`, `.unique_by(x => …)` | `List` |
| `.take(n)`, `.take_last(n)`, `.skip(n)`, `.take_while(x => …)`, `.skip_while(x => …)` | `List` |
| `.group_by(x => key)` | `List<(K, List<T>)>`, in the order keys come |
| `.partition(x => …)` | `(kept, left)` |
| `.enumerate` | `List<(Int, T)>`, counted from 1 |
| `.zip(other)`, `.flatten`, `.chunks(n)` | `List` |
| `.chunks_by_bytes(n)` | `List<List<T>>`, each at most `n` bytes as JSON; an item larger than that stands alone |
| `.windows(n)`, `.slice(from, n)` | `List`: every run of `n` side by side; `n` items from a place |
| `.intersect(other)`, `.union(other)`, `.minus(other)` | `List`: as sets, each item once, in order |
| `.average` | of a `List<Int>`, `Int?`: to the nearest |
| `.to_map`, `.to_map(x => key)` | `Map<Text, T>`: of a list of pairs; each item under its key (see [Maps](#maps)) |
| `.join(sep)` | `Text` |
| `a + b` | the two lists end to end |

**Example.**

```leash
type Lead { name: Text, size: Int }

main {
  let leads = [Lead { name: "Nord", size: 40 }, Lead { name: "Sud", size: 3 }]
  let big = leads.filter(l => l.size > 10).map(l => l.name)
  let biggest = leads.max_by(l => l.size)?.name ?? "nobody"
  let (small, large) = leads.partition(l => l.size < 10)
  for (i, l) in leads.enumerate {
    say "{i}. {l.name}"
  }
  say "{big.join(", ")} {biggest} {small.len} {large.len} {leads.sum_by(l => l.size)}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Methods on any value

| Method | Gives |
|---|---|
| `.exists` | `Bool`: the value is there and not empty |
| `.or(other)` | the value, or `other` when there is none |
| `.to_text` | `Text` |
| `.to_json` | `Text`: the value as JSON |
| `.vouch("<why>")` | the value itself, now trusted (see [untrusted, acts and reads](#untrusted-acts-and-reads)) |
| `.is` | on an enum value: the name of its shape |

**Example.**

```leash
main(numbers: List<Int> = []) {
  let total = numbers.sum.or(0)
  let doc = { state: "done", total: total }
  say "{numbers.exists} {total.to_text} {doc.to_json}"
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### Large texts

| Written | Gives |
|---|---|
| `text.pieces(n)`, `text.pieces(n, k)` | the text in pieces of at most `n` words, cut between paragraphs where it can; each begun with the last `k` words of the one before |
| `text.paragraphs` | what blank lines set apart |
| `text.sentences` | its sentences, each with the mark it ends with; the end of a line ends one |
| `text.headings` | the titles of its Markdown headings, in order |
| `text.section("Risks")` | what stands under that heading; `""` when there is none |

**Meaning.** A long text to read is read in pieces, side by side, and a last
task reads what they gave. A long text to write is held by its parts: its
headings and sections are values a check can read.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(doc: Text = "First part.\n\nSecond part.") {
  agent: writer
  let notes = for piece in doc.pieces(800) parallel 4 {
    let note = task "The three facts that matter most in this passage, one a line:\n{piece}" {
      ensure note.lines.len <= 5   else "at most five lines"
    }
    yield note
  }
  let report = task "A report with the headings Summary and Risks, from:\n{notes.join("\n")}" {
    ensure report.headings == ["Summary", "Risks"]   else "the two headings, in that order"
    ensure report.section("Risks").words >= 20       else "the risks, in twenty words or more"
  }
  return report
}
```

[SPEC §6, Large texts](https://github.com/nooticr/leash/blob/main/SPEC.md#large-texts)

## Types

### Built-in types

| Type | Holds |
|---|---|
| `Text` | a text |
| `Int` | a whole number, 64 bits |
| `Number` | a number that need not be whole, worked out in decimal |
| `Money` | an amount with its currency |
| `Duration` | a length of time: `90s`, `1h30m`; from outside also as ISO 8601 writes it, `PT1H30M` |
| `Secret` | [a key or a token the run is given](ch08-07-given-keys.md): it is given on (`connect shop with token`, an input of a tool) and shown to nobody |
| `Json` | any JSON value: `.at("a.1.b")`, `.text`, `.int`, `.number`, `.bool`, `.items`, `.keys`, `.len`, `.kind`, `.with(path, value)`, `.without(path)`; `.jq(r"…")` and `.jq_all(r"…")` play a jq program on it, or on any other value ([Json](std/json.md)) |
| `Bool` | `true` or `false` |
| `Url` | an address; reads as a text, `.host` gives its host |
| `Audio`, `Image` | a recording, a picture: the path of a file (`.wav`, `.png` …) |
| `Video`, `Document`, `Model3D` | a video, a document (PDF, office, text), a 3D model: the path of a file (`.mp4`, `.pdf`, `.docx`, `.md`, `.glb`, `.obj` …) |
| `File` | any file, by its path; each file type above is one too |
| `List<T>` | a list of `T` |
| `Map<Text, T>` | values of `T` under texts, in the order the keys came |
| `Approval` | a person's yes or no, from an `ask` |
| `Agent` | an agent with what it was given |
| `T?` | a `T`, or `none` |
| `(A, B)` | a tuple |

**Meaning.** Types are checked before anything runs: a field that does not
exist, a number compared with a text, an `ensure` that is not true or false,
a record built with a field missing. Where a type cannot be known before the
run (a context value, an answer of a tool with no contract), the run
decides.

**Example.**

```leash
main(site: Url = "https://nord.example/about", count: Int = 2, sure: Bool = true) {
  let tags: List<Text> = ["a", "b"]
  let maybe: Text? = none
  say "{site.host} {count} {sure} {tags.len} {maybe ?? "-"}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### type

```leash,fragment
type <Name> { <field>: <type>, <field>: <type>? , ... }
type <Name> { <field>: <type> = <default> ... }
type <Name><<T>> { <field>: <type>, ... }
type <Name> { <field>: <type> ...  require <condition> else "<why>" }
type <Name> { <field>: <type> ...  require no other field }
type <Name> { "<a name of any kind>": <type> ... }
type <Name> = <type> { require <condition on `it`> else "<why>" }
type <Name> from "<schema>.json" [with defaults]
type <Name> from "<schema>.yaml#/<place>"
type <Name> from r"""<the schema itself, JSON or YAML>"""
type <Name> from "<file>.proto#<Message>"
type <Name> from "https://<address>#/<place>"
```

**Meaning.** A record type. Each field has a type; a field whose type ends
in `?` may be left out when a value is built, and is then `none`. Fields are
read with `.`. A field read that does not exist is refused with the fields
the type has. A type may hold itself (a list of itself, an optional of
itself), as long as a value can end.

`gift: Bool = false` gives a field a default: what it is wherever nothing says it, in a record the program writes, in what a caller, a model, a tool or a person gives, and in what was kept before the field was there. It is written out (`false`, `0`, `"new"`, `[]`,
`{ city: "Lyon" }`), stands after the marks (`note: Text untrusted = "none"`), and is held to the field's type.

`require` is a condition on the fields that every value of the type holds to: an input that breaks it is refused, a model's answer goes back to the model with
the reason, and a value the program makes fails there. A type with one needs no `ensure` on the task that gives it. Not in a type that takes a type.

`require no other field` refuses a value from outside with a field the type does not have, and names it; without it such a field is let through and cannot be read.

`type Percent = Int { require it >= 0 && it <= 100 else "from 0 to 100" }` is a type whose values are of another type and held to more; `it` is the value. A
`Percent` is an `Int` in everything that is done with it, and is held to its conditions wherever a value is said to be one: an input, a field, a `let` with a type,
what a task, a tool or an `fn` gives. `type Percent = Int` alone is refused.

A field whose name is none of the language's stands in quotes, where it is declared, written and read: `"first-name": Text`, `Person { "first-name": "Ana" }`,
`p."first-name"`, and `it."first-name"` in a condition.

`from` reads the type from a JSON Schema beside the program, one [kept at an address](ch13-04-documents.md) (`leash fetch` reads it), or one that stands in it, in JSON or YAML: its fields, their descriptions, and a `require` for each bound, length, pattern and `format`,
and for what is said of the fields together (`if`, `not`, `dependentRequired`, `oneOf`, `anyOf`, `additionalProperties: false`).
A `.proto` gives the type of a message, `"orders.proto#Order"`, and a schema of Avro that of a record or an enum, `"parcel.avsc"`.
A record inside `Order` is a type named after both, `OrderLine`. Every value is also checked against the whole of the schema itself, and a schema of a list, a map,
a number or a text gives a type that is that. `with defaults` takes the `default` of each property that may be left out; without it they are `none`. `leash doc` shows them, and `leash analyze` says what no value is held to.

**Example.**

```leash
type Lead { company: Text, size: Int = 1, note: Text? }
type Folder { name: Text, inside: List<Folder> }

main {
  let lead = Lead { company: "Nord", size: 40 }
  let root = Folder { name: "/", inside: [Folder { name: "docs", inside: [] }] }
  say "{lead.company} {root.inside.len}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### Choice types

```leash,fragment
type <Name> = "<word>" | "<word>" | ...
type <Name> = "<word>" | "<word>" | ... | Text      // or any other text
```

**Meaning.** A text that is one of a few words and nothing else. A model's
result, an input or a tool answer with another word is of the wrong type. It
reads as a text everywhere (`kind.upper`). The compiler knows the choices:
`kind == "bugg"` is refused. Any other text becomes one of the choices only
through a task, an `ask`, a tool contract, an input, or a `let` that says the
type, which fails the run there if the text is none of them.

With `| Text` at the end, any other text is of the type too: for the words of a
service, which may have a new one. A `match` then ends with `_ => ...`, and it is a
`Text` in every other way. A word that the program writes and the type does not list
is still refused, except in a test.

**Example.**

```leash
type Kind = "billing" | "bug" | "question"
type Ticket { id: Text, kind: Kind, urgent: Bool }

main(category: Text = "bug") {
  let kind: Kind = category        // fails the run here if it is not one
  let t = Ticket { id: "T-1", kind: kind, urgent: kind == "bug" }
  say "{t.id} is about {t.kind.upper}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### Tuples

```leash,fragment
(<value>, <value>, ...)
let (<name>, <name>) = <tuple>
<tuple>.0
```

**Meaning.** Two values or more side by side, each of its own type, with no
names: `(Lead, Int)`. Read a part by its place from 0 (`.0`, `.1`), or take
the tuple apart with `let (a, b) = …`, `for (a, b) in …`, a lambda
`(a, b) => …`, or a `match` arm. `_` skips a part. An agent is not kept in a
tuple.

**Example.**

```leash
fn split_name(full: Text) -> (Text, Int) = (full.split(" ").first ?? full, full.words)

main {
  let (first, count) = split_name("Ana Lopez")
  let pair = ("Nord", 40)
  for (name, size) in [pair, ("Sud", 3)] {
    say "{name}: {size}"
  }
  say "{first} {count} {pair.0}"
}
```

[SPEC §5, Several values side by side](https://github.com/nooticr/leash/blob/main/SPEC.md#several-values-side-by-side-a-tuple)

### Maps

```leash,fragment
Map<Text, <type>>
Map { "<key>": <value>, "{<name>}": <value>, ... }
<list of pairs>.to_map
<list>.to_map(x => <key>)
for (<key>, <value>) in <map> { ... }
```

| Method | Gives |
|---|---|
| `.get(key)` | `T?`: the value under the key, or none |
| `.has(key)` | `Bool` |
| `.keys`, `.values` | `List<Text>`, `List<T>`, in order |
| `.entries` | `List<(Text, T)>`: each key with its value |
| `.len`, `.is_empty` | `Int`, `Bool` |
| `.with(key, value)`, `.without(key)` | a new map with the key set, or gone |
| `.merge(other)` | a new map with the other's keys too: its values where both have one |
| `.map_values(v => …)` | a new map, each value turned into another |
| `.filter((k, v) => …)` | a new map with the keys a condition keeps |

**Meaning.** Values of one type, each under a text of its own, as Python's
`dict` holds them: for what is looked up by a name the program does not know
when it is written. The keys are texts, as JSON's are (`Map<Int, T>` is
refused: write the number as a text); they stay in the order they came, and
two maps are equal when they hold the same keys with the same values. A map
is not changed: `.with` and the rest give a new one. A key is not a field:
`m.nord` is refused, `m.get("nord")` reads it. A key written twice in a
`Map { … }`, values of two types, a key that is not a text: each is refused.
Outside the program a map is a JSON object; a model is told
`additionalProperties` of the value's type, and what it hands in is held to
it.

**Example.**

```leash
type Lead { company: Text, region: Text, size: Int }

main {
  let leads = [
    Lead { company: "Nord", region: "north", size: 40 },
    Lead { company: "Sud", region: "south", size: 3 },
    Lead { company: "Fjord", region: "north", size: 12 },
  ]
  let by_region = leads.group_by(l => l.region).to_map
  let sizes = by_region.map_values(ls => ls.sum_by(l => l.size))
  let goals: Map<Text, Int> = Map { "north": 50, "south": 10 }
  for (region, size) in sizes.with("west", 0) {
    say "{region}: {size} of {goals.get(region) ?? 0}"
  }
  let big = sizes.filter((r, n) => n > 10).keys
  say "{big.join(", ")} {sizes.has("east")} {leads.to_map(l => l.company).len}"
}
```

[SPEC §5, Values under keys](https://github.com/nooticr/leash/blob/main/SPEC.md#values-under-keys-maptext-t)

### enum

```leash,fragment
enum <Name> {
  <Shape>(<part>: <type>, ...)
  <Shape>
}
```

**Meaning.** One of several shapes; each shape carries its own parts. A value
is the shape's name with its parts in order or by name: `Sent("ana", 12)`,
`Sent(to: "ana", at: 12)`, `Skipped`. `Outcome::Sent(...)` is the same. Shape
names start with a capital and are unique in the program. Parts are read
through a `match`, never with `.`; `.is` gives the shape's name as text.
Outside the program (JSON) a value is
`{"is": "Sent", "to": "ana", "at": 12}`. An enum may take types (`enum Result<T, E>`) and hold itself.

**Example.**

```leash
enum Outcome {
  Sent(to: Text, at: Int)
  Bounced(reason: Text, retry: Bool?)
  Skipped
}

main {
  let out = Bounced(reason: "full mailbox")
  let said = match out {
    Sent(to, _)    => "sent to {to}"
    Bounced(r, _)  => "bounced: {r}"
    Skipped        => "skipped"
  }
  say "{out.is}: {said}"
}
```

[SPEC §5, One of several shapes](https://github.com/nooticr/leash/blob/main/SPEC.md#one-of-several-shapes-enum)

### Generics

```leash,fragment
type <Name><T> { ... }
enum <Name><T, E> { ... }
fn <name><T>(<input>: T) -> <type> = ...
fn <name><T: <Trait> + <Trait>>(<input>: T) -> <type> = ...
```

**Meaning.** A `type`, an `enum` and an `fn` may take types, named between `<`
and `>`. `Page<Lead>` is a type; `Page` alone is not, and is refused where a
type is written. Which types is worked out from the values. Inside an `fn`,
nothing is known of a `T` (no `.name`, no `+`) unless the `fn` asks for a
trait: `<T: Describe>`.

**Example.**

```leash
type Page<T> { items: List<T>, next: Text? }
enum Result<T, E> { Ok(value: T)  Err(error: E) }

fn first<T>(xs: List<T>) -> T? = if xs.len > 0 { xs.first } else { none }
fn half(n: Int) -> Result<Int, Text> = if n % 2 == 0 { Ok(n / 2) } else { Err("odd") }

main {
  let page = Page { items: ["a", "b"] }                 // a Page<Text>
  let shown = match half(7) {
    Ok(v)    => "{v}"
    Err(why) => why
  }
  say "{first(page.items) ?? "-"} {shown}"
}
```

[SPEC §5, A type that takes a type](https://github.com/nooticr/leash/blob/main/SPEC.md#a-type-that-takes-a-type-paget)

### Field descriptions

```leash,fragment
type <Name> {
  <field>: <type>,   /// <what it holds>
  /// <what it holds>
  <field>: <type>
}
```

**Meaning.** A `///` comment says what a field holds. It is told to every
model that hands in that type, beside the field, so a goal need not list the
fields again. `//` is for people and is told to no one.

**Example.**

```leash
agent reader { provider: local  model: hub::text::qwen_0_5b }

type Invoice {
  number: Text,     /// as printed, like F-2027-001
  /// the total in cents, a whole number
  total_cents: Int
}

main(text: Text = "Invoice F-2027-001, total 1,060.50") {
  agent: reader
  invoice: Invoice = task read {
    goal: "Read this invoice: {text}"
    ensure invoice.total_cents > 0
    ensure text.contains(invoice.number)   else "the number as the invoice prints it"
  }
  return invoice.number
}
```

[SPEC §5, What a field is for](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-field-is-for-)

### fn

```leash,fragment
fn <name>(<input>: <type> [= <default>], ...) -> <type> {
  let <name> = <value>
  ...
  <value>
}
fn <name>(<input>: <type>, ...) -> <type> = <value>
```

**Meaning.** A pure function, written at the top of a file and called
wherever a value goes. It reads only its inputs: no workflow values, no tool,
no model, no person. The same inputs give the same value, so nothing is
recorded for it. Inputs are given in order or by name; one with a default
may be left out. It may call itself; a call in tail position costs no depth.
Its name starts with a small letter. Refused: reading anything but its
inputs, giving another type than it says.

**Example.**

```leash
type Kind = "billing" | "bug" | "question"

fn price(kind: Kind, count: Int = 1) -> Int {
  let each = match kind {
    "billing" => 10
    "bug" | "question" => 5
  }
  each * count
}

fn fact(n: Int) -> Int = if n <= 1 { 1 } else { n * fact(n - 1) }

main {
  say "{price("bug", count: 3)} {fact(5)}"
}
```

[SPEC §5, A value with a name](https://github.com/nooticr/leash/blob/main/SPEC.md#a-value-with-a-name-fn)

### rule

```leash,fragment
rule <name>(<input>: <type>, ...) = <condition>
```

**Meaning.** A condition with a name, written once and asked wherever a
condition goes: an `ensure`, an `if`, a `repeat … until`, a gate, a tool's
`require`, another rule. It reads only its inputs and calls no model. An
agent held to a rule is told what the rule says. One exception: a rule named
by `defer … until` may `check` a tool (see [Queue steps](#queue-steps-add-defer-close)).

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")
rule signed(t: Text) = t.ends_with("Tiphaine") && brief(t, 40)

main(name: Text = "Ana") {
  agent: writer
  note: Text = task write {
    goal: "A note to {name}, signed Tiphaine"
    ensure signed(note)
    ensure note.contains(name)
  }
  return note
}
```

[SPEC §5, Rules](https://github.com/nooticr/leash/blob/main/SPEC.md#rules-a-condition-with-a-name)

### impl

```leash,fragment
impl <Type> {
  fn <name>(self, <input>: <type>, ...) -> <type> = <value>
}
impl<T> <Type><T> { ... }
```

**Meaning.** Methods of a type. A method is an `fn` that takes the value it
is called on first, as `self`, and is called with a `.`: `lead.label()`.
`Self` is the type of the `impl`. An `impl` is for a type or enum of the
program, or for `Text`, `Int`, `Bool` or `Url`. A method may share its name
with a field (`lead.name` reads, `lead.name()` calls), but not with a
language method (`map`, `len` …). Several `impl`s of one type add up.

**Example.**

```leash
type Lead { name: Text, size: Int }

impl Lead {
  fn label(self) -> Text = "{self.name} ({self.size})"
  fn bigger(self, than: Int = 3) -> Bool = self.size > than
}

impl Text {
  fn shout(self) -> Text = "{self.upper}!"
}

main {
  let leads = [Lead { name: "Nord", size: 40 }, Lead { name: "Sud", size: 2 }]
  let big = leads.filter(l => l.bigger(10))
  say "{big.len} {leads.at(1).label()} {"hello".shout()}"
}
```

[SPEC §5, Methods](https://github.com/nooticr/leash/blob/main/SPEC.md#methods-impl)

### trait

```leash,fragment
trait <Name> {
  fn <name>(self) -> <type>
  fn <name>(self) -> <type> = <value>
}
impl <Trait> for <Type> { fn <name>(self) -> <type> = <value> }
```

**Meaning.** A trait names methods. `impl Trait for Type` writes each method
the trait only names; the ones the trait writes out come for free. An `fn`
asks for a trait with `<T: Trait>` (several with `+`), and may then call its
methods on a `T`. Everything is settled before the run. A trait is not a
type: `List<Describe>` is refused; use an `enum`.

**Example.**

```leash
type Lead { name: Text, size: Int }

trait Describe {
  fn describe(self) -> Text
  fn loud(self) -> Text = self.describe().upper
}

impl Describe for Lead { fn describe(self) -> Text = "{self.name} ({self.size})" }
impl Describe for Int  { fn describe(self) -> Text = "number {self}" }

fn show<T: Describe>(x: T) -> Text = "<{x.describe()}>"

main {
  let lead = Lead { name: "Nord", size: 40 }
  say "{show(lead)} {show(7)} {lead.loud()}"
}
```

[SPEC §5, What several types can do](https://github.com/nooticr/leash/blob/main/SPEC.md#what-several-types-can-do-trait)

## Agents

### agent

```leash,fragment
agent <name>[(<input>: <type> [= <default>], ...)] [from <base>] {
  provider: <provider>
  model:    "<model id>" | hub::<kind>::<name> | <model name> | <input>
  <setting>: <value>
  ...
  price { input: "<per million>" output: "<per million>" currency: <CODE> }
  on fail { ... }
}
```

**Meaning.** An agent is a model, or a program, that does tasks. It is
described entirely in the file. A workflow names the agent it uses with
`agent:`; a task may name another with `by:`. A program with one agent that
takes no inputs need not name it: its tasks are that agent's. Keys are never
written in a file: `key:` names the variable that holds one.

| `provider` | What it is |
|---|---|
| `anthropic` | Claude's Messages API |
| `openai` | any endpoint that speaks the OpenAI protocol (most servers do, local ones included) |
| `http` | any agent behind a URL: it receives one turn as JSON and answers `{"text", "calls"}` |
| `local` | a model the engine fetches once and serves on this machine |
| `remote` | a workflow another Leash server exposes: the whole task is handed to it |

**Example.**

```leash
agent writer {
  provider:   local
  model:      hub::text::qwen_0_5b
  system:     "You write plainly."
  thinking:   off
  max_tokens: 800
  on fail { retry 2  notify owner "Nothing was written"  abort }
}

use roles { owner }

main(name: Text = "Ana") {
  agent: writer
  return task "One friendly sentence to {name}"
}
```

[SPEC §2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)

### Agent settings

| Setting | Value | Meaning |
|---|---|---|
| `provider:` | `anthropic`, `openai`, `http`, `local`, `remote` | the door the agent plugs in through |
| `model:` | `"id"`, `hub::text::name`, `hub::text("owner/repo", "file")`, a model `let`, or the name of a variable that holds the id (`SUPPORT_MODEL`) | which model |
| `system:` | `"text {input}"`, or an imported text | the system prompt; may read the agent's inputs |
| `thinking:` | `off`, `low`, `medium`, `high`, `xhigh`, `max` | how much the model thinks; unset keeps its default |
| `tool_calls:` | `native`, `json` | `json` for servers with no tool calls of their own |
| `interface:` | `chat`, `responses`, `oci` | how a `provider: openai` agent is asked: over one of OpenAI's interfaces ([OpenAI's Responses API](ch05-02-providers.md#openais-responses-api)), or in the form of [Oracle's service](ch05-02-providers.md#models-that-oracles-cloud-keeps); `chat` where nothing is said. Of a `remote` agent, `oci`: one that [Oracle's cloud runs](ch05-02-providers.md#an-agent-built-in-oracles-cloud) |
| `tools:` | `[refund, notion.*]`, or `none` | the tools it brings to every task it does, offered to it and to no other agent of that task ([What an agent brings](ch08-05-together.md#what-an-agent-brings-tools-and-knows)). `none`: a model that cannot call tools, which is asked for its result directly |
| `knows:` | `[tariffs top 3]` | the [knowledge](#knowledge) it looks things up in before it begins any task it does |
| `skills:` | `[name, ...]`, or `none` | the skills the agent may load (see [skill](#skill)); in an agent written `from` another, they add to the base's |
| `key:` | the NAME of a variable, or `X per tenant` | the key the model is asked with |
| `oauth`, `basic`, `digest`, `aws`, `oci` | a block, or the name of a sign-in (`aws: cloud`) | in place of a `key`, with a `url`: how a model is asked that a cloud or a company keeps [behind a sign-in](ch05-02-providers.md#a-model-behind-a-sign-in) |
| `context:` | a number | tokens the model holds; a task that cannot fit is not sent, and a conversation that grows past it [makes room](ch05-01-declaring.md#a-conversation-that-grows-long) |
| `long_messages:` | `digest over 8000 characters`, or `none` | a text of the task longer than that (in its goal, in what it reads, or said before) is read as what the workflow `digest` makes of it ([Summing up](ch05-01-declaring.md#summing-up-what-is-long)). `as "In short: {summary}"` says what stands around it, here and in the next two |
| `long_answers:` | `digest over 8000 characters`, or `none` | the same, of an answer of a tool |
| `long_conversation:` | `digest over 60000 characters keep 3 turns`, `digest over 20 turns`, or `none` | what was said and answered before the last turns is read as what the workflow makes of it, once it is that much; what a session or a `history:` brings is counted by itself |
| `max_tokens:`, `max_turns:` | a number | the reply's limit; model turns in one attempt (12 where nothing is said; on the last, the agent is told to hand in what it has) |
| `rest:` | `10m after 5 failures` | when its service failed that many times in a row, over all the runs, it is left alone for that long ([A service that is down](ch10-02-kinds.md#a-service-that-is-down-rest)) |
| `tries:` | 1 to 20 | how many times one request is sent at most while the provider is busy or briefly down; 4 where nothing is said |
| `concurrent:` | 1 to 10000 | how many requests to its model may be under way at once, over every run of the process; one more waits its turn (`waited_ms` in the journal), first come first served |
| `can:` | `["French", "contracts"]` | what it is good for, in your own words: read as `a.can` (and its name as `a.name`), and told to a model that chooses among the agents |
| `temperature:`, `top_p:` | `0.2`, `0.9` (three decimals at most) | sent to the provider; [see Model settings](#model-settings) |
| `stop:`, `seed:` | `["END"]`, `7` | words that end the reply; a seed, for providers that take one |
| `parameters:` | `{ service_tier: "flex" }` | what the provider takes and Leash has no word for, sent as it is written; [see Model settings](#model-settings) |
| `metadata:` | `{ owner: "support" }` | kept with the agent for people and tools: no model reads it, and `leash doc` shows it |
| `system +=`, `tools +=`, `knows +=`, `can +=` | as with `:` | in an agent written `from` another: added to what that one says, and not in its place |
| `rules:` | `[maison, rgpd]` | the [house rules](#house-rules) sets this agent holds its tasks to |
| `persona { … }`, `ensure`, `forbid`, `fix:`, `disclose:` | | house rules written on the agent itself |
| `url:` | `"https://…"`, or a VARIABLE | an endpoint other than the default |
| `key:` | a VARIABLE | the name of the variable that holds the key |
| `headers { … }` | `"X-Team": "growth"`, or a VARIABLE | said in every request to the model or to the `remote` agent, beside the key; those of the agent it starts `from` too |
| `timeout:` | a duration, 1s to 24h | how long one whole answer of the model may take; past it, the turn is given up, a `transient` failure. For a `remote` agent, how long its run is waited for (10m if unset): past it, the run is told to stop, a `transient` failure too. Not on one that `does:` |
| `quiet:` | a duration, 1s to 24h | how long the model may say nothing at all; past it, the turn is given up, a `transient` failure ([a step that has stopped](ch10-02-kinds.md#a-step-that-takes-too-long-and-one-that-has-stopped)). Of a `remote` agent it is each request to it: how its work stands is asked three times before that is a failure. Not on one that `does:` |
| `poll:` | a duration, 100ms to 1h | how long a `remote` agent that is no Leash program is left alone between two looks at its task (unset: a quarter of a second at first, 5s in the end). Less than its `timeout` |
| `does:` | `speech_to_text`, `text_to_speech`, `text_to_image` | a model that hears, speaks or draws |
| `serve:` | `"cmd … {model} … {port}"` | the command that serves a `local` model |
| `voice:`, `size:`, `language:` | a text | for models that speak, draw, hear |
| `takes:` | `[image, pdf, audio, video]` | what the model is sent as the file itself; unset, what its provider takes (see [Files a model sees](#files-a-model-sees)) |
| `hears:` | an agent with `does: speech_to_text` | writes down a recording the model is not sent |
| `max_file:`, `max_turn_files:` | `"20 MB"`, `"32 MB"` | the most one file shown may weigh; all the files of one turn |
| `price { … }` | `input`, `output`, optional `cached`, `searches`, `currency` | per million tokens, for cost and money limits; `searches` per thousand [web searches](#web_search) the model's provider makes |
| `on fail { … }` | actions | the agent's own failure policy (see [on fail](#on-fail)) |

**Meaning.** An input of the agent may be the whole value of `model`, `url`,
`thinking`, `max_tokens`, `max_turns` or `system`, and is read inside the
`system` text. Nothing else takes an input: the provider, the key and the
price are the program's. In an agent written `from` another, `setting: none`
leaves a setting unsaid whatever the base says.

**Example.**

```leash
agent small {
  provider:   openai
  url:        MODEL_URL                     // the NAME of a variable that holds the address
  model:      "my-small-model"              // the name its server serves it under
  tool_calls: json
  context:    4096
  tools:      none
  max_tokens: 600
  max_turns:  4
  price { input: "0.10" output: "0.40" currency: USD }
}

main(text: Text = "a long text") {
  agent: small
  return task "One sentence that sums up: {text}"
}
```

[SPEC §2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), [SPEC §2, What a model holds](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-model-holds-and-what-it-cannot-do)

### Agent inputs

```leash,fragment
agent <name>(<input>: <type> [= <default>], ...) { ... }
agent: <name>(<value>, <input>: <value>)
by: <name>(<value>)
```

**Meaning.** An agent takes inputs, written as a workflow's are. The workflow
or the task that names it gives them, in order, by name, or the first in
order and the rest by name. An input passed over keeps its default; one with
no default must be given. A name alone (`by: writer`) is the agent as a
workflow around bound it, or with its defaults. The `system` text and the
agent's `on fail` read the agent's inputs and nothing else of the workflows
that use it.

**Example.**

```leash
agent writer(company: Text, tone: Text = "plain") {
  provider: local
  model:    hub::text::qwen_0_5b
  system:   "You write for {company}. Your tone is {tone}."
}

main(company: Text = "Atelier Nord") {
  agent: writer(company, tone: "warm")
  return task "A one-line welcome to new customers"
}
```

[SPEC §2, What an agent is given](https://github.com/nooticr/leash/blob/main/SPEC.md#what-an-agent-is-given)

### from

```leash,fragment
agent <name> from <base> { <setting>: <value>  ... }
agent <name>(<more input>: <type>) from <base> { ... }
```

**Meaning.** The new agent starts from the base and replaces what it writes.
What goes together is replaced together: a `model:` replaces the model whole,
and `price { }` and `on fail { }` are replaced as blocks. `setting: none`
leaves a setting unsaid. The base's inputs are the new agent's first inputs;
taking one of them again is refused. The base must be a whole agent, with a
`provider`. A chain that comes back to itself is refused.

**Example.**

```leash
use roles { owner }

agent small {
  provider:   local
  model:      hub::text::qwen3_1_7b
  thinking:   off
  max_tokens: 1200
  system:     "You work on the support desk of an online shop."
  on fail { retry 2  notify owner "A support email was not handled"  abort }
}

agent bigger from small {
  model:    hub::text::qwen3_4b
  thinking: none                     // leave thinking unsaid
}

main(mail: Text = "Where is my parcel?") {
  agent: bigger
  return task "A short reply to: {mail}"
}
```

[SPEC §2, An agent that starts from another](https://github.com/nooticr/leash/blob/main/SPEC.md#an-agent-that-starts-from-another)

### skill

```leash,fragment
skill <name> from "<folder>"

agent <name> {
  skills: [<skill>, ...]          // or: skills: none
}
```

**Meaning.** A skill is a folder in the format of Anthropic's Agent Skills:
a `SKILL.md` whose YAML front matter says a `name` and a `description`,
followed by instructions in Markdown, and any files beside it (references,
templates, examples). An agent that has skills is told, in its system
text, only each skill's name and description. It loads a skill's
instructions with the engine's `load_skill(name)`, and one of the skill's
other files with `read_skill_file(name, path)`, when it decides the skill
fits: a prompt stays small however many skills an agent carries. Both work
with native tool calls and with `tool_calls: json`.

- The folder is written from the folder of the file that declares it, and is
  inside the program's directory. Every file of it is part of the program:
  it is read once, with the program, and the plan's fingerprint covers each
  one, so changing, adding or removing a file is another plan. The version
  kept beside a run holds the folder too.
- Refused at compile time: a missing folder, a folder outside the program or
  holding a link, no `SKILL.md`, a front matter that is missing, not closed,
  or without a `name` or a `description`, a `name` the format refuses
  (lowercase letters, digits and hyphens, at most 64, not holding `claude`
  or `anthropic`), a `description` over 1024 characters, an XML tag in
  either, a skill declared or listed twice, a name in `skills:` that no
  `skill` declares, an agent with skills that says `tools: none`.
- `agent b from a` has `a`'s skills, then its own; `skills: none` leaves them
  behind.
- `path` is from the skill's folder, with `/`. An absolute path, a `..`, a
  file the skill does not have, a file that is not text and one over 64 KiB
  are refused, and the agent is told what the skill does have.
- Each call is on the journal (`tool.called`, `tool.returned`, marked
  `by: skill`) with the skill, the file and its hash. A run played again after
  a crash reads no file: it is answered from the journal and the program.
  `leash audit` checks each hash against the program's skill.
- **A file of a skill is never run**, whatever it is: a script is text the
  agent may read. To let an agent run a script of a skill, declare it as a
  tool of the program (a `tools` set with `allow:`), with its gates, limits
  and approvals.
- In a test, `task t calls load_skill(name: "refund-policy") returns ...`
  plays the call for real; `expect loaded <skill>` and `expect read <skill>
  "<path>"` check it. `leash explain` lists the skills and shows what the
  agent is sent.

**Example.** Two skills in `skills/`, the first with a reference file
(`skills/refunds/SKILL.md`, `skills/refunds/references/windows.md`,
`skills/shipping/SKILL.md`):

```leash,fragment
use roles { owner }

skill refunds  from "skills/refunds"
skill shipping from "skills/shipping"

agent care {
  provider: local
  model:    hub::text::qwen_3b
  skills:   [refunds, shipping]
}

agent careful from care { max_turns: 6 }    // has both skills too

workflow main(message: Text) -> Text {
  agent: care
  task answer -> reply: Text {
    goal: "Answer this customer message: {message}"
    ensure reply.words >= 3 else "a sentence, not a word"
  }
  return reply
}

test "it loads the refund skill and a file of it" {
  run main(message: "May I send my shoes back?") as owner
  task answer
    calls load_skill(name: "refund-policy")
    calls read_skill_file(name: "refund-policy", path: "references/windows.md")
    returns "Shoes can go back within 30 days."
  expect done
  expect loaded refunds
  expect read refunds "references/windows.md"
}
```

[SPEC §2, Skills](https://github.com/nooticr/leash/blob/main/SPEC.md#skills-instructions-an-agent-loads-when-it-needs-them), [`examples/skills`](https://github.com/nooticr/leash/tree/main/examples/skills/)

### House rules

```leash,fragment
rules <name> {
  persona { role: "<text>"  voice: "<text>"  language: <code> }
  ensure <condition over out> [else "<words>"]
  forbid <condition over out> [else "<words>"]
  fix: <expression over out>
  disclose: "<words>"
}
agent <name> { rules: [<name>, ...]  ensure …  forbid …  persona { … }  … }
```

**Meaning.** Rules the house holds for every task an agent does, written once.
A rule reads the result as `out`. The compiler writes the rules of an agent
into each task of that agent whose result is a `Text`, as that task's own
checks and fixes: the same retries, the same `else` words told to the model,
the same journal, the same holes in `leash test`. A rule's text begins with
the set or the agent it comes from, so a refusal says which (`rules maison:
forbid …`). An agent holds its own lines, those of the agent it starts from
(`from`) and every set it attaches; they only add. `forbid c` is `ensure !(c)`.
`disclose` is added at the end of the text when it is not there. A `persona`
goes into the system text, and its `language` is also checked: the engine tells
the language of a text from its script and its little words (`.language`,
`.in_language`), the same on every machine. Two sources that say different
things of a persona field are refused, both named. A rule on an agent none of
whose tasks gives a `Text` is refused.

**Example.**

```leash
rules maison {
  persona { role: "the care desk of Atelier Nord"  voice: "warm, plain"  language: de }
  forbid out.lower.contains_any(["bis morgen", "garantiert"])  else "never promise a date"
  disclose: "Ich bin ein KI-Assistent."
}

rules kurz {
  ensure out.words <= 60   else "at most sixty words"
  fix: out.trim
}

agent care {
  provider: local
  model:    hub::text::qwen3_1_7b
  rules:    [maison, kurz]
  forbid out.contains("IBAN")   else "never write a bank account"
}

agent care_senior from care { model: hub::text::qwen3_4b }     // carries every rule

main(ticket: Text = "Wo ist meine Bestellung?") {
  agent: care
  return task "A short reply to this customer: {ticket}"
}

test "the disclosure is added, the promise refused" {
  run main()
  task answer
    returns "Ihre Bestellung kommt garantiert bis morgen bei Ihnen an."
    then returns "Guten Tag, Ihre Bestellung ist unterwegs und kommt in den nächsten Tagen bei Ihnen an."
  expect done
  expect result.ends_with("Ich bin ein KI-Assistent.")
  expect event ensure.failed in answer
}
```

[SPEC §2, House rules](https://github.com/nooticr/leash/blob/main/SPEC.md#house-rules-what-every-task-of-an-agent-must-respect)

### Model settings

```leash,fragment
agent <name> {
  temperature: <0 to 2>      top_p: <0 to 1>
  stop: ["<words>", ...]     seed: <whole number>
  parameters: { <name>: <text, number, true, false, list or block> ... }
}
```

**Meaning.** Sent with every turn to a provider that takes them; unsaid, the
model's own default stands. `openai` and `local` take all four (over `interface: responses`, neither `stop`
nor `seed`); `anthropic` takes `stop`, and `temperature` (0 to 1) or `top_p` for Claude models before 4.7
only: the rest is refused by the compiler; `http` receives them as a
`settings` object in the turn; `remote` takes none. `from` carries them and
`temperature: none` leaves one unsaid. `parameters` go into each request as they are
written, at its top. A setting with a word of its own is refused among them, and so is what the
engine writes itself (`messages`, `tool_choice`, `stream`). Those of a variant add to its base's.

**Example.**

```leash
agent steady {
  provider:    openai
  url:         MODEL_URL
  model:       "my-small-model"
  temperature: 0.2
  top_p:       0.9
  stop:        ["###"]
  seed:        7
}

main(text: Text = "a long text") {
  agent: steady
  return task "One sentence that sums up: {text}"
}
```

[SPEC §2, What the model is sent besides the words](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-model-is-sent-besides-the-words-temperature-top_p-stop-seed)

### Models by name

```leash,fragment
let <name> = await hub::<kind>::<catalogue name>
let <name> = await hub::<kind>("<owner>/<repo>", "<file part>"[, "<second file>"])
agent <name> { provider: local  model: <name> }
agent <name> { provider: local  model: hub::<kind>::<catalogue name> }
```

**Meaning.** A model of the engine's catalogue is named by its path:
`hub::text::…` (answers in words), `hub::speech_to_text::…`,
`hub::text_to_speech::…`, `hub::text_to_image::…`. `leash models` prints the
catalogue. Any other model of the Hugging Face hub is written out by its
repository and part of its file name. At the top of a file, `let` names a
model only, once, for several agents. For `provider: local`, the engine
fetches the model, starts its server on this machine and stops it at the end.
A name the catalogue does not have is refused, with the names it has.
`huggingface("owner/repo", "file")`, the older spelling, is still read as
`hub::text(...)`.

**Example.**

```leash
let small = await hub::text::qwen_0_5b

agent here  { provider: local  model: small }
agent there { provider: local  model: hub::text("owner/some-model-GGUF", "Q4_K_M") }

main(name: Text = "Ana") {
  agent: here
  let note = task "One friendly sentence to {name}"
  let other = task "Say this again, shorter: {note}" { by: there }
  return other
}
```

[SPEC §3, Models by name](https://github.com/nooticr/leash/blob/main/SPEC.md#models-by-name)

### Several agents

```leash,fragment
agents: [<agent>, <agent>(<values>), ...]
```

**Meaning.** A workflow names as many agents as it needs, once. The first
does every task that names none; the others are reached by a task's `by:` or
an `escalate to`, in this workflow and the ones inside it. `agent: x` is the
same list with one name. Naming agents twice, or one agent twice, is refused.

**Example.**

```leash
agent junior(company: Text) { provider: local  model: hub::text::qwen_0_5b  system: "You write for {company}." }
agent senior(company: Text) { provider: local  model: hub::text::qwen3_4b   system: "You review for {company}." }

main(company: Text = "Nord") {
  agents: [junior(company), senior(company)]
  draft: Text = task write {
    goal: "A welcome note to a new customer"
    ensure draft.words <= 60
  }
  final: Text = task check {
    by:   senior
    goal: "Fix any mistake in this note and hand it back: {draft}"
    ensure final.words <= 60
  }
  return final
}
```

[SPEC §2, Several agents](https://github.com/nooticr/leash/blob/main/SPEC.md#several-agents)

### An agent as a value

```leash,fragment
workflow <name>(<input>: Agent [= <agent>]) -> <type> { agent: <input> ... }
let <name> = <agent>(<values>)
<agent> == <agent>
```

**Meaning.** `Agent` is a type. A list holds agents, a record has one for a
field, a workflow takes one as an input, a task or a person may choose one.
Where an agent works (`agent:`, `agents:`, `by:`, `escalate to`), a value is
named alone, by its name or its path (`desk.worker`). Read as text, an agent
is its name. From the command line it is given by name: `checker=senior`. The
compiler follows the value back to every agent it may be, and refuses a task
that rests on an `on fail` one of them lacks.

**Example.**

```leash
use roles { owner }

agent junior { provider: local  model: hub::text::qwen_0_5b }
agent senior { provider: local  model: hub::text::qwen3_4b }

workflow review(text: Text, checker: Agent) -> Text {
  agent: checker
  on fail { retry 1  notify owner "No verdict"  abort }
  verdict: Text = task check {
    goal: "Is this note clear? Answer in one sentence: {text}"
    ensure verdict.words >= 3
  }
  return "{checker}: {verdict}"
}

main(note: Text = "Welcome aboard.", who: Agent = junior) {
  run review(note, senior) -> first
  run review(text: note, checker: who) -> second
  return "{first}\n{second}"
}
```

[SPEC §2, An agent is a value](https://github.com/nooticr/leash/blob/main/SPEC.md#an-agent-is-a-value)

### Remote agents

```leash,fragment
agent <name>[(<input>: <type>)] {
  provider: remote
  [interface: oci]
  url:      <VARIABLE> | "<address>"
  key:      <VARIABLE>
  headers   { "<header name>": "<text>" | <VARIABLE> ... }
  timeout:  <duration>
}

task <name> { by: <agent>  goal: "..."  [questions: <workflow>[(...)]]  [conversation: <Text?>] ... }
```

**Meaning.** The task is handed whole to a workflow another Leash server
exposes (see [expose](#expose)), or to an agent of any other kind whose card
says it speaks [Agent2Agent](https://a2a-protocol.org), found at the address,
under it, or at the root of its host. For a Leash program, the agent's inputs are that workflow's
inputs, by name; an input named `goal` there receives the task's goal. Another
agent is sent the goal, the checks and the shape of the answer in words, and
the inputs as data. What comes back is held to the task's type and `ensure`s here. A failure there, an
address that does not answer, or a result refused here is a failed attempt.
`model`, `system`, `thinking`, `max_tokens`, `tool_calls`, `interface`, and a task's
`tools:`, `requires:` and `answer:` are refused for a remote agent.
With `interface: oci` it is an agent that [Oracle's cloud runs](ch05-02-providers.md#an-agent-built-in-oracles-cloud), at the address of its endpoint: each task
is a session there, and `tools:` are the functions of its caller's that it may call.
`questions: <workflow>[(<input>: <value>, …)]` in the task names the workflow
that answers what the agent asks: the question goes in its first `Text` that is
not given, the words it may be answered with in `choices: List<Text>` if it has
one, and the `Text` it returns is sent back to the same task. At most 12
questions an attempt. Without it, a question fails the attempt.
`conversation: work(<task>).conversation` goes on in the conversation of an earlier task, with an agent of
Agent2Agent; none begins a new one. The answer of an agent that streams is read as it comes. The calls of the
protocol one by one are the tools of an `api` ([a2a and rpc](#a2a-and-rpc)).

**Example.**

```leash
use roles { owner }

type Outreach { company: Text, message: Text }

agent writer { provider: local  model: hub::text::qwen_0_5b }

agent sdr(seller: Text) {
  provider: remote
  url:      SDR_URL
  key:      SDR_KEY
  timeout:  5m
  on fail { retry 1  escalate to writer  notify owner "No message"  abort }
}

main(company: Text = "Nord") {
  out: Outreach = task reach {
    by:   sdr("Atelier Nord")
    goal: "Qualify {company} and draft the first message to it."
    ensure out.message.contains(company)
  }
  return out.message
}
```

[SPEC §2, A remote agent](https://github.com/nooticr/leash/blob/main/SPEC.md#a-remote-agent-a-task-handed-to-another-program)

### quarantined

```leash,fragment
agent <name> { ... quarantined }
```

**Meaning.** An agent that reads untrusted text and can do nothing with it but
answer in the program's own words: the dual-model pattern as a declaration. The
compiler refuses a task it may perform that is offered a tool (nor `calc`), a
result that can hold text outside a field marked `untrusted` (a choice type, a
`Bool`, or a record whose open fields are `untrusted`; a bare `Text` is
refused), and an agent that is `remote`, has `skills`, or `escalate`s to
another agent. An agent that starts from a quarantined one is quarantined.
What it writes is untrusted, so the program may act on a word of a choice
type, and a field marked `untrusted` still cannot reach a tool that acts.

**Example.**

```leash
use roles { owner }

agent reader { provider: http  url: "http://agent.invalid"  quarantined }

type Wish = "refund" | "question" | "other"

api shop {
  url: "https://shop.example/v1"
  tool refund(order: Text) -> Text once post "/refunds" "Refund an order."
}

policy { approve tool_call shop.refund by owner }

main(mail: Text untrusted spotlight delimit = "Please refund order A-1") {
  agent: reader
  wish: Wish = task read {
    goal: "What does this customer want? {mail}"
    ensure wish.exists
  }
  if wish == "refund" {
    call refund(order: "A-1") -> done: Text
  }
  return wish
}

test "the reader answers in the program's words" {
  run main() as owner
  task read returns "question"
  expect done
}
```

[SPEC §3, Marking what came from outside](https://github.com/nooticr/leash/blob/main/SPEC.md#marking-what-came-from-outside-spotlight-and-quarantined)

### record

```leash,fragment
agent <name> { ... record: <all | result> }
```

**Meaning.** `record: result` keeps what the agent was asked, what it said, and
the inputs and answers of its tools out of the run's journal. The journal has the
turns with their cost, the names of the tools, the result and its checks. After a stop, the
task's attempt begins again from its first turn. So the compiler refuses such
an agent a tool that acts, `delegate` and `make`. The words are not on the server's feed either. An agent made from it
keeps to it, unless it says `record: all`.

**Example.**

```leash
type Mood = "calm" | "worried" | "in danger"

agent listener { provider: http  url: "http://agent.invalid"  record: result }

main(said: Text) -> Mood {
  agent: listener
  mood: Mood = task hear {
    goal: "How is this person? {said}"
    ensure mood.exists
  }
  return mood
}

test "only the word is kept" {
  run main(said: "I cannot sleep")
  task hear returns "worried"
  expect result == "worried"
}
```

[SPEC §3, record: result](https://github.com/nooticr/leash/blob/main/SPEC.md#an-agent-whose-words-are-not-written-down-record-result)

### Models that hear, speak and draw

```leash,fragment
agent <name> { provider: local  model: hub::speech_to_text::<name> }
agent <name> { provider: local  model: hub::text_to_speech::<name>  voice: "<voice>" }
agent <name> { provider: local  model: hub::text_to_image::<name>   size: "<w>x<h>" }
agent <name> { provider: openai  model: "<id>"  does: <speech_to_text | text_to_speech | text_to_image> }
```

**Meaning.** Their work is a task like any other, with a result, `ensure` and
`on fail`. A model that hears reads the one `Audio` its task `reads:` and
hands in a `Text`. A model that speaks is given its goal and hands in an
`Audio`; one that draws hands in an `Image`. The file is written under
`out/<run>/` by the engine. They take no `system`, `thinking`, `tool_calls`
or `tools`, and no `judge` of their own work.

**Example.**

```leash
agent ear   { provider: local  model: hub::speech_to_text::whisper_tiny }
agent voice { provider: local  model: hub::text_to_speech::tiny_voca }
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(memo: Audio = "memo.wav") {
  agent: writer
  task hear -> said: Text {
    by:    ear
    reads: [memo]
    ensure said.words >= 2
  }
  task answer -> reply: Text {
    goal: "Answer this voice memo in one friendly sentence: {said}"
    ensure reply.words <= 30
  }
  task speak -> spoken: Audio {
    by:   voice
    goal: "{reply}"
    ensure spoken.exists
  }
  return spoken
}
```

[SPEC §3, Models that hear, speak and draw](https://github.com/nooticr/leash/blob/main/SPEC.md#models-that-hear-speak-and-draw)

### Files a model sees

```leash,fragment
agent <name> { provider: <provider>  model: "<id>"  takes: [image, pdf, audio, video]  hears: <agent>
               max_file: "20 MB"  max_turn_files: "32 MB" }
task <name> -> <out>: <Type> { reads: [<a file>, <a list of files>]  tools: [<a tool that answers a file>] }
```

**Meaning.** A value `reads:` names whose type is a file (`Image`, `Audio`,
`Video`, `Document`, `Model3D`, `File`, or a list of them) is shown to the
task's model with its first message, and so is each file inside a record it names (`claim.photo` of `reads: [claim]`); a file a tool answers (a picture an MCP
server sends, the body of an `api` call that is a file, a path a tool or an
offered workflow hands back) is kept under `out/files/` and shown with the
tool's answer. What goes as the file itself is what the provider takes:

| provider | as itself | `takes` may add |
|---|---|---|
| `anthropic` | pictures, PDFs | — |
| `openai` | pictures; PDFs on OpenAI's own service | `pdf`, `audio` (WAV, MP3) |
| `http` | — | `image`, `pdf`, `audio`, `video` (in `files`) |
| `local`, `tool_calls: json` | — (words only) | — |

The rest takes another form: a PDF or an office file its text, a file of text
its text, a recording what the agent `hears:` writes down, a video stills
taken by `ffmpeg` (one a second, eight at most) and what is said in it, a 3D
model the numbers the engine works out of it (meshes, vertices, faces,
bounds) and its text form. Other bytes are refused, and so, where the
program is read, is a recording to an agent sent files that is not sent
recordings and has no `hears:`. The journal names each file by its path,
type, size and `sha256`, never its bytes.

**Example.**

```leash
agent ear  { provider: openai  does: speech_to_text  model: "speech-model" }
agent eyes { provider: anthropic  model: "vision-model"  key: ANTHROPIC_API_KEY  hears: ear  max_file: "10 MB" }

main(plan: Document = "plan.pdf", site: List<Image> = [], memo: Audio = "memo.wav", part: Model3D = "part.glb") -> Text {
  agent: eyes
  task review -> notes: Text {
    reads: [plan, site, memo, part]
    goal:  "Say what on the site differs from the plan"
    ensure notes.words >= 20
  }
  return notes
}
```

[SPEC §3, Files a model sees](https://github.com/nooticr/leash/blob/main/SPEC.md#files-a-model-sees)

## Tools and the application's code

### tools

```leash,fragment
tools <name> {
  url: "<address of an MCP server, with {input}>" | <VARIABLE>
  [key: <VARIABLE> [per tenant] | oauth { ... } | basic { ... } | digest { ... } | aws { ... } | oci { ... } | oauth: <name> | ...]
  [headers { "<header name>": "<text>" | <VARIABLE> ... }]
  [x402 { ... }]
  [ucp: "<address of the buyer's profile>" [mandate { ... }]]
  [use: all | [<tool> | <server name> as <tool> | "<server name>" as <tool>, ...]]
  [reads: all | [<tool>, ...]]
  [untrusted: all | [<tool>, ...]]
  [once: all | [<tool> [by <input>], ...]]
  [optional: all | [<tool>, ...]]
  [timeout: <duration>]
  [quiet: <duration>]
  [tries: <N>]
  [metadata: { <name>: <value> ... }]
  [client: { name: "<text>"  version: "<text>" }]
  [protocol: "<version>"]
  [tool [<server name> as] <contract>]
}
```

**Meaning.** A set of tools on an MCP server, of any version of the protocol
since 2024-11-05 (an SSE address too): the engine finds out which. `protocol: "2025-06-18"` says it, and a server that speaks
another fails the call; `client` is whom the server is told that it speaks with, in place of `leash`. `use:` lets tools in by name;
a tool with a contract (below) is let in without being listed. A task is
offered only the tools its own `tools:` list names. `key:` names the
variable that holds the server's token. A call that gets no answer in its `timeout` (60s if unset) is
tried again, then fails. `leash tools lock` writes `tools.lock`, so that a
tool that changed on its server stops the run before anything is played. `ucp:` says that
the server is a shop. That, and the blocks `oauth`, `x402` and `mandate`, are in
[Agents that buy](ch08-04-buying.md).

`"notion-fetch" as notion_fetch` lets in a tool its server names otherwise:
the program, its policy, its tests and its journal say `notion_fetch`; the
server is sent `notion-fetch`. A name in quotes needs its `as`. `reads:` and
`untrusted:` are a short contract for the tools of the set that have none:
the tools named in `reads:` only read and the others act; the tools named in
`untrusted:` answer untrusted text (see [untrusted, acts and
reads](#untrusted-acts-and-reads)). The tools named in `once:` do a thing
once, as `once` says in a contract, and `by <input>` once across runs for
each value of that input (see [once](#once)).

`use: all` lets in every tool the server lists when a run begins, and
`notion.*` in a task's `tools:` offers the set whole (that of a set that names
its tools too). The run keeps the list it began with. A server's
`notion-search` is `notion_search` in the program. A run does not begin where
the policy names a tool of the set that is not listed. With a `tools.lock`, a
tool added since is offered to nobody until it is locked. In a test the server
has the tools the test speaks for ([Every tool of a
server](ch08-01-declaring.md#every-tool-of-a-server-use-all)).

**Example.**

```leash
agent researcher { provider: local  model: hub::text::qwen_0_5b }

tools web {
  url:     "https://tools.example/mcp"
  key:     WEB_TOKEN
  use:     [search]
  timeout: 30s
}

main(company: Text = "Nord") {
  agent: researcher
  fact: Text = task research {
    goal:  "One fact about {company}, found with search"
    tools: [search]
    ensure fact.contains(company)
  }
  return fact
}
```

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)

### Tool contracts

```leash,fragment
tool <name>(<input>: <type>, ...) [-> <type>] [<marks>] [<request>] "<description>"
  [require <condition> else "<words>"]
  [fails <status or "words"> as <kind or ok>]

tool <name> {
  describe: "<description>"
  input  { <input>: <type>, ... }
  output: <type>
  [once] [acts | reads] [untrusted]
  [resource "<address with {input}>" | prompt "<name>" | list "tools" | "prompts" | "resources" | "templates"]
  [body <input>]
  [require <condition> else "<words>"]
}
```

**Meaning.** A contract says what a tool takes and answers, in the program's
words. Written inside `tools` or `api`. The agent is told the contract's
description and arguments, never the server's. Arguments are checked against
`input` before the call leaves the engine; an answer that is not of the
`output` type is not shown to the agent. Marks:

- `once`: in one attempt of a task, the same call is not made twice.
- `acts`: the tool changes something outside. `reads`: it does not (for an
  api `post` that only searches).
- `untrusted`: its answer is text someone outside wrote.

A tool of an MCP server with `resource "docs://{name}"` reads what the server
holds at that address, instead of calling a tool of the server. Every input
has its place in the address; `{+path}` keeps the slashes of a path, and `{?version}` leaves out what is none
([the forms](ch08-01-declaring.md#an-address-with-parts-that-may-be-left-out)). With
`prompt "review"` it has the server fill in a prompt of its own, and answers its
words (`-> Text`) or its messages (`-> List<T>`, with `role`, `text`, `file`);
with `list "tools"` it answers what the server has. All three only read:
neither `once` nor `acts`. `resource "{+uri}"` reads an address as the server
listed it.

In a set with a `url`, the address may have parts that are inputs of each of its
tools (`url: "https://{shop}.desk.example/mcp"`), and an input may be a header of the request
(`trace: Text as header "X-Trace"`, or a map `as headers`). `body <input>` gives
the server's tool that one record, map or `Json` as all its arguments ([A server that
differs from call to call](ch08-01-declaring.md#a-server-that-differs-from-call-to-call)).

The one-line form is the one the examples use. A tool of an MCP server with a
contract must have a `describe` and an `input`.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text untrusted   "Read one page of a company's site."
  tool guide(name: Text) -> Text resource "docs://guides/{name}"   "Read one of our guides."
  tool record_entry {
    describe: "Write one order's total into a ledger book."
    input  { book: Text, order_id: Text, total_cents: Int }
    output: Text
    once
  }
}

main(site: Text = "https://nord.example/about") {
  agent: writer
  call guide(name: "ledger") -> how: Text
  call fetch_page(url: site) -> page: Text
  call record_entry(book: "2027", order_id: "A-1", total_cents: 1200) -> receipt: Text
  return receipt
}
```

[SPEC §3, What the program says of a tool](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-program-says-of-a-tool)

### api

```leash,fragment
api <name> {
  url: "<base address, with {input}>" | <VARIABLE>   // "{at}", with hosts: the whole address is an input; or hosts alone: ["<host>" | "*.<domain>" | "https://<host>/<path>/", ...]
  [key: <VARIABLE> [per tenant]
   | basic { user: <VARIABLE> | "<name>"  password: <VARIABLE> } | digest { user: ...  password: ... }
   | aws { id: <VARIABLE>  secret: <VARIABLE>  [session: <VARIABLE>], or identity: machine, or profile: "<name>"
           [region: "<region>" | <VARIABLE>] [service: "<service>" | <VARIABLE>] }
   | oci { tenancy: "<ocid>" | <VARIABLE>  user: "<ocid>" | <VARIABLE>  fingerprint: "<fingerprint>" | <VARIABLE>  key: <VARIABLE>,
           or token: <VARIABLE>  key: <VARIABLE>, or identity: machine, or profile: "<name>" }
   | oauth: <name> | basic: <name> | digest: <name> | aws: <name> | oci: <name>
   | oauth { identity: google  scopes: ["<scope>", ...] } | oauth { credentials: <VARIABLE>  scopes: ["<scope>", ...] [user: <VARIABLE>] }
   | oauth { identity: azure  resource: "<address>" [client: <VARIABLE>] }
   | oauth { token: "<sign-in address, with {input}>" | <VARIABLE> [per tenant], or issuer: "<address>" | <VARIABLE> [per tenant]
             client: <VARIABLE>  [secret: <VARIABLE> [secret_in: header | form | signature] | signs: <VARIABLE> [kid: "<name>"] | assertion: <VARIABLE>]
             [refresh: <VARIABLE> | user: <VARIABLE> password: <VARIABLE> | subject: <VARIABLE> [as <kind>] [actor: <VARIABLE> [as <kind>]]
              | grant: assertion [user: <VARIABLE>]]
             [scopes: ["<scope>", ...]] [audience: "<service>" | ["<service>", ...]] [resource: "<address>"]
             [renew: "<address>" | <VARIABLE>] [body: json] [issued_by: ["<address>", ...]] }
   | oauth { account: per person  issuer: "<address>" | issuer: discover | token: "<sign-in address>" authorize: "<address>" [revoke: "<address>"] [renew: "<address>"]
             client: <VARIABLE> | register [register: "<address>"]  [secret: <VARIABLE> [secret_in: header | form | signature] | signs: <VARIABLE> [kid: "<name>"] | assertion: <VARIABLE>]
             [scopes: ["<scope>", ...]] [audience: "<service>" | ["<service>", ...]] [resource: "<address>"] [body: json] [issued_by: ["<address>", ...]]
             [redirect: "/<path>"] [pkce: required] }]
  [x402 { wallet: <VARIABLE> network: "<network>" asset: "<token>" currency: <CODE> }]
  [header: "<header name>" | query: "<name>" | cookie: "<name>"]
  [headers { "<header name>": "<text>" | <VARIABLE> ... }]
  [timeout: <duration>]
  [quiet: <duration>]
  [poll: <duration>]   // with a2a: yes
  [tries: <N>]
  [metadata: { <name>: <value> ... }]
  tool <name>(<input>: <type> [as [query | header | cookie] "<name>" | as query | as headers] [= <default>], ...) -> <type> [once [by <input>]] <get|post|put|patch|delete|head|options|method "<METHOD>"> "<path with {input}>" [body <input> | body <value of the inputs> | body none] [as form | as form[] | as parts | as json | as xml "<root>" | as "<media type>"] [headers { "<header name>": <value of the inputs> ... }] "<description>"
  tool <name> {
    <get|post|put|patch|delete|head|options> "<path>"
    describe: "<description>"
    input { <input>: <type>, ... }
    output: <type>
  }
}
```

**Meaning.** Tools that are plain HTTP requests, for a service with no MCP
server. Each tool is one request. What the path names (`{email}`) goes into
the path, percent-encoded as one segment (`{+path}` keeps the slashes of a path, `{?state,tags*}` begins a query and leaves out what is none:
[the forms of an address](ch08-01-declaring.md#an-address-with-parts-that-may-be-left-out)); other inputs go in the query for
`get` and `delete`, and in a JSON body for `post`, `put`, `patch`, a `delete` that says `as json` and any other method (`method "PROPFIND" "/files"`; `method "{verb}"` is an input whose type lists the methods). `body payload` sends that
one input as the whole body, as it is, and the others in the query; `body none` sends no body, not even `{}`, and every input in the query. `body { query: "…", variables: { id: id } }` sends a value made of the inputs, and
`headers { "X-Run": "run-{id}" }` a header made of them ([a body and headers written out](ch08-01-declaring.md#a-body-and-headers-written-out)). `as form` sends the fields of a form
(`application/x-www-form-urlencoded`) in place of JSON, for services such as Stripe and Twilio: `metadata[order]=A-1` for what is inside another, a list as
its name once for each, or with `as form[]` as `tags[]=a`; `as parts` sends them as `multipart/form-data`; `as xml "order"` as the elements of one
([A service that speaks XML](ch08-01-declaring.md#a-service-that-speaks-xml-as-xml)), and `as "text/csv"` announces a body as that. An input goes under its own name, or the
one `as "page[size]"` says; `as query "dry_run"` puts it in the query and `as header "If-Match"` in a header, `as cookie "lang"` in a cookie, whatever the method; of a `Map<Text, Text>`, `as query` and
`as headers` do so with each entry, under its key. A list in a query
is its name once for each value. The key
is sent as `Authorization: Bearer …`, in the header `header:` names, in the cookie `cookie:` names, or in the address under the name `query:` gives (`...?api_key=…`,
shown nowhere). A `///` beside an input says what it is for, to the agent. A path that is empty or begins with `?` is the `url` itself. `headers` are said in every
request beside it. With `basic` a name and a password are sent with every request, with `digest` they are proved and not sent. With `aws` and `oci` each request is signed as Amazon's and Oracle's clouds want it. With `oauth`,
the engine signs in for a token and sends that ([the ways of signing in](ch08-01-declaring.md#a-service-that-wants-more-than-a-key)). A sign-in that several
sets share has a name: `oauth erp { ... }`, `basic legacy { ... }`, `digest old { ... }`, `aws cloud { ... }` or `oci house { ... }` at the top of a file, and `oauth: erp` in each. With `x402`, it pays a
service that asks for money by the call, no more than the tool's `pay: Money`
(see [Agents that buy](ch08-04-buying.md)). A
JSON answer is read as the value it is. A `post`, `put`, `patch`,
`delete` or `method "…"` acts, unless marked `reads`. A tool whose type is optional
(`-> Company?`) reads a 404 as none. `tries` is how many times one call is sent at
most while the service is busy or briefly down (6 if unset), and `rest: 10m after 5 failures` leaves the service alone for so long once that many
calls in a row failed, over all the runs ([The service of a tool](ch10-02-kinds.md#the-service-of-a-tool)). An input with a default may be left out of a call. An answer that is no
text (a picture, a zip) fails a tool that gives `Text`: say `-> File` or `-> Image`.

An input that is a file (`Image`, `File`…) is sent itself: alone with `body photo`, else as a part of a form
(`multipart/form-data`).

With `openapi: "<file>"` its tools can name the operations of that document ([openapi and operation](#openapi-and-operation)).
With `proto: "<file>.proto"` the service speaks gRPC, and its tools are its calls ([proto and rpc](#proto-and-rpc)).
With `a2a: yes` it is an agent, and its tools are the calls of Agent2Agent ([a2a and rpc](#a2a-and-rpc)).

An `api` with no `url` holds tools whose address comes with the call: `tool tell(to:
Url, job: Text) -> Text once post "{to}" "..."`. It takes no key, goes to `https://`
only, and never to this machine or its network but at a host an `egress allow` names. A `get` of such a set follows up to five
redirects, each held to the same.

A `url` may have parts that the call fills in, `https://{shop}.shops.example/v1`: each tool has an input of that name, and in the host it is one
word of letters, digits and `-`. `hosts: ["*.partner.example"]`, in an `api` with no `url`, says at which hosts the addresses of its calls may be, and lets it have a
key. Where a key goes along, the input that decides the host is given by the program (`tools: [orders(shop: shop)]`) and not by an agent or an untrusted
text, unless each host is written out ([A host that differs from call to call](ch08-01-declaring.md#a-host-that-differs-from-call-to-call)).

**Example.**

```leash
agent clerk { provider: local  model: hub::text::qwen_0_5b }

type Contact { id: Int, name: Text }

api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool find_contact(email: Text) -> Contact          get  "/contacts/{email}"        "Find a contact by its email."
  tool add_note(id: Int, body: Text) -> Text once    post "/contacts/{id}/notes"     "Add a note to a contact."
}

main(email: Text = "ana@nord.example") {
  agent: clerk
  call find_contact(email: email) -> who: Contact
  call add_note(id: who.id, body: "Called today") -> receipt: Text
  return "{who.name}: {receipt}"
}
```

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)

### openapi and operation

```leash,fragment
api <name> {
  [url: "https://<host>/<path>" | <VARIABLE>]
  openapi: "<file>.yaml" | "<file>.json"
  tool <name>(<input>: <type> [as "<its name there>" | as query "<name>" | as header "<name>"] [= <default>], ...) -> <type>
    [reads] [once [by <input>]] operation "<operationId>" | "<METHOD> <path>" [body <input>] "<description>"
}
```

**Meaning.** Tools that are operations of a service's OpenAPI document (3.0, 3.1 or Swagger 2.0), which is a file of the program. The document
gives the method, the path, the place of each input and, without a `url`, the address. `leash check` holds each tool to its operation. Everything else an `api` has goes with it.

| In the document | In the program |
|---|---|
| `string`, `integer`, `number`, `boolean` | `Text`, `Int`, `Number`, `Bool` |
| a `string` with an `enum` | a type of those words; to read an answer, one with all of them, or `Text` |
| an `object` | a record of its fields: all the service needs, to send; those the program wants, to read |
| `array`, an `object` of `additionalProperties` | `List<…>`, `Map<Text, …>` |
| `format: binary` | a file: `File`, `Image`… |
| `oneOf` of several shapes, or nothing said | any type; `Json` takes it as it is |
| a parameter `per-page` | `per_page`, or any name with `as "per-page"` |
| a body with several fields | an input each, or one record with `body <input>` |

**Refused:** an operation the document has not, an input it does not take, one it needs and the tool has not, a type that is another there, a
word of a choice that the other side does not know. A document at a web address is read by `leash fetch`
([Documents kept at an address](ch13-04-documents.md)).

**Example.**

```yaml
openapi: 3.1.0
info: { title: Pets, version: "1" }
servers: [{ url: "https://pets.example.com" }]
paths:
  /pets/{petId}:
    get:
      operationId: getPet
      parameters: [{ name: petId, in: path, required: true, schema: { type: integer } }]
      responses:
        "200":
          content:
            application/json:
              schema: { type: object, required: [name], properties: { name: { type: string }, age: { type: integer } } }
```

```leash,with=pets.yaml
type Pet { name: Text, age: Int? }

api pets {
  openapi: "pets.yaml"
  tool pet(pet_id: Int) -> Pet  operation "getPet" "One pet."
}

main(id: Int = 7) {
  call pet(pet_id: id) -> found: Pet
  return found.name
}
```

[SPEC §3, A service held to its OpenAPI document](https://github.com/nooticr/leash/blob/main/SPEC.md#a-service-held-to-its-openapi-document-openapi)

### proto and rpc

```leash,fragment
api <name> {
  url: "https://<host>:<port>" | <VARIABLE>
  proto: "<file>.proto"
  tool <name>(<field>: <type> [as "<field>" | as header "<name>"] [= <default>], ...) -> <type>
    [reads] [once [by <input>]] rpc "<package>.<Service>/<Method>" [body <input>] "<description>"
}
```

**Meaning.** Tools that are the calls of a service that speaks gRPC. The `.proto` is in the program's folder with those it imports,
is read each time the program is checked, and is part of its plan. The compiler holds each tool to its call: the inputs are fields of the message
that is sent, the type has fields of the one that comes back. Everything else an `api` has goes with it.

| In the `.proto` | In the program |
|---|---|
| `string`, `bool` | `Text`, `Bool` |
| `int32`, `sint64`, `fixed32` and the others that count | `Int` |
| `float`, `double` | `Number` |
| `bytes` | `Text`, in base64; or an input that is a file |
| `enum State` | `Text`, or `type State = "STATE_OPEN" \| "STATE_PAID"` |
| `message Line` | a record of its fields, or of some; `Json` |
| `repeated Line`, `map<string, int32>` | `List<Line>`, `Map<Text, Int>` |
| `optional string`, a message, one of a `oneof` | `T?`: none where it was not sent |
| `Duration` | `Duration` (or `Text`: `"1.5s"`) |
| `Timestamp`, `FieldMask` | `Text`: `"2026-05-01T09:00:00Z"`, `"name,address"` |
| `StringValue`, `Int64Value`… | `Text?`, `Int?` |
| `Struct`, `Value`, `Any` | `Json` |
| `Empty` | no input, no type |
| `returns (stream Order)` | `-> List<Order>`, once the stream has ended |
| `(stream Reading)` | an input that is a `List<Reading>`, sent with `body readings` |

A call acts unless it is marked `reads`. A failure is read as the HTTP status that says the same, and `failure_code` is the service's own name for
it, or the status's:

| gRPC says | `failure_status` | Its kind |
|---|---|---|
| `NOT_FOUND` | 404 (none, for a tool `-> T?`) | `capability` |
| `INVALID_ARGUMENT`, `FAILED_PRECONDITION`, `OUT_OF_RANGE` | 400 | `validation` |
| `UNAUTHENTICATED`, `PERMISSION_DENIED` | 401, 403 | `auth` |
| `ALREADY_EXISTS`, `ABORTED` | 409 | `validation` |
| `RESOURCE_EXHAUSTED` | 429, asked again first | `quota` |
| `UNAVAILABLE` | 503, asked again first | `transient` |
| `DEADLINE_EXCEEDED` | 504 | `transient` |
| `INTERNAL`, `UNKNOWN`, `DATA_LOSS` | 500 | `transient` |
| `UNIMPLEMENTED` | 501 | `capability` |

**Example.**

```proto
syntax = "proto3";
package shop.v1;
service Orders {
  rpc GetOrder(GetOrderRequest) returns (Order);
  rpc CancelOrder(CancelOrderRequest) returns (Order);
}
message GetOrderRequest { string id = 1; }
message CancelOrderRequest { string id = 1; optional string why = 2; }
enum State { STATE_UNSPECIFIED = 0; STATE_OPEN = 1; }
message Order { string id = 1; State state = 2; int64 price_cents = 3; }
```

```leash,with=orders.proto
type Order from "orders.proto#Order"

api orders {
  url: ORDERS_URL
  key: ORDERS_KEY
  proto: "orders.proto"
  tool order(id: Text) -> Order?  reads rpc "shop.v1.Orders/GetOrder" "One order."
  tool say_why(id: Text, reason: Text as "why") -> Order  once rpc "shop.v1.Orders/CancelOrder" "Cancels an order."
}

main(id: Text = "A-1") {
  call order(id: id) -> found: Order?
  return match found { none => "there is none", o => "{o.state}" }
}
```

[SPEC §3, A service that speaks gRPC](https://github.com/nooticr/leash/blob/main/SPEC.md#a-service-that-speaks-grpc-proto)

### a2a and rpc

```leash,fragment
api <name> {
  url: "https://<host>/<path>" | <VARIABLE>
  a2a: <yes | "1.0" | "0.3">
  [call_back: "<path of a webhook from a2a>"]
  tool <name>(<input>: <type> [as "<place>"] [= <default>], ...) [-> <type>] [once [by <input>]] rpc "<call>" [body <input>] "<description>"
}
```

**Meaning.** The service is an agent that speaks [Agent2Agent](https://a2a-protocol.org) over JSON-RPC, and each tool is one call of it. Its card is read
where a [remote agent](#remote-agents)'s is. `yes` takes the version the card says; a number holds to one. The names of either version are understood. Everything else an `api` has
goes with it: `key`, `oauth`, `timeout`, `tries`, limits, approvals.

| `rpc` | Inputs | Type |
|---|---|---|
| `"SendMessage"` | `text: Text`; `task`, `context: Text`; `history: Int`; `accepts: List<Text>`; `metadata`; `refers: List<Text>`; `extensions: List<Text>`; `message_metadata`; any other goes beside the text as data, a file as a file | `RemoteTask`: as it stands at once. Any other type: what the agent hands over, waited for |
| `"SendStreamingMessage"` | the same | `RemoteTask`: once the task is over or asks something. `List<RemoteTask>`, `List<Json>`: each event till then |
| `"GetTask"` | `task`, `history` | `RemoteTask` |
| `"SubscribeToTask"` | `task` | the same as of `"SendStreamingMessage"` |
| `"ListTasks"` | `context`, `state: RemoteState`, `since: Text`, `most: Int`, `history` (not in 0.3) | `List<RemoteTask>`, the latest first |
| `"CancelTask"` | `task`, `metadata` | `RemoteTask`, or none |
| `"CreateTaskPushNotificationConfig"` | `task`, `url`, `token`, `id` | a record of `id`, `task`, `url` |
| `"GetTaskPushNotificationConfig"`, `"ListTaskPushNotificationConfigs"`, `"DeleteTaskPushNotificationConfig"` | `task`; `id` | the same record, a list of them, none |
| `"GetExtendedAgentCard"` | none | `Json`, or a record of the fields read |

`Json` as the type of a call gives what was answered, whole.

**`RemoteTask`**, a type of the engine: `id: Text` (empty of an answer that began no task), `context: Text?`, `state: RemoteState`, `text: Text`, `data: List<Json>`, `files: List<File>`.
**`RemoteState`**: `"submitted"`, `"working"`, `"completed"`, `"failed"`, `"canceled"`, `"input-required"`, `"rejected"`, `"auth-required"`, `"unknown"`.

- `refers` are other tasks the message is about (`referenceTaskIds`), `extensions` the addresses of the protocol's extensions it uses (sent in the header `A2A-Extensions` too), `message_metadata` what is said of
  the message, and `metadata` of the request. The protocol's names for an input are understood: `taskId`, `contextId`, `historyLength`, `acceptedOutputModes`, `referenceTaskIds`.
- `body params` gives the call its parameters whole: one input, a `Json`, a map or a record, by the protocol's names of either version. A `messageId`, a `role` and the address of `call_back` are added where they are missing.
- An event of a `List<Json>` is in the words of 1.0. One of a `List<RemoteTask>` holds what came with it alone. The list comes whole, at the end of the stream, with at most 10,000 of them.
- A tool that waits does so for the `timeout` of the `api` (60 seconds if it says none), and looks at the task every `poll: 10s` (unsaid, less and less often, from a quarter of a second to 5 seconds). One that gives a `RemoteTask` then gives it as it stands; one that gives a value fails, and the task it
  had begun is told to stop.
- The calls that look are asked again after a failure of the network. A message is sent once, unless the `api` says `tries`.
- An error of the protocol has a `failure_status` as one of HTTP has: 404 for a task that is not there, 409 for one that cannot be stopped any more, 501 for a call the agent does not have.
- `call_back` sends the address and the key of that [webhook](#webhook) with each message. The address is `LEASH_PUBLIC_URL`, or that of the server on this machine.

**Example.**

```leash
api desk {
  url: DESK_URL
  a2a: yes
  tool ask_desk(text: Text, context: Text? = none) -> RemoteTask rpc "SendMessage" "Gives the desk a task."
  tool look(task: Text) -> RemoteTask rpc "GetTask" "How a task stands."
}

main(text: Text = "A price for 40 cups") {
  call ask_desk(text: text) -> begun: RemoteTask
  call look(task: begun.id) -> now: RemoteTask
  return "{now.state}: {now.text}"
}
```

[SPEC §3, An agent as a service](https://github.com/nooticr/leash/blob/main/SPEC.md#an-agent-as-a-service-a2a)

### db

```leash,fragment
db <name> {
  url: "sqlite:<file>" | <VARIABLE> [per tenant]
  [kind: <postgres | mysql | sqlite>]
  [timeout: <duration>]
  [tenant: none]
  [metadata: { <key>: <value> }]
  tool <name>(<input>: <type>, ...) -> <type> [once [by <input>] | acts] sql "<statement>" "<description>"
}
```

**Meaning.** Each tool is one statement on a database of Postgres, MySQL (MariaDB) or SQLite. An input `{name}` is sent beside the
statement, never pasted into it. `{tenant}` is the client the run is for.

- **It reads**, unless the tool says `once` or `acts`: then it begins with `insert`, `update` or `delete`, and an `update` or a `delete` has a `where`. No tool changes tables or rights.
- **The type:** `List<T>` for all the rows, `T` for one, `T?` for one or none; a record by the names of the columns, or a value where there is one column. A change with no `returning` gives an `Int`: how many rows it changed.
- **`once`**: the change and the word that it was made are kept together, in the table `leash_once` of that database. Played again after a crash, it gives the first answer.
- **`tenant: none`**: the data belongs to no client. Without it, a statement of a database that clients share names `{tenant}`.
- A list, a map, a record or a `Json` goes in as its JSON. More than 1,000 rows is a failure.

**Example.**

```leash
type Account { id: Int, name: Text }

db books {
  url: BOOKS_DB
  kind: postgres
  tool accounts() -> List<Account> sql "select id, name from accounts where workspace_id = {tenant} limit 100" "The accounts there are"
  tool add(name: Text) -> Account once sql "insert into accounts (workspace_id, name) values ({tenant}, {name}) returning id, name" "Opens an account"
}

main(name: Text = "Ana") -> Int {
  call add(name: name) -> a: Account
  return a.id
}
```

[SPEC §3, A database](https://github.com/nooticr/leash/blob/main/SPEC.md#a-database-db)

### require

```leash,fragment
tool <name>(<input>: <type>, ...) ... "<description>"
  require <condition over the inputs> else "<words>"
```

**Meaning.** A condition on a tool's arguments, checked before every call to
it (an agent's, a `call` step's, a `check`'s). A call that does not meet it
is not made and not put to a person; the agent is told the words. The
condition reads the tool's inputs only. `else "…"` is required. A `call`
whose values are all written out and that cannot meet it is refused by the
compiler.

**Example.**

```leash
api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool refund(order: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order."
  require cents > 0 && cents <= 20000    else "a refund is at most 200.00"
  require order.starts_with("A-")         else "an order number begins with A-"
}

main {
  call refund(order: "A-17", cents: 1500) -> receipt: Text
  return receipt
}
```

[SPEC §3, What the program says of a tool](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-program-says-of-a-tool)

### fails

```leash,fragment
tool <name>(...) ... "<description>"
  fails <HTTP status> as <kind | ok>
  fails "<words>" as <kind | ok>
```

**Meaning.** How a tool's failure is classed, where the engine's own reading
is not right for that tool. A status, or words found anywhere in what the
tool said (case ignored), then `as` one of the [failure kinds](#failure-kinds)
or `as ok`. `as ok` makes what the service said the tool's answer. The first
`fails` that matches wins over the engine's reading. A tool `-> HttpReply` answers with the `status`,
`body`, `type`, `location` and `headers` of the reply (a `Map<Text, Text>?`, names in small letters, no cookies), and a `4xx` and a
redirect are then an answer. An answer whose bytes are no text is in `file` (a `File?`), and `body` is empty. A `head` is always `-> HttpReply`.

**Example.**

```leash
api notes {
  url: "https://api.notes.example"
  key: NOTES_TOKEN
  tool add_note(id: Int, text: Text) -> Text once post "/notes/{id}" "Add a note."
  fails 409 as ok                  // the note was already there: that is the answer
  fails "plan limit" as quota
  fails 423 as transient
}

main {
  call add_note(id: 7, text: "Called today") -> receipt: Text
  return receipt
}
```

[SPEC §7, Failure kinds](https://github.com/nooticr/leash/blob/main/SPEC.md#failure-kinds-on-fail-by-kind)

### once

```leash,fragment
tool <name>(<input>: <type>, ...) -> <type> once [by <input>] ... "<description>"
tools <name> { use: [...]  once: [<tool> [by <input>], ...] }
policy { retries idempotent only }
```

**Meaning.** A tool that does a thing. In one attempt of a task, the call it
has just answered is not made again with the same arguments; in a later
attempt (an `on fail` retry, a person's `retry`, an attempt played again
after a crash), a call an earlier attempt made with the same arguments and
was answered by is not sent again: the agent is given its answer
(`once.found`). With `by <input>`, the value of that input names the thing
done, and the call is made once for each value **whichever run asks**: what
was done is kept on the board with the run, the key, the answer and a
version (`once.claimed` as it is sent, `once.found` when it is given back),
shown by `leash once <program>` and `GET /once`, forgotten by `leash once
<program> clear <tool> [value]` and `DELETE /once/{tool}[/{value}]`. A call
that failed is sent again under its first key. `leash check` warns of each
task that can be tried again and is offered a tool that acts and is not
`once`; `retries idempotent only` refuses it, and a tool nothing describes.

**Example.**

```leash
use roles { owner }

api shop {
  url: SHOP_URL
  tool refund(order: Text, cents: Int) -> Text once by order post "/orders/{order}/refund" "Refund an order, in cents."
}

workflow refund_order(order: Text, cents: Int) -> Text {
  call refund(order: order, cents: cents) -> done: Text
  return done
}
```

### untrusted, acts and reads

```leash,fragment
type <Name> { <field>: Text untrusted, ... }
workflow <name>(<input>: Text untrusted) -> <type> { ... }
tool <name>(...) -> Text untrusted "<description>"
tool <name>(...) -> Text acts "<description>"
tools <name> { use: [...]  reads: [<tool>, ...]  untrusted: [<tool>, ...] }
<value>.vouch("<why it is safe>")
reads: [<session or memory>(<key>).vouch("<why it is safe>")]
```

**Meaning.** Text that someone outside wrote (a mail, a page) is marked
`untrusted` where it comes in. The compiler follows it through `let`, `fn`,
task results, loops and `run`, and refuses two things:

- a `call` of a tool that acts, given a value the text reached;
- a task that reads untrusted text and is offered a tool that acts.

A value is clean again when it can only be one the program wrote (a `Bool`,
a choice type, an `Approval`), when it is picked among the program's own
values (an `if` or `match` branch, `.filter` of the program's list), or when
`.vouch("why")` says so in words. In `reads:`, it lets what was said in a session be read
beside tools that act: who writes there may have them used. A policy `approve` for the tool
also lets the value through, since a person sees each call. In a program that marks
something untrusted, a tool with no contract is taken to act and to answer
untrusted text, unless its `tools` set has `reads:`: then it acts unless
`reads:` names it, and answers untrusted text if `untrusted:` names it. The
lists say what the tool does, not what it takes: its description and
arguments are still the server's.

**Example.**

```leash
use roles { owner }

agent reader { provider: local  model: hub::text::qwen_0_5b }

type Mail { id: Text, from: Text, body: Text untrusted }
type Wish = "refund" | "question"

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool reply(to: Text, text: Text) -> Text once post "/replies" "Send a reply."
}

main(mail: Mail = Mail { id: "m1", from: "ana@nord.example", body: "Refund me" }) {
  agent: reader
  wish: Wish = task sort {                  // reads the mail, has no tool
    goal: "Is this a refund request or a question? {mail.body}"
    unchecked: ok
  }
  let text = if wish == "refund" { "We will refund you." } else { "We will answer soon." }
  call reply(to: mail.from, text: text) -> sent: Text     // only the program's words
  return sent
}
```

[SPEC §3, Text from outside, and what acts](https://github.com/nooticr/leash/blob/main/SPEC.md#text-from-outside-and-what-acts)

### egress

```leash,fragment
policy {
  egress allow [<host>, "*.<domain>", "https://<host>/<path>/", "http://<host>", ...]
  egress deny private
}
policy for <agent> { egress allow [<host>, ...] }
```

**Meaning.** Where the engine may send the requests it makes for the program:
the `url` of a set of tools or handlers, the `url` of an agent, and every
argument a tool's contract types `Url`. A host is a name (`api.crm.example`),
or `"*.shop.example"` for every name below one (not the name itself), or a part
of a service, `"https://api.crm.example/orders/"`: what is below that address,
with its scheme and port, by no other way of writing it and by no redirect. A host
must be on every list that holds for the call: an agent's list narrows the
program's. `egress deny private` refuses loopback, link-local
(`169.254.169.254`), RFC 1918 and the like, however the address is written,
and is checked again on the address a name resolves to, which the call then
connects to (it is pinned for the call). The compiler reads the addresses the
program writes; the engine holds the rest as it makes each call. A refusal is
`tool.denied` with the reason `egress`, and fails the task as a shut gate does.
`leash doctor` lists each host and what the policy says of it. A model
provider's own default address is not one the program wrote and is not held to
the list; an agent that names a `url` is.

**Example.**

```leash
use roles { owner }

agent desk { provider: http  url: "https://agents.shop.example/turn" }

api web {
  url: "https://help.shop.example"
  tool read_page(url: Url) -> Text untrusted get "/page" "Read a page of the help centre."
}

policy {
  egress allow [agents.shop.example, "*.shop.example"]
  egress deny private
}

policy for desk { egress allow [agents.shop.example, help.shop.example] }

main(page: Url = "https://help.shop.example/returns") {
  agent: desk
  summary: Text = task read {
    goal:  "Summarise {page} in one sentence"
    tools: [read_page]
    ensure summary.words >= 3
    ensure summary.words <= 60
  }
  return summary
}

test "a page of the help centre is read" {
  run main() as owner
  task read calls read_page(url: "https://help.shop.example/returns") returns "Items may be returned within 30 days."
  tool read_page returns "Returns: 30 days."
  expect done
}

test "an address of the machine's own network is refused" {
  run main() as owner
  task read calls read_page(url: "http://169.254.169.254/latest/meta-data") returns "x"
  expect failed
  expect event tool.denied in read
}
```

[SPEC §3, Where the engine may go](https://github.com/nooticr/leash/blob/main/SPEC.md#where-the-engine-may-go-egress)

### pii, secret and spotlight

```leash,fragment
type Customer { email: Text pii(email), iban: Text pii(iban), memo: Text untrusted spotlight delimit }
workflow <name>(<input>: Text pii) -> <type> { ... }
workflow <name>(<input>: Text untrusted spotlight datamark) -> <type> { ... }
tool <name>(...) -> <type> pii "<description>"
tool <name>(...) -> Text untrusted spotlight datamark "<description>"
agent <name> { ... spotlight: delimit }
```

**Meaning.** Written after a type, as `untrusted` is. `pii` (all kinds) or
`pii(email, phone, card, iban, ssn)` says a field, an input or a tool's answer
holds personal data; `secret` says it holds a secret. The compiler follows
them through the program like untrusted text: a `call` that gives a tool data
a `deny ... to tool` line shuts out of it, and a task that reads such data and
is offered the tool, are refused (see [Data in flight](#data-in-flight)). A
value that can only be one of the program's words carries nothing, and
`.vouch("why")` clears one.

`spotlight datamark` and `spotlight delimit` come after `untrusted`: the text
that came from outside is marked in what the model reads, by a mark the run
chose (its words joined by `¦`, or the text between two `<<untrusted-ab12cd34>>`
lines) and the model is told what the mark is for. It lowers the chance that
an injection works and guarantees nothing: the rules of
[untrusted, acts and reads](#untrusted-acts-and-reads) still hold. `spotlight:
delimit` on an agent is the mode for every untrusted text it reads that says
nothing itself. The run writes `spotlight.applied`.

**A task that can leak** is refused: one that reads private data and
untrusted text and is offered a tool that reaches the network (a set of tools
with an address), unless the policy has a person approve each call of the
tool. Hand the task one field of a record (`let to = c.email`) rather than the
record: a task is handed every value its goal and its checks name.

**Example.**

```leash
use roles { owner }

agent writer { provider: http  url: "http://agent.invalid"  spotlight: datamark }

type Ticket {
  id:    Text
  email: Text pii(email)
  body:  Text untrusted spotlight delimit
}

api crm {
  url: "https://api.crm.example/v2"
  tool find(id: Text) -> Ticket reads get "/tickets/{id}" "Find a ticket."
  tool note(id: Text, text: Text) -> Text once post "/tickets/{id}/notes" "Add a note."
}

policy {
  approve tool_call crm.note by owner    // the task below reads private and untrusted text
}

main(id: Text = "t1") {
  agent: writer
  call find(id: id) -> t: Ticket
  let to = t.email
  said: Text = task write {
    goal:     "Write a short note for {to} that answers: {t.body}"
    tools:    [note]
    requires: [note]
    ensure said.contains(to)
    ensure said.words >= 4
  }
  return said
}
```

[SPEC §3, Marking what came from outside](https://github.com/nooticr/leash/blob/main/SPEC.md#marking-what-came-from-outside-spotlight-and-quarantined), [A task that can leak](https://github.com/nooticr/leash/blob/main/SPEC.md#a-task-that-can-leak)

### use tools

```leash,fragment
use tools { <tool>, ... }
```

**Meaning.** The engine's own tools, with no server behind them. The policy
speaks of them as `leash.<tool>`.

| Tool | Takes | Answers |
|---|---|---|
| `calc` | `expression: Text` | `Text`: an exact result, a date or a day's name |
| `sum` | `numbers: List<Int>` | `Int` |
| `word_count`, `char_count` | `text: Text` | `Int` |
| `first_words` | `text: Text, words: Int` | `Text` |
| `contains` | `text: Text, part: Text` | `Bool` |
| `pass` | `run: Text`, `at: Text`; `minutes: Int` if wanted | `Text`: a key to look at one run for a few minutes ([A pass to one run](ch15-02-serving.md#a-pass-to-one-run)) |
| `count` | `name: Text`; `by: Int`, `labels: Map<Text, Text>`, `describe: Text` if wanted | how much was added: a counter of yours on the server's `/metrics` |
| `run_python`, `run_js` | `code: Text`; from the program alone, `args: List<Text>`, `stdin: Text`, `env: Map<Text, Text>`, `folder: Text` | `Text`: what the code printed, run in the sandbox; or a [`ProcessReply`](#programs-of-the-machine) |
| `run_shell` | `script: Text`; the same four | `Text`: what the bash script printed, then its error output; or a `ProcessReply` |
| `read_file` | `path`; `from_line`, `lines` if wanted | the file's text, or the lines asked for |
| `list_files`, `file_exists` | `path` | its names; `Bool` |
| `write_file` | `path`, `text` | what was written (never `*.leash`, `.env`, a journal) |
| `find_files` | `pattern` | the paths that match a glob (`src/**/*.rs`, `*.{md,txt}`) |
| `grep` | `text`, `path`; `regex`, `ignore_case`, `files`, `context` if wanted | `path:line: text` for each line that holds the text |
| `read_lines` | `path`; `from_line`, `lines` if wanted | the lines, each after its number |
| `edit_file` | `path`, `old_text`, `new_text`; `all` if wanted | what was replaced; refused unless `old_text` is there once (or `all`) |
| `append_file` | `path`, `text` | what was added |
| `make_dir`, `delete_file` | `path` | what was made; what was deleted (a file, or an empty folder) |
| `move_file` | `from`, `to` | what was moved (nothing is replaced) |
| `diff_files`, `diff_text` | `a`, `b`; `old`, `new` | a unified diff, `""` when the same |
| `file_info` | `path` | size, lines, when it was changed |
| `fetch_page` | `url: Url` | the page as text (headings, lists, `text (url)` links, tables a row a line, code), untrusted |
| `web_search` | `query: Text` | the first results: title, address, a few words; untrusted |
| `download_file` | `url: Url`, `path` | what was written; it acts |
| `start_process` | `program`, `args` | the id of a process of a listed program (`p1`) |
| `process_output` | `id`, `since` (may be left out) | what it printed from `since` bytes on, and how it stands |
| `wait_process` | `id`, `seconds` | how it ended, or that it still runs |
| `stop_process` | `id` | that it was stopped, and the end of its output |
| `which` | `program` | where the program is, or that it is not there |
| `machine_info` | nothing | the system, processors, memory, the code that can run |
| `new_task` | `goal`, `tools`, `checks`, `agent`, `name` | the answer of a task the agent describes ([made](#tasks-and-workflows-an-agent-makes)) |
| `new_workflow` | `source`, `args` | the result of a workflow the agent writes, compiled first ([made](#tasks-and-workflows-an-agent-makes)) |

Every model task is offered `calc` whether or not it is listed (except small
local models and remote agents). Paths stay inside the program's directory. The
tools for files and for code also take `folder: Text`, given by the program alone
(`tools: [edit_file(folder: "work/{id}")]`): paths begin there and do not leave it.
The web's tools reach this machine or its network only at a host an `egress
allow` names exactly, and answer in a test only as the test says.
In a task's checks, `worked_out` holds what its tools answered.

**Example.**

```leash
use tools { calc, read_file, word_count }

type Order { quantity: Int, unit_cents: Int }

main(order: Order = Order { quantity: 3, unit_cents: 250 }) {
  call calc(expression: "{order.quantity} * {order.unit_cents}") -> total: Text
  call word_count(text: "one two three") -> n: Int
  return "{total} {n}"
}
```

[SPEC §3, The engine's own tools](https://github.com/nooticr/leash/blob/main/SPEC.md#the-engines-own-tools)

### sandbox

```leash,fragment
sandbox { [root: "<folder>"]  [timeout: <duration>]  [memory: <N> MB|GB]  [file: <N> MB|GB]
          [network: [<"host">, ...] [untrusted] | none] }
```

**Meaning.** Where the code a model writes (`run_python`, `run_shell`,
`run_js`) runs, and for how long. Without it, the code runs in a folder of
its own, removed afterwards, for 15 seconds. With `root`, it starts in that
folder of the program's directory and may read and write it and nothing
else of the program's (Landlock, Linux 5.13 and later; refused without);
the three tools then act. `timeout` is from 1s to 10m; `memory` (2 GB if
unset) and `file` (16 MB) are what the code may take and what one file it
writes may weigh. `run_shell(folder: "work/{me}")` keeps it to one folder
inside `root`: the program gives it, never the agent. A `.git` at the top
of the folder is read and not written. The code has no network, or
with `network` speaks to those hosts and no other: `"pypi.org"`,
`"*.npmjs.org"`, `"git.internal:8443"` (ports 80 and 443 where none is
said), each held to the policy's `egress`; the three tools then act, and
with `untrusted` what they answer is untrusted text. In every case it has
none of the engine's environment, and limits on memory, processor time,
files and processes; on a machine that cannot cut it off from the network
the call is refused. A test runs no code on the program's files, where it
says what the tool answers, and reaches no host.

**Example.**

```leash
use roles { owner }
use tools { run_shell }
sandbox { root: "work"  timeout: 60s }

main() {
  call run_shell(script: "ls | wc -l") -> files: Text
  return files
}

test "the files are counted" {
  run main()
  tool run_shell returns "3"
  expect result == "3"
}
```

[SPEC §3, Code the model writes](https://github.com/nooticr/leash/blob/main/SPEC.md#code-the-model-writes-run_python-run_shell-run_js)

### moderation and injection_scan

```leash,fragment
use tools { moderate, injection_scan }

moderation     { url: <address | VARIABLE>  key: <VARIABLE>  [protocol: openai | json]  [model: "<id>"] }
moderation     { tool: <declared tool> }
injection_scan { url: …  key: …  [protocol: json] }  |  { tool: <declared tool> }
```

**Meaning.** The engine's tools `moderate` and `injection_scan` take `text:
Text` and answer `ok`, or `flagged: <what was found>`. Used as a check
(`ensure check moderate(text: out) == "ok"`), in a `call` before a model reads
an input, or in a task's `tools:`. Where the answer comes from is the program's:
an address (the OpenAI moderation protocol by default for `moderation`, the
plain `{"flagged": …}` form by default for `injection_scan`) or a tool the
program declares. The call and its verdict are journaled; a run played again
calls nothing. In a test they answer as the test says (`tool moderate returns
"ok"`).

**Example.**

```leash
use tools { moderate, injection_scan }

moderation { url: MODERATION_URL  key: MODERATION_KEY  model: "omni-moderation-latest" }

api guard {
  url: GUARD_URL
  tool scan(text: Text) -> Text  reads  post "/scan"  "Scan a text for instructions meant for a model."
}
injection_scan { tool: scan }

rules screened {
  ensure check moderate(text: out) == "ok"   else "the reply passes moderation"
}

agent desk { provider: local  model: hub::text::qwen3_1_7b  rules: [screened] }

main(ticket: Text = "Where is my parcel?") {
  agent: desk
  call injection_scan(text: ticket) -> verdict: Text
  if verdict != "ok" { fail "the ticket gives orders to a model: {verdict}" }
  return task "A short reply to: {ticket}"
}

test "a clean ticket is answered" {
  run main()
  tool injection_scan returns "ok"
  tool moderate returns "ok"
  task answer returns "Your parcel is on its way and should reach you within the week."
  expect done
}
```

[SPEC §3, The engine's screens](https://github.com/nooticr/leash/blob/main/SPEC.md#the-engines-screens-moderate-and-injection_scan)

### web_search

```leash,fragment
use tools { fetch_page, web_search, download_file }

web_search { url: <address | VARIABLE>  [key: <VARIABLE>]  protocol: brave | searxng | tavily  [timeout: <duration>]  [allow: [<site>]]  [deny: [<site>]] }
web_search { tool: <set.tool> }
web_search { protocol: anthropic  [most: <searches a turn>]  [allow: [<site>]]  [deny: [<site>]] }
```

**Meaning.** `url:` is the whole address that is asked, its path included: `https://api.search.brave.com/res/v1/web/search`,
`https://searx.example/search`, `https://api.tavily.com/search`. The engine's `web_search` tool takes `query: Text` and answers
the first results as text: for each, its title, its address and a few words
of it. It asks the service this block names, in the protocol it names, or
the tool it names (one that takes `query: Text` and answers a `Text`, such as
a search server imported with `leash tools add`); no service is built into
the language. `fetch_page` reads a page as text and
`download_file` keeps what an address holds in a file of the program's
directory. The addresses they are given obey `egress`, and never reach this
machine or its network unless an `egress allow` names that host. What
`fetch_page` and `web_search` answer is untrusted; `download_file` acts. In
a test they answer as the test says (`tool fetch_page returns "..."`).

`allow` keeps the results to these sites and what is under them, `deny`
leaves these out; a block has one of the two. A site is its name alone
(`docs.python.org`).

With `protocol: anthropic` a Claude model searches by itself while it
answers, with the agent's own key: there is no other account to open.
`most` is how many searches one turn may make (5 unsaid). Each search is in
the journal as a call marked `by: model`, in the cost of its turn ($10 per
thousand, or what the agent's `price { … searches: "10.00" }` says), and in
what `requires: [web_search]` looks for. The engine hears of such a search
once it is made, so the compiler refuses what would have to hold before: an
approval, a gate or a limit on `leash.web_search`, a step `call web_search`,
and an agent of another provider.

**Example.**

```leash
use roles { owner }
use tools { fetch_page, web_search }

web_search { url: SEARCH_URL  protocol: searxng }

agent reader { provider: local  model: hub::text::qwen3_1_7b }

main(question: Text = "When was the Eiffel Tower finished?") {
  agent: reader
  return task "Answer from the web, naming the page: {question}" {
    tools: [web_search, fetch_page]
    ensure answer.contains("https://") else "the answer names the page it comes from"
  }
}

test "the answer names its page" {
  run main()
  tool web_search returns "1. Eiffel Tower\n   https://en.wikipedia.org/wiki/Eiffel_Tower"
  tool fetch_page returns "# Eiffel Tower\nThe tower was finished in March 1889."
  task answer returns "In March 1889 (https://en.wikipedia.org/wiki/Eiffel_Tower)."
  expect done
}
```

[SPEC §3, The web](https://github.com/nooticr/leash/blob/main/SPEC.md#the-web-fetch_page-web_search-and-download_file)

### Programs of the machine

```leash,fragment
tools <name> { allow: [<program> [as <name>], ...]  [root: "<folder>"]  [paths: any]  [env: [<VARIABLE>, ...] | { <NAME>: "<text>" | <VARIABLE>, ... }]
               [reads: [<program>, ...] | all]  [untrusted: [<program>, ...] | all]  [timeout: <duration>] }
call <program>(args: [<text>, ...]  [, stdin: <text>]  [, env: <Map<Text, Text>>]) -> <name>: Text | ProcessReply
```

**Meaning.** Each program listed is a tool that takes `args: List<Text>` and
answers what it printed. `redis-cli` is called as `redis_cli`; `"clang++" as clang` gives a program a name of yours. It is started directly, never through a shell, in
`root` (a folder inside the program's directory). Paths outside it, `..` and
links are refused (`v1..v2`, two names, is not a path). Only `PATH`, `HOME`, `LANG`, `TERM` and `TMPDIR` of the
environment are passed (on Windows, those that every program needs there too: `SYSTEMROOT`, `TEMP`, `APPDATA`…), and the variables `env` names. `paths: any` lets arguments name places outside `root`. A program that ends with an
error fails the call; one that ends with 1 and prints nothing does too, but for those that look for something (`grep`, `rg`, `diff`…), for which
that is the answer "none". Read as a `ProcessReply { code: Int, output: Text, errors: Text }`, a type every program has, however it ended is an answer. `stdin` and
`env` are given by the program, in a `call` or in a task's `tools: [jq(stdin: doc)]`, and never by an agent.
A program acts unless the set `reads` it, and what it prints is as untrusted as what it was given. A set with `allow` has no `url`, `use` or `tool`.
This keeps mistakes inside the directory; it is not a sandbox.
`start_process` runs a listed program that keeps running (a dev server);
`process_output`, `wait_process` and `stop_process` follow it, and every
process still running is stopped when the run ends.

**Example.**

```leash
tools cli { allow: [git] root: "." timeout: 20s }

main {
  call git(args: ["log", "--oneline", "-5"]) -> log: Text
  return log
}
```

[SPEC §3, The machine the engine runs on](https://github.com/nooticr/leash/blob/main/SPEC.md#the-machine-the-engine-runs-on)

### Programs in a container

```leash,fragment
tools <name> { image: "<image>" | <VARIABLE>  [allow: [<program> | "<whole path>" as <name>, ...]]  [root: "<folder>"]
               [volumes: { "<folder>": "/<path>" [read only], ... }]  [env: ...]  [network: none | any | "<network>"]
               [ports: { <port here>: <port there>, ... }]  [pull: missing | always | never]
               [container: per call | per run]  [cleanup: always | never | after <duration>]  [memory: <size>]
               [options: ["<option>", ...]]  [reads: ...]  [untrusted: ...]  [timeout: <duration>] }
call <program>(args: [<text>, ...]  [, stdin: <text>]  [, env: <Map<Text, Text>>]  [, name: <text>]) -> <name>: Text | ProcessReply
```

**Meaning.** The programs run in a container of the image, by `docker`, `podman` or `nerdctl` (or what `LEASH_CONTAINERS` names), and are called like programs of the
machine. Without `allow`, the set is one tool of its own name: the program the image begins. `root` is seen at `/work`, where they start; `volumes` are other folders of the program's
directory. Nobody is reached unless `network` says so, and `ports` are opened on `127.0.0.1` only. A container is made for each call and removed after it; `per run` keeps one for the run, stopped while
the run waits. A program past its `timeout` is stopped with its container. A run that is taken up after its engine died waits for the container it left. A set with no network, no folder to write in, no
`ports` and no `options`, and a container per call, only reads; any other acts. In a test no container is started.

**Example.**

```leash
tools pandoc { image: "pandoc/core:3.5"  timeout: 30s }

main(page: Text) {
  call pandoc(args: ["-f", "markdown", "-t", "html"], stdin: page) -> html: Text
  return html
}
```

[SPEC §3, The machine the engine runs on](https://github.com/nooticr/leash/blob/main/SPEC.md#the-machine-the-engine-runs-on)

### An MCP server started on this machine

```leash,fragment
tools <name> { command: "<program>"  [args: ["<arg>", ...]]  [env: [<VARIABLE>, ...] | { <NAME>: "<text>" | <VARIABLE>, ... }]  [root: "<folder>"]  use: [<tool>, ...]  [timeout: <duration>] }
```

**Meaning.** The engine starts the program (found on the `PATH`, never a
path, never through a shell) at the first call of a run, in `root`, and
speaks MCP to it over its standard input and output. One process serves the
whole run and is stopped at its end. It gets `PATH`, `HOME`, `LANG`, `TERM`,
`TMPDIR`, how the machine reaches the network (its proxy and the certificates it
trusts) and the variables of `env`, nothing else: `env: [GH_TOKEN]` by their
own names, `env: { TOKEN: SHOP_TOKEN, PLACE: "attic" }` by the names the
program wants. `client` and `protocol` are as for any MCP server. Its tools are those
of any MCP server: `use`, contracts, `reads`, `untrusted`, `once` and
`tools.lock`. Pin the package's version in `args`. A set has a `url` or a
`command`, not both.

**Example.**

```leash
tools git {
  command: "uvx"
  args: ["mcp-server-git==2025.9.25", "--repository", "."]
  use: [git_status]
  timeout: 30s
}

main {
  call git_status(repo_path: ".") -> status: Text
  return status
}
```

[SPEC §3, Tools and the application's code](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)

### handlers

```leash,fragment
handlers <name> { url: "<address>" | <VARIABLE>  use: [<handler>, ...] }
```

**Meaning.** The application's own code, reached by a POST for each `call`
from a hook (`on error { call alert_ops }`). The POST carries the hook, the
step, the status, the reason, the output and the visible values. The call is
written to the journal first, so it leaves at most once per run. A handler
that fails is an event (`handler.failed`), said at the end of the run.

**Example.**

```leash
use roles { owner }

handlers app {
  url: "https://my-app.example/hooks"
  use: [alert_ops, archive_run]
}

main {
  on error    { notify owner "Failed"  call alert_ops }
  on finalize { call archive_run }
  say "working"
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)

## Workflows

### workflow

```leash,fragment
workflow <name>(<input>: <type> [untrusted] [= <default>], ...) -> <type> {
  <settings and hooks>
  <steps>
  return <value>
}
```

**Meaning.** A workflow is a container of steps with a typed result. Its plan
is fixed before anything runs, and the engine walks it in the order of the
text. It ends `done` (it returned a value and every `ensure` held), `failed`,
`cancelled`, or stays `waiting` for a person, a time or a signal. A workflow
runs itself, directly or not, only where it says how deep it may go
([`depth: 4`](ch04-03-calling.md#a-workflow-that-runs-itself-depth)). The compiler refuses a step after
`return`, a name read before it is given, and a workflow that does not
produce its result. With no `->`, a workflow is refused (only `main` may
leave it out).

**Example.**

```leash
workflow total(prices: List<Int> = [120, 80], discount: Int = 0) -> Int {
  let sum = prices.sum
  ensure sum >= discount
  return sum - discount
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### main

```leash,fragment
main { <steps> }
main(<input>: <type> [= <default>], ...) { <steps> }
main(<input>: <type>, ...) -> <type> { <steps> }
```

**Meaning.** `main` is `workflow main`, the one `leash run` plays when no
workflow is named. (A program with no `main` and one workflow plays that; with several, it asks which.) Without `->` it hands back a `Text` (an empty one when it
has no `return`). Inputs come from the command line as `name=value`, read as
the type the input declares; `name=@file` gives a file's text.

**Example.**

```leash
main(name: Text = "world", times: Int = 2) {
  say "Hello, {name}!"
  return "said {times} times"
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### Workflow settings

```leash,fragment
label: "<name shown to people>"
agent: <agent>
agents: [<agent>, ...]
system: "<system text>"
conversation: <session>[(<key>)][.vouch("<why>")]
autonomy: <auto | notify | ask>
budget { credits: <number>  time: <duration>  cost: <amount> }
access { run: [<role>, ...]  watch: [<role>, ...]  decide: [<role>, ...] }
person: <role>(<person>, ...)
schedule ...
expose ...
route ...
notes { ... }
on signal ... / on ready ... / on change ... / when ...
```

**Meaning.** Settings and hooks may stand anywhere among the steps, and
usually come first.

| Setting | Meaning |
|---|---|
| `label:` | the name shown to people; fixed text, no `{…}` |
| `agent:`, `agents:` | the agents of this workflow and those inside it |
| `system:` | added to the system prompt of every task inside |
| `conversation: talk`, `talk(ticket)` | all its steps are of one conversation of this [session](#session), the run's own or the one with this key: each task is told what was said before it, and what it was asked and answered is added. `conversation: none` on a task or an `ask` keeps it out. `conversation` is the key ([One conversation for a whole workflow](ch12-01-memory.md#one-conversation-for-a-whole-workflow)) |
| `autonomy:` | see [autonomy](#autonomy) |
| `budget { credits: N  time: D  cost: 0.50 USD }` | model turns (credits), time spent in turns and calls, and what the models cost, for this workflow and those it runs; not time spent waiting (see [try](#try) `within`). `cost` may be a `Money` worked out from the inputs; every agent asked needs a `price` in its currency |
| `access { … }` | see [access](#access) |
| `person: clerk(handler)` | every question to a `clerk` in it, and in the workflows it plays with `run`, is for this person, unless the question names somebody ([Who the people are](ch11-08-people.md#who-the-people-are)) |
| `schedule`, `expose`, `route`, `notes`, `on signal`, `on ready`, `on change`, `when` | see their own entries |

A task's system prompt is its agent's, then each workflow's around it
(outermost first), then its own.

**Example.**

```leash
use roles { owner, member }

agent writer { provider: local  model: hub::text::qwen_0_5b }

workflow digest(topic: Text = "the week") -> Text {
  label:    "Weekly digest"
  agent:    writer
  system:   "You write for busy readers."
  autonomy: notify
  budget { credits: 20  time: 10m }
  access { run: [owner]  watch: [owner, member]  decide: [owner] }
  on fail { retry 1  notify owner "No digest"  abort }
  return task "Five lines on {topic}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task), [SPEC §8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)

### Nested workflow

```leash,fragment
workflow <name>(<input>: <type> = <value>, ...) -> <output>: <type> {
  ...
}
```

**Meaning.** A workflow written inside another is a step, played where it
stands. Nobody hands it anything, so every input says its value there, read
from what its parent can read. Its result is bound to `<output>` for the
steps after it. Its names are its own: the workflow around does not see
inside. It may narrow its parent's access and autonomy, never widen them.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(draft: Text = "A long first draft of the note.") {
  agent: writer
  workflow polish(text: Text = draft, limit: Int = 80) -> out: Text {
    after workflow { notify owner "Polished to {limit} words" }
    out: Text = task tidy {
      goal: "Bring this under {limit} words: {text}"
      ensure out.words <= limit
    }
    ensure out.exists
  }
  return out
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### Task at the top of a file

```leash,fragment
task <name>(<input>: <type>, ...) -> <result>: <type> {
  goal: "..."
  ensure ...
}
```

**Meaning.** A task written once and played by name from any workflow with
`run <name>(...) -> <result>`. Its agent is the one of the workflow that runs
it, unless it says `by:`; its failure policy is its own `on fail`, else its
agent's, else that workflow's. Without an agent and a policy of its own, it
cannot be the first workflow of a run.

**Example.**

```leash
use roles { owner }

agent here { provider: local  model: hub::text::qwen_0_5b }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}"
  ensure note.contains(name)
}

main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: here
  on fail { retry 2  notify owner "No note for {name}"  abort }
  run welcome(name, company) -> note
  ensure note.exists
  return note
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### A workflow offered as a tool

```leash,fragment
/// What it does, in words the agent reads.
workflow <name>(<input>: <type>, ...) -> <type> { ... }

task <task> { tools: [<path::of::name>, <name>(<input>: <value>), ...] ... }
```

**Meaning.** A workflow named in a task's `tools:` is offered to its agent as
a tool of its name (`make_banner`), described by its `///` lines (or its `label:`) and one sentence saying that
calling it starts a workflow of the program, which may take a while and may
wait for a person's approval (left out of one that is done at once and asks nobody anything), with
its inputs as arguments (one with a default may be left out; one that holds
an `Agent` is not an argument and needs a default) and its result as the
answer; an input the program gives (`make_banner(theme: collection)`) is not
among them. A call plays it inside the run as `run` does, as the run's role; its
failure is a tool error the agent reads. The policy names it
`workflow.<name>`. It acts unless every tool it reaches only reads and it
begins no run and says no signal. A call that ended is read back, never begun
twice; a person asked inside it parks the task. Refused: a workflow offered
to a task it starts itself, a task of its own offered, two offered under one
name, an `access` narrower than who may start the task, `call` of it, and
`tool <name> returns` in a test. Journal: `workflow.called`,
`workflow.returned`, `workflow.waiting`; every line of a call, and inside
it, carries `call` (the workflow's path, the call's key, its place). Seen
as a span `workflow <name>` under the call in `leash trace`, under the task
in `leash status`, and across runs with `leash calls <program> --workflow
<name>` (or `GET /runs?called=<name>`).

**Example.**

```leash
use roles { owner }

agent producer { provider: local  model: hub::text::qwen_0_5b }

/// Draws one banner for a campaign, at the size given ("1200x628"), and
/// answers the path of the picture.
workflow make_banner(theme: Text, size: Text = "1200x628") -> Text {
  return "out/banner-{size}.png"
}

main(collection: Text = "autumn") -> Text {
  agent: producer
  plan: Text = task produce {
    goal:  "Prepare the launch of the {collection} collection: a banner, and one line to go with it."
    tools: [make_banner]
    ensure plan.contains(".png") else "names the banner it made"
    ensure plan.words <= 20      else "one line"
  }
  return plan
}

test "the producer draws a banner itself" {
  run main() as owner
  task produce calls make_banner(theme: "autumn") returns "Autumn, wrapped warm: out/banner-1200x628.png"
  expect done
  expect begun make_banner
}
```

[SPEC §4, A workflow offered as a tool](https://github.com/nooticr/leash/blob/main/SPEC.md#a-workflow-offered-as-a-tool)

### Tasks and workflows an agent makes

```leash,fragment
use tools { new_task, new_workflow }

task <task> {
  tools: [<tool>, ..., new_task, new_workflow]
  [delegates: [<agent>, ...]]
  [makes: <n>]
  ...
}
```

**Meaning.** `new_task(goal, tools, checks, agent, name)` has the agent hand
part of its work to a task it describes: the engine writes it out as one task
in a workflow (`ensure` for each check, on `result`), compiles it and plays it;
its answer is the tool's. `new_workflow(source, args)` has it write one
`workflow` in Leash: compiled as one more workflow of the program, then played
as a workflow offered as a tool is, inside the run, as the run's role, under a
place `made1` below the task. What is made uses only the calling task's tools,
the workflows it is offered, and its own agent or its `delegates`; it declares
nothing but the workflow, stays inside the run (no `spawn`, `start`, `emit`,
`schedule`, signal, `notes`, queue, `post`, `access`, `expose`, hooks but `on
fail`), and passes every check of the compiler. What is refused goes back to
the agent as the tool's error, with the compiler's words; it may send it again.
Two deep at most; `makes:` of them a task (10 by default); their turns, money
and time are the run's. The policy names them `leash.new_task` and
`leash.new_workflow`; an approval shows the source (`show`). Journal:
`task.made`, `workflow.made` (with the source), `made.refused`, then
`workflow.called` / `workflow.returned` with `made`. `leash adopt <program>
<RUN.jsonl> [--as NAME]` keeps one as `workflows/NAME.leash`. A test scripts
what is made by its tasks' names (`subtask` by default).

**Example.**

```leash
use roles { owner }
use tools { new_task, word_count }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(collection: Text = "autumn") -> Text {
  agent: writer
  plan: Text = task produce {
    goal:  "Prepare the launch of the {collection} collection: one line to go with it."
    tools: [word_count, new_task]
    makes: 2
    ensure plan.words <= 20 else "one line"
  }
  return plan
}

test "the producer has a tagline written" {
  run main() as owner
  task produce calls new_task(goal: "A tagline for autumn.", tools: ["word_count"], checks: ["result.words <= 6"]) returns "Autumn, wrapped warm."
  task subtask returns "Autumn, wrapped warm."
  expect done
  expect event task.made
}
```

[SPEC §4, Tasks and workflows an agent makes](https://github.com/nooticr/leash/blob/main/SPEC.md#tasks-and-workflows-an-agent-makes)

## Tasks

### task

```leash,fragment
task <name> -> <result>: <type> {
  goal: "<what to do, with {values}>"
  [<setting>: <value>]
  [require <condition> else ("<plain words>" | skip | wait timeout <duration>)] ...
  ensure <condition> [else "<plain words>"]
  ...
  [on fail { ... }]
}

<result>: <type> = task <name> { ... }
```

**Meaning.** A task is work done by an agent. The engine sends the model the
system prompt, the goal, the values the goal, the system text and the checks
name, every `ensure`, and the task's tools. The model hands in a result. The
engine checks its type, refuses an empty text or the task said back, then
checks each `ensure`. All pass: the task is `done`. Otherwise the attempt
failed: the next attempt is told every refusal, and the failure policy
applies. With no `on fail` anywhere above, a task is tried three times, then
the run fails and whoever started it is told.

A task written out needs at least one `ensure` that is not a `judge` alone
(or `unchecked: ok`, for a result of choices only). Both forms above are the
same task; the second names the result first.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  task draft -> note: Text {
    goal: "A two-sentence welcome note for {name}"
    ensure note.contains(name)   else "the note names the person"
    ensure note.words <= 40      else "at most forty words"
  }
  title: Text = task headline {
    goal: "A title of three to six words for this note: {note}"
    ensure title.words >= 3 && title.words <= 6
  }
  return "{title}\n\n{note}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### require (of a task)

```leash,fragment
require <condition> else "<words>"
require <condition> else skip
require <condition> else wait timeout <duration>
```

**Meaning.** In a task: what must hold before it begins, looked at by the engine, with no model. Where it does not,
the task fails in those words, with no attempt and no `retry`; or is left out, its result `none` (a `T?`);
or the run waits until it holds, as [wait until](#wait-until--timeout) does, and fails after that time. What it settles
(`order.wish.exists`) the goal and the checks of that task know.

**Example.**

```leash
agent writer { provider: anthropic  model: "claude-haiku-5-5" }

main(wish: Text? = none) {
  agent: writer
  task gift -> idea: Text? {
    require wish.exists  else skip
    goal: "A present for somebody who wishes for: {wish}"
    ensure idea.exists
  }
  return idea ?? "nothing asked for"
}

test "no wish, no model" {
  run main()
  expect event task.started 0 times
  expect result == "nothing asked for"
}
```

[What must hold before it](ch06-01-tasks.md#what-must-hold-before-it-require)

### Task settings

| Setting | Meaning |
|---|---|
| `goal: "…"` | what to do; `{name}` writes a value in; may be a value (`goal: brief(ticket)`) |
| `prompt: "…"` | in place of `goal:`: these words are sent as they are, with nothing of the engine's beside them, and for a `Text` what the model answers in words is the result ([Sent as it is written](ch06-01-tasks.md#sent-as-it-is-written-prompt)) |
| `label: "…"` | the name shown to people; fixed text |
| `by: <agent>` | the agent that does this task |
| `system: "…"` | added to the system prompt |
| `tools: [a, b]` | the tools the agent is offered; `[]` for none |
| `tools: [refund(customer: order.customer)]` | the program gives that input: the agent is not told of it, and the call that is checked, asked about and sent holds it ([Declaring tools](ch08-01-declaring.md#what-the-program-gives-itself-refundcustomer-ordercustomer)) |
| `tools: [refund when verified]` | the tool is offered only where the condition holds, read as each attempt begins; it may read `attempt` ([Under a condition](ch08-01-declaring.md#a-tool-under-a-condition-refund-when-verified)) |
| `without: [Handoff when hops >= 2]` | shapes of an enum, or choices, the agent may not hand in here, always or under a condition ([Leaving a shape out](ch07-02-enums.md#leaving-a-shape-out-without)) |
| `history: turns` | what was said before, sent as the messages they were: a list of records with `user` and `assistant` (a session's turns), or with `role` and `text`, oldest first; a record's `calls` are sent as the calls they were; two in a row of the same side are sent as one message, since a model takes them in turns ([What was said before](ch05-03-variants.md#what-was-said-before-history)) |
| `reads: [x, y]` | more values for the agent to read; `customer(c.id)` reads a [memory](#memory) or a [session](#session) for one subject; an `Image` (or a list of them) is shown to a model that can see, as the picture itself |
| `remembers: customer(c.id) { f, g: expr }` | what the task proposes to write to a [memory](#memory), kept once every `ensure` has passed |
| `knows: [policies top 4]` | passages of a [knowledge](#knowledge) source, found by the engine before the model is asked |
| `learns: copy_lessons last 3` | the agent is shown what was refused before (and why), from a [lessons](#lessons) store; what this task refuses is kept for the next run |
| `require <condition> else …` | what must hold before the task begins: see [require (of a task)](#require-of-a-task) |
| `requires: [t]` | tools the agent must have called, and been answered by, before it hands in |
| `answer: [calc]` | tools whose answer may be the result, if it passes every check |
| `questions: reply(order: o)` | the workflow that answers what a `remote` agent asks while it is at the task ([When the other agent asks back](ch05-02-providers.md#when-the-other-agent-asks-back)) |
| `conversation: work(quote).conversation` | the conversation with a `remote` agent the task goes on in; none begins one ([The same conversation](ch05-02-providers.md#the-same-conversation-and-an-answer-as-it-comes)) |
| `delegates: [writer]` | the agents a task its agent makes (`new_task`, `new_workflow`) may be given to, besides its own |
| `makes: 4` | how many tasks and workflows its agent may make, over all its attempts (10 when not said) |
| `handoffs: [billing, tech] up to 4` | whoever has the task may give it to one of these, who goes on in the same conversation; 8 times at most when it is not said. `[triage -> [billing, tech], tech -> billing]` says who may give it to whom ([Handing a task over](ch08-05-together.md#handing-a-task-over-handoffs)) |
| `speakers: [critic, writer] up to 10` | the task's agent leads a talk: it gives the floor to one of these, who answers in words, and hands in the result itself ([Agents that talk](ch08-05-together.md#agents-that-talk-speakers)) |
| `fix: <expression>` | applied by the engine to the result before it is checked (`fix: line.trim`); several in turn |
| `example: <value>` | one result of the right form, shown as form, not as the answer |
| `empty: ok` | an empty text is a result; without it one is refused, or `none` for a `Text?` |
| `unchecked: ok` | for a result that is one of a few texts, or true or false: taken as handed in, with no `ensure`. Beside an `ensure`, for a text it does not read: that text is free, is not listed at the end of the run, and passes `--unchecked fail` |
| `within: 2m` | how long one attempt may take, its turns and its tools together (1s to 1 day; `within: n * 1s` is worked out); past it, a `transient` failure |
| `quiet: 20s` | how long its model, or a tool it calls, may say nothing at all (1s to 1 day; `quiet: n * 1s` is worked out), in the place of what they say themselves; past it, a `transient` failure |
| `reuse: 30d` | its result is given again, to any run, for as long, when the task, its agent and all it reads are the same; the agent is not asked (`task.reused` on the journal). `reuse: 30d at most 200` keeps the last 200 results (1000 where nothing is said, 10000 at most). Refused with a tool that acts. `leash reuse <program>` lists and clears what is kept |
| `trace: no` | the task, its turns and its tool calls are left out of the run's [trace](ch15-02-serving.md#traces), whoever it is sent to; the journal has them |
| `autonomy: <auto \| notify \| ask>` | for this task only |
| `explore: N` and `pick: "…"` | see [explore and pick](#explore-and-pick) |
| `best of N by <agent> "…"` | see [best of](#best-of) |
| `ensure …` | see [ensure](#ensure) |
| `should <condition> [else "…"]` | asked for once more when it does not hold, then taken as it is: see [should](#should) |
| `on fail { … }` | see [on fail](#on-fail) |

**Meaning.** The agent reads only what the task mentions: the names in its
goal, its system text and its `ensure`s, plus `reads:`. In a goal, `{checks}`
places the list of checks and, inside a `repeat`, `{rounds}` places what the
earlier rounds handed in. `{attempt}` is 1 the first time the task is tried, 2 the
second; the inputs of a `call` may read it too. Refused: a `requires` tool not in `tools`; an
`example` of another type; a `fix` that calls a tool or changes the type; an
`answer` task with a `check` or `judge` or with no `ensure`.

**Example.**

```leash
use roles { owner }
use tools { calc }

agent clerk { provider: local  model: hub::text::qwen_0_5b }

type Order { quantity: Int, unit_cents: Int }

tools crm {
  url: "https://tools.example/mcp"
  tool add_note(id: Int, body: Text) -> Text once   "Add a note to a contact."
}

main(order: Order = Order { quantity: 3, unit_cents: 250 }) {
  agent: clerk
  access { decide: [owner] }
  task compute -> total: Int {
    label:  "Work out the total"
    goal:   "The total in cents: {order.quantity} times {order.unit_cents}"
    tools:  [calc]
    answer: [calc]
    ensure total == order.quantity * order.unit_cents
  }
  task slogan -> line: Text {
    system:  "Be brief."
    goal:    "A slogan for a shop of good tools"
    tools:   []
    fix:     line.trim
    fix:     line.first_words(5)
    example: "Tools that outlive you"
    ensure line.words <= 5
  }
  task save -> receipt: Text {
    goal:     "Save this line as a note on contact 7 with add_note: {line}"
    tools:    [add_note]
    requires: [add_note]
    reads:    [total]
    autonomy: ask
    ensure receipt.exists
  }
  return "{total} {line} {receipt}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### Short tasks

```leash,fragment
let <name> = task "<goal>"
let <name>: <type> = task "<goal>"
let <name> = task "<goal>" { <settings, ensure ...> }
return task "<goal>"
```

**Meaning.** A task written as a call: the goal stands where the name would
be, and the task is named after its result. `let note = task "..."` is
`note: Text = task note { goal: "..." }`. `return task "..."` is a task named
`answer` (then `answer_2` …) of the workflow's result type. Without braces it
needs no `ensure`: it is held to its type and to having something in it.
Braces add settings and checks; the goal is not said again inside them.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

type Kind = "billing" | "bug" | "question"

main(report: Text = "Sales 120, costs 80, staff 4.") {
  agent: writer
  let figures = task "The figures of this report, one a line:\n{report}"
  let kind: Kind = task "Which team should read this? {report}"
  let sorted = task "These lines, the largest figure first:\n{figures}" {
    ensure sorted.lines.len == figures.lines.len   else "every line, none added"
  }
  return task "A markdown table for the {kind} team of:\n{sorted}"
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### explore and pick

```leash,fragment
task <name> -> <result>: <type> {
  goal:    "..."
  explore: <2 to 8> [at least <1 or more>]
  pick:    "<what makes one better>"
  ensure ...
}
```

**Meaning.** The same task is written N times side by side, each told it is
one of several and to take its own approach. One more turn sees all the
candidates and hands in the number of the one to keep. Every candidate is
held to the task's `ensure`s. The candidates are also a list,
`<result>_candidates`. It costs N tasks and a turn. `explore` needs `pick`,
takes 2 to 8, and cannot go with `requires`.

Every candidate has to pass, or the task fails. With `at least M`, M are enough: the pick is among those that passed (none is asked where one is left), and
`<result>_dropped` holds the number and the reason of each that did not. Fewer than M fail the task: its `on fail` notifies once, and may `skip`.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Louis Garnier", company: Text = "Nord") {
  agent: writer
  task draft -> text: Text {
    goal:    "An opening line for {name} of {company}"
    explore: 3
    pick:    "the one most specific to this company"
    ensure text.words <= 30
    ensure text.contains(company)
  }
  return text
}
```

[SPEC §4, Open tasks](https://github.com/nooticr/leash/blob/main/SPEC.md#open-tasks-several-candidates-one-kept)

### best of

```leash,fragment
task <name> -> <result>: <type> {
  goal: "..."
  best of <2 to 8> by <agent> "<what makes one better>"
  ensure <a check the engine computes>
}
```

**Meaning.** The task's agent makes N candidates inside one attempt, one after
the other; each is held to the task's type, `fix` and every `ensure` that is
not a `judge`, and a candidate that fails is dropped. Another agent reads those
left and picks the best, saying why; the one picked is held to the task's
`judge`s. Nothing left: the attempt fails and `on fail` (`retry`,
`escalate to`) plays as for any refusal. One left: no picker is asked. The pick
and its reason are journaled (`candidate.picked`), the pick is the picker's
own paid turn, and a run played again reads it back and calls no model. A
picker is a judge, so the task needs a computed `ensure`; it cannot `require`
a tool, take an `answer` from one, or also `explore`.

**Example.**

```leash
use roles { owner }

agent junior { provider: local  model: hub::text::qwen_1_5b
  on fail { retry 1  escalate to expert  notify owner "no line passed"  abort } }
agent expert { provider: anthropic  model: "claude-opus-5-5" }

main(product: Text = "a ceramic mug") {
  agent: junior
  task hook -> h: Text {
    goal: "The first line of a TikTok about {product}"
    best of 3 by expert "the strongest first line for a TikTok about {product}"
    ensure h.words <= 12   else "at most twelve words"
  }
  return h
}
```

[SPEC §4, Best of N](https://github.com/nooticr/leash/blob/main/SPEC.md#best-of-n-candidates-picked-by-another-agent)

### should

```leash,fragment
should <condition> [else "<plain words>"]
```

**Meaning.** What a task's result had better be. The agent is told it with
the checks. A result that passes every `ensure` and not this is asked for once
more in the same conversation, with what was measured; then the better of the
two is kept, and the journal says what it falls short of (`should.unmet`, and
`unmet` on `task.done`). It fails no attempt, calls no tool again and never
ends a run. A length passed by a tenth or less (433 words for 400) is kept at
once, on the record, and not asked about. The condition is a computation: no `check`, no `judge`. A task
needs an `ensure` beside it, and it is written in a task only.

The engine has one of its own: a text of a result that says the task again
beside a result that stands (a note that begins as the goal does) is asked
about and kept the same way. A result that is nothing but its task, a place
left to fill in (`<note>`) and what the agent is told are refused.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(report: Text = "Twelve orders, one return.") {
  agent: writer
  task week -> note: Text {
    goal: "Sum up this week for the team: {report}"
    ensure note.words >= 5     else "a sentence at least"
    should note.words <= 400   else "at most 400 words"
  }
  return note
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### ensure

```leash,fragment
ensure <condition> [else "<plain words>"]
ensure check <tool>(<input>: <value>, ...)<.method or comparison> [else "<words>"]
ensure judge "<a criterion, said plainly>" [else "<words>"]
ensure judge by <agent> "<a criterion>" [else "<words>"]
ensure judge by [<agent>, <agent>, ...] [quorum N | cascade] "<a criterion>"
       [with [<value>, ...]] [sample <N>% | sample every <N> [after N] [back N]] [else "<words>"]
ensure judge [by <agent> | by [<agent>, ...] [quorum N]] rubric <name> [with [<value>, ...]] [else "<words>"]
```

**Meaning.** What "ready" means. Inside a task it is checked on each result;
in a workflow, as a step, on what its tasks made: a failed workflow `ensure`
fails the workflow.

- A plain condition is a pure computation, true or false.
- `check` calls a tool, through the gates, on record, and reads its answer.
  It is allowed only in an `ensure` (and in a rule named by `defer … until`).
- `judge` asks a model. It is the weakest check: only inside a task, and a
  task cannot rest on judges alone. Without `by` the agent that did the task
  judges; with `by` another agent of the program (or a value that holds one)
  does, under its own policy, limits and price. The judge says why it says
  no, and the agent that wrote the result is told that reason, with the
  `else` words.
- `by [a, b, c] quorum 2` asks several judges, one after the other, each
  unaware of the others; the check holds when `quorum` of them say yes (all
  of them when `quorum` is left out) and the asking stops once that is
  decided. The reasons of those who said no go back to the writer, and a
  `judge.voted` event records the vote.
- `rubric NAME` puts each criterion of a [rubric](#rubric) to the judges as a
  question of its own (the quorum is read for each); the refusal names the
  criteria that failed. `with [...]` after it is shown with each.
- A judge is sent the `system` text of its agent, then what it is asked.
- `by [a, b] cascade` asks the cheap judge first and the next only when it
  said no or was not sure (`sure: false`, an optional word of the `verdict`);
  the judge asked last decides. Not with `quorum`.
- `sample 10%` (or `sample every 10`): once ten judged runs in a row have
  passed (`after N`), only that share of runs is judged; a no puts the next
  twenty (`back N`) runs back under the judge. The record is kept on the
  team's board, the decision of each run on the journal (`judge.sampled`), and
  a run played again does not decide again.
- `with [frame1, frame2]` shows the judge pictures (an `Image`, or a `Url` of
  a picture) and, in words, any other text (a transcript). Texts are for any
  judge; a picture for an agent of the `anthropic` or `openai` provider whose
  policy masks and denies nothing to its model, and refused with any other.
- `else "…"` says the check in plain words. The agent is told it, and it is
  the reason when the check fails. Small models follow these words best. In the words of an `ensure check`,
  `{answered}` is what the tool answered, of the type its contract gives (`{answered.why}`), or why it failed: say it, and the agent reads it as if it
  had called the tool ([What the tool of a check said](ch06-02-ensure.md#what-the-tool-of-a-check-said-answered)). It is refused where the `ensure` asks no tool, or several.

Comparing a field that does not exist is an error, not "not equal".

**Example.**

```leash
agent researcher { provider: local  model: hub::text::qwen_0_5b }

tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page."
}

type Fact { quote: Text, source: Text }

main(company: Text = "nord.example") {
  agent: researcher
  task research -> fact: Fact {
    goal:  "One sentence about {company}, quoted from https://{company}/about"
    tools: [fetch_page]
    ensure fact.quote.words >= 5                                  else "a whole sentence"
    ensure check fetch_page(url: fact.source).contains(fact.quote) else "quoted word for word from the source"
    ensure judge "the sentence says what the company does"
  }
  ensure fact.source.contains(company)
  return fact.quote
}
```

[SPEC §5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

## Steps

### let

```leash,fragment
let <name> = <value>
let <name>: <type> = <value>
let (<name>, <name>) = <tuple>
```

**Meaning.** Gives a value a name, for the steps after it. A `let` with a
type holds the value to it when the run gets there: `let kind: Kind = text`
fails the run if `text` is not one of the choices. A name is given once in a
workflow; giving two steps one name is refused. Inside a loop, each item or
round gives the name again.

**Example.**

```leash
type Kind = "bug" | "question"

main(row: Text = "bug") {
  let total = 3 * 4
  let kind: Kind = row
  let (first, rest) = ("a", ["b", "c"])
  say "{total} {kind} {first} {rest.len}"
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### say

```leash,fragment
say "<text with {values}>"
say <value>
say <name>: <value>
```

**Meaning.** A line for whoever follows the run, on record, said once (a run
played again does not say it twice). With `--quiet yes`, `leash run` prints
only these lines and the result. An exposed workflow's caller sees them as
`said`. `say <name>: <value>` is for a program that follows the run: its caller is
sent an event of that name with the value.

**Example.**

```leash
main(n: Int = 3) {
  say "Starting with {n} items"
  say n * 2
  say progress: { at: 1, of: n }
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### notify

```leash,fragment
notify <role> "<text with {values}>"
```

**Meaning.** Tells the people of a role something, and goes on: nobody has to
answer. It is on record and told once, however often the run is played. It is
also an action of a hook and of an `on fail` ([Hook actions](#hook-actions)).
A test expects it with `expect notified owner "<text>"`.

**Example.**

```leash
use roles { owner }

main(order: Text = "A-17") {
  notify owner "Order {order} is on its way"
  return order
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### call

```leash,fragment
call <tool>(<input>: <value>, ...) [-> <name>: <type>]
call <tool>(...) [-> <name>: <type>] {
  within: <duration>
  quiet: <duration>
  metadata: { <name>: <value>, ... }
  on fail [<kind>] [when <condition>] { [retry <N | unlimited>] [backoff <duration> [by <N>] [up to <duration>] [jitter]] [wait <duration>] [notify <role> "<message>"] [abort | skip] }
}
calls { within: <duration>  quiet: <duration>  on fail … { … } }    // a setting of a workflow
```

**Meaning.** The engine calls a tool itself, with no model in between. The
answer is held to the type. With no `-> <name>: <type>` nobody reads it, whatever it is: the call was made, or it
failed. Inputs are given by name. A call to a tool with a
contract is checked against its `input` before the run; a call to an `api`
tool must give every input the tool declares. The call goes through the
policy's gates, limits and approvals, and carries a key so that a run played
again does not make it twice. With no `on fail` of its own, a call that fails
ends the workflow. With one, the tool is asked again under the same key, and
`skip` goes on without it: the step gives `none`, so its type, if it has one, is optional
([A `call` that fails](ch10-01-on-fail.md#a-call-that-fails)). `within:` is how
long one try may take ([a step that takes too
long](ch10-02-kinds.md#a-step-that-takes-too-long-and-one-that-has-stopped)), the times the engine sends it again
while the service is busy (`tries:`) and the pauses between them included, and
`quiet:` how long nothing at all may come of it.
`retry unlimited`, with a `backoff` or a `wait`, tries until it works ([Until it
works](ch10-02-kinds.md#until-it-works-retry-unlimited)).
`calls { … }` is the same for every `call` of the workflow that does not say it
itself, without `skip` ([The same for every
call](ch10-01-on-fail.md#the-same-for-every-call)). `metadata:` is said in the
trace, on the span of the call ([What a program says it
is](ch15-03-versions.md#what-a-program-says-it-is)).

**Example.**

```leash
use tools { calc }

main(quantity: Int = 3, unit_cents: Int = 250) {
  call calc(expression: "{quantity} * {unit_cents}") -> total: Text
  return total
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### run

```leash,fragment
run <workflow>(<value>, <input>: <value>, ...) -> <name>
run <workflow>(<values>) -> <name> { on fail { skip } }
run <workflow>(<values>) -> <name> { on fail transient { retry 2 backoff 5s }  on fail { skip } }
run <workflow>(<values>) -> <name> { within: <duration>  on fail { skip } }
run <workflow>(<values>) -> <name> { metadata: { <name>: <value>, ... } }
```

**Meaning.** Plays another workflow of the program inside this run and waits
for its result, bound to `<name>`. Values are given in the order of its
inputs, by name, or the first in order and the rest by name; an input passed
over keeps its default. The other workflow reads only what it is given. A
role that may not run it may not run this one either.

When it fails, this run fails with it. With `{ on fail { skip } }` it goes on
without: `<name>` is a `T?`, none when the workflow failed, and
`work(<name>).failed` is why. What the workflow had done is taken back as its
`undo`s say, and its own `on fail` is played: whom it tells and what its tasks try
again is said there. A `retry` in the block plays the whole workflow again, as a [try](#try) does its steps, and `within: 10m` gives it so long each time, as `try within` does. `metadata:` is said in the trace, on the span of the workflow.

**Example.**

```leash
workflow shout(text: Text, times: Int = 1) -> Text {
  return text.upper.repeat(times)
}

main {
  run shout("hey") -> once
  run shout(text: "ho", times: 2) -> twice
  return "{once} {twice}"
}
```

```leash
workflow half(n: Int) -> Int {
  ensure n % 2 == 0 else "{n} is odd"
  return n / 2
}

main(n: Int = 7) {
  run half(n) -> whole { on fail { skip } }
  return if whole.exists { "{whole}" } else { "no half: {work(whole).failed ?? ""}" }
}

test "an odd number has no whole half, and the run goes on" {
  run main(n: 7)
  expect result.starts_with("no half: ")
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### start and await

```leash,fragment
start <workflow>(<values>) -> <job>
<steps that go on at the same time>
await <job> -> <name>
```

**Meaning.** `start` begins a workflow inside this run; the steps written
before its `await` go on at the same time. `await` waits for it and binds its
result. It is a `parallel` of the two, on the plan like any step. A `start`
with no `await` in the same block is refused. Awaits that follow each other
are in any order; before anything else is done, what is started last is
awaited first. The result cannot be read before its `await`.

**Example.**

```leash
workflow enrich(company: Text) -> Text {
  return "{company}: 40 people"
}

main(company: Text = "Nord") {
  start enrich(company) -> job
  say "drafting while the profile is read"
  await job -> profile
  return profile
}
```

[SPEC §6, Not waiting](https://github.com/nooticr/leash/blob/main/SPEC.md#not-waiting-start-await-and-spawn)

### spawn

```leash,fragment
spawn <workflow>(<values>) -> <id>
spawn <workflow>(<values>)
```

**Meaning.** Begins a separate run in the background, with its own id,
journal and audit, started as the same role. This run records `run.spawned`
and goes on; `<id>` is the child's run id, a `Text`. The id is the same each
time that step is played, so a run played again begins no second child. The
child is given what this run was given with `use context`. A
workflow that spawns itself, directly or not, says how many may begin one another, `depth: 6`;
one that goes on in a fresh run ends with [begin again](#begin-again). To wait for its end,
`wait until !archive.status(child).alive timeout 1d` ([wait until](#wait-until--timeout)).

**Example.**

```leash
workflow archive(note: Text) -> Text {
  return "archived: {note}"
}

main(note: Text = "done for today") {
  spawn archive(note) -> child
  return "started {child}"
}
```

[SPEC §6, Not waiting](https://github.com/nooticr/leash/blob/main/SPEC.md#not-waiting-start-await-and-spawn)

### begin again

```leash,fragment
begin again(<input>: <value>, ...)
```

**Meaning.** Ends this run and begins another of the same workflow in its place,
with an empty journal, its inputs those named and, for the others, those this run
has. The last step of a workflow or of a branch, as `return` is, and refused where
`return` is. Signals that this run did not take are the next one's. The run is
`done`; `leash runs`, `leash status` and `GET /runs/{id}` (`goes_on`) say which goes
on, whose id is made from the first's (`-r2`, `-r3`...). A workflow that begins again
is begun by `spawn`, a signal, a schedule, the command line or the server, not by `run`
or `start`. Runs that each begin the next within a second are held to `limit rounds`.

**Example.**

```leash
use roles { owner }

workflow remind(who: Text, day: Text, at: Text, text: Text) -> Text {
  wait until "{day}T{at}:00Z"
  say "To {who}: {text}"
  begin again(day: day.add_days(1))
}

test "today at eight, then tomorrow" {
  run remind(who: "Ana", day: "2027-01-10", at: "08:00", text: "Water the plants") as owner
  clock "2027-01-10T06:00:00Z"
  later 2h
  expect said "To Ana: Water the plants"
  expect begun remind(day: "2027-01-11")
}
```

[SPEC §6, A run that lives for years](https://github.com/nooticr/leash/blob/main/SPEC.md#a-run-that-lives-for-years-begin-again),
[A run that lives for years](ch11-06-long-lives.md)

### depth

```leash,fragment
depth: <2 to 32>                // a setting of a workflow
```

**Meaning.** The workflow runs itself (`run`), or is among the `tools` of its own agent, directly or
through others, and at most so many of it stand inside one another, itself counted. One `run`
more fails, with that reason; an agent that deep is not offered it. Without `depth`, a workflow
that runs itself is refused; so is a `depth` on one that does not. Where several workflows run one
another, one of them says it. Runs that begin one another with `spawn` are counted the same, from the first of them down.
So are those that begin one another through a signal: the `emit` that would begin one more fails. A ring in which a listener
gathers (`on signal … gather 1h`) is refused, `depth` or not.

**Example.**

```leash
type Folder { name: Text, inside: List<Folder> }

workflow listed(f: Folder) -> List<Text> {
  depth: 8
  below = for sub in f.inside {
    run listed(sub) -> names
    yield names
  }
  return [f.name, ...below.flatten().map(n => "{f.name}/{n}")]
}

main {
  run listed(Folder { name: "a", inside: [Folder { name: "b", inside: [] }] }) -> all
  return all.join(" ")
}

test "each with its path" { run main()  expect result == "a a/b" }
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#a-workflow-that-runs-itself-depth)

### require (of a workflow)

```leash,fragment
require <condition> else "<words>"     // settings of a workflow, above its steps
```

**Meaning.** What the inputs must meet, beyond their types, for a run to begin. The condition reads the
inputs, `today` and the functions of the program. Inputs that do not meet it begin nothing: the caller is
answered 400 with `{"error": "<words>"}`, `leash run` says the words, a signal is refused, a `run` or a
`spawn` of the workflow fails, an agent that has it as a tool is told. `{…}` in the words reads the inputs.
Several are looked at in order. In a test: `expect refused "<words>"`.

**Example.**

```leash
use roles { owner }

workflow order(priority: Int) -> Int {
  require priority >= 1 && priority <= 5 else "a priority is from 1 (first) to 5 (last), not {priority}"
  return priority
}

test "there is no ninth" { run order(priority: 9) as owner  expect refused "not 9" }
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-inputs-must-meet-for-a-run-to-begin-require)

### one per, shows, show

```leash,fragment
one per <expression>            // settings of a workflow
shows <type>
show <value>                    // a step
```

**Meaning.** `one per` says what a run is of, worked out from its inputs: a text, a whole
number, or a record or tuple of such. While a run lives for one (it is not done, failed or
cancelled), no other begins for the same. A signal that comes for it is heard by the run,
or begins the next once that is over, in the order it came. `spawn` and `POST /runs` give
the id of the one that lives; `leash run` is refused. The workflow's own `notes` are kept for
each. Refused beside `gather`.

`shows` is the type of what others may see of a run, and `show` says it, in place of what
it said before: read by `<workflow>.status(...)`, `leash status`, `leash runs`, `GET
/runs/{id}` (`shown`) and the page.

**Example.**

```leash
use roles { owner }

type State { at: Text, of: Int }

workflow import(file: Text, rows: List<Text>) -> Int {
  one per file
  shows State
  for row in rows {
    show State { at: row, of: rows.len }
    wait 1s
  }
  return rows.len
}
```

[SPEC §6, One run for each](https://github.com/nooticr/leash/blob/main/SPEC.md#one-run-for-each-and-what-runs-know-of-each-other-one-per),
[One run for each, and asking how it stands](ch11-07-one-for-each.md)

### status, tell, cancel (another run)

```leash,fragment
let <name> = <workflow>.status(<which>)
tell <workflow>(<which>) <text> [-> <heard>]
cancel <workflow>(<which>) [<why>] [-> <stopped>]
cancel every <workflow> [<why>] [-> <n>]
```

**Meaning.** `<which>` is what the run is `one per` of, or, for a workflow that is not `one
per` anything, the id `spawn` gave. `status` answers at once, from the journal, whatever that
run is busy with: `state` (`"none"` when there is no such run), `alive`, `run`, `shown`,
`result`, `error`, `asks`, `began`, `ended`. `tell` says something to the agents at work in it, read at
their next turn; with no `-> heard`, a word nobody hears fails the step. `cancel` stops it and plays its
`undo`s; `stopped` is `false` when it was over already. `cancel every` stops all the runs of that workflow that have not ended,
of this program and this tenant, and `n` is how many; it needs no `one per`. Each is on record, and held to the `access`
of the other workflow. Untrusted text is refused in a `tell`.

**Example.**

```leash
use roles { owner }

workflow import(file: Text) -> Int {
  one per file
  wait 1h
  return 3
}

workflow hurry(file: Text) -> Text {
  let i = import.status(file)
  if !i.alive { return i.error ?? "it is over" }
  cancel import(file) "taking too long" -> stopped
  return if stopped { "stopped" } else { "over a moment ago" }
}

test "one that runs is stopped" {
  given import("a.csv") running
  run hurry(file: "a.csv") as owner
  expect cancelled import("a.csv") "too long"
  expect result == "stopped"
}
```

[SPEC §6, One run for each](https://github.com/nooticr/leash/blob/main/SPEC.md#one-run-for-each-and-what-runs-know-of-each-other-one-per),
[One run for each, and asking how it stands](ch11-07-one-for-each.md)

### ask

```leash,fragment
ask <role>[(<person>, ... | not <person>, not starter, ...)][, <role>[(...)]] ... -> <name>: <type> {
  label: "<the question, fixed text>"
  [show: <value>]
  [draft: <what the answer starts as>]
  [ensure <condition> [else "<what it must be>"]] ...
  [teaches: <task>]
  [priority <urgent | high | normal | low>]  [due [by] <date> | due in <duration>]
  [else <role> after <duration, a minute or more>]
  [pass to <role>[(<person>, ...)] [fresh] after <duration>] ...
  [release [fresh] after <duration>]  [suspend up to <duration>]  [begin at once]
  [timeout <duration> then <notify ... | abort | skip>]
  [early: yes]
  [conversation: none]
}
```

**Meaning.** A question to a person of that role. The run waits (and is
parked; nothing is held in memory) until someone answers. With `Approval`,
the answer is a yes or no; a no ends the step failed. With another type, the
person provides a value of that type; one that cannot be an answer (a word not among the
choices, a text for a number) is refused to them, and the question stays open. An answer
its `ensure` does not hold for is asked for again, with the words after `else`. A `T?` may be
declined, and is then `none`. `label` is fixed text; values go in
`show`. `draft: before` is what the answer starts as: the person says what is another
(`provide {"phone": "2"}`), what they leave out stays as it is there, and `provide` alone takes all of it
([more](ch09-01-ask.md#an-answer-that-starts-from-what-is-there-draft)). After `timeout`, what follows `then` happens once and the question
stays open, or the run stops with `abort`. For a `T?`, `then skip` goes on with `none`, and nobody can answer it any more. `leash answer` and the server's
`POST /runs/{id}/answers` answer it. Unanswered after so long, `else manager after 4h` puts it to
that role too. `teaches: describe` keeps what the person
says of `show` (a no, or a text of their own in its place) as an example for
the task `describe`, which must `learn` from a [lessons](#lessons) store.

- `ask clerk(case.handler)` is for that person of the role (a text, or a list of names; the role itself is
  anyone of it, and a name that may be none says who is asked then, `?? "clerk"`); `ask clerk(not work(first).who, not starter)` for anyone but these. A name that untrusted text gives is
  refused. Once `else` has put it to another role, anyone of that role may answer, but those a `not` leaves out.
- `ask clerk(case.handler), manager` puts it to several roles from the start, and the first answer is the answer. With [`people`](ch11-08-people.md#who-the-people-are), one that nobody of
  them can answer, and that goes to no other role in time, is refused by the compiler or fails the step.
- `work(<name>)` reads the answer: `.who`, `.role`, `.at`, `.reason`, `.asked`.
- An open question is taken in hand (`claim`, `begin`), passed on (`pass`), given back (`release`), written about (`note`), half answered (`draft`; it stands over the question's own `draft:`)
  and shared with somebody who helps (`share`), by `leash answer`, `POST /runs/{id}/answers` and, in a test, `answer <name> with claim as <role>
  who <person>`. While one person has it, no other answers it, but those it is shared with. `leash worklist` and `GET /worklist` list what waits for a
  person, by `priority` and `due`; `leash next` and `POST /worklist/next` hand out the first.
- `pass to manager("mia") after 1d` makes it theirs and nobody else's; several are in the order of time. `release after 2h` counts from when it was
  taken. With `fresh` before the `after`, the draft goes too. The program moves it itself with [`release`, `pass` and `restart`](#release-pass-restart). `suspend up to 5d` lets whoever has it stop its time (`suspend`, `resume`), for so long in all: `else`, `pass to` and `timeout` wait too.
  With no clock at all, it is laid aside for as long as they like.
- `begin at once`: whoever has it has begun it. One for a single person is in their hands as it is put. `then` beside an answer brings
  [the next piece](ch11-08-people.md#one-piece-after-another), and `fresh` beside `pass`, `release` or `begin` drops the draft.
- `early: yes` puts it as its workflow begins, and it may be answered before its turn. It reads what the workflow is given and nothing a step makes, has no
  `timeout`, `else`, `pass to`, `release` or `suspend`, and stands in no `if` and no loop ([Before its turn](ch11-08-people.md#before-its-turn)).

**Example.**

```leash
use roles { owner, admin }

type Review { ok: Bool, note: Text }

main(draft: Text = "Welcome aboard!") {
  ask owner -> go: Approval {
    label: "Send this note?"
    show:  draft
    timeout 48h then notify admin "Still unanswered"
  }
  ask owner -> review: Review {
    label: "Anything to change?"
    show:  draft
    ensure review.ok || review.note.trim != "" else "Say what to change"
  }
  return review.note
}
```

[SPEC §8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)

### if

```leash,fragment
if <condition> { <steps> }
if <condition> { <steps> } else if <condition> { <steps> } else { <steps> }
<name> = if <condition> { <steps>  yield <value> } else { <steps>  yield <value> }
```

**Meaning.** A branch of the plan. Both branches are in the plan; the one
played is decided by a value and written to the journal (`branch.taken`).
What a branch makes stays inside it and comes out through `yield`. `x = if …`
(or `let x = if …`) with `yield`s in the branches is a step; without steps it
is a plain value (see [if and match as values](#if-and-match-as-values)).

**Example.**

```leash
use roles { owner }

main(count: Int = 12) {
  if count > 100 { fail "{count} is too many" }
  verdict = if count > 10 {
    ask owner -> ok: Approval { label: "Send to everyone?" }
    yield "approved"
  } else if count > 0 {
    yield "small batch"
  } else {
    yield "nothing to send"
  }
  return verdict
}
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)

### match

```leash,fragment
[<name> =] match <value> {
  <pattern> => { <steps>  [yield <value>] }
  ...
}
```

**Meaning.** A branch for each arm, with the [patterns](#patterns) of a
value `match`. Every arm is in the plan; the one played is on record. Every
value must have an arm, and the last arm has no `if`.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

enum Outcome { Sent(to: Text, at: Int)  Bounced(reason: Text)  Skipped }

main {
  agent: writer
  let report = Sent(to: "Ana", at: 9)
  verdict = match report {
    Sent(to, _) => {
      task thank -> t: Text { goal: "A one-line thanks to {to}"  ensure t.contains(to) }
      yield "thanked: {t}"
    }
    Bounced(reason) => { yield "bounced: {reason}" }
    Skipped         => { yield "nothing" }
  }
  return verdict
}
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)

### for

```leash,fragment
[<name> =] for <item> in <list> [parallel <N>] [first <N>] [isolated as <lost> [with kind | with failure] [trip [over] <N> [in all] | trip [over] <P>% [of all] [or ...] | trip never]] {
  <steps>
  yield <value>
}
[<name> =] for <item> in <list> parallel <N> { ... } once <count | condition> [as <early>] { <steps> }
[<name> =] for <item> in <list> and each signal <signal> [where <condition>] [until once | until <condition>] parallel <N> { ... }
[<name> =] for <item> in <answer>[.sentences | .lines | .paragraphs] as it comes { ... }
for (<a>, <b>) in <list of tuples> { ... }
```

**Meaning.** A loop over a list. Its value is the list of what each item
yields, in the order of the list, whatever order they finish in.

- `parallel N`: up to N items run at the same time; N is a number or an `Int` of the
  run, from 1 to 1 000. An item waiting for a
  person does not hold the others back.
- `first N`: the loop gives the first N items that yield, and stops the rest as
  a [race](#race) stops its other ways. Fewer, when the list ends before.
- `once 2 as early { … }`, after the loop: its steps are played once, as soon as two items have yielded, beside
  those still under way. `early` is what they yielded, in the order they came, for this block alone. A condition that
  reads it, `once early.sum >= 100 as early`, is asked each time an item comes in.
- `and each signal claim where c.case == id`: each signal that fits is one item more. The loop ends when no item is
  under way and none has come. With `parallel`; without `first` and `trip`. `until once`: none is taken any more when the
  `once` after the loop has what it asks for. `until yard.closed`: none is taken once this holds, of the notes as they
  stand when it would be; the `where` reads them as they stood when the loop began.
- Without `isolated`, a failure stops the loop and the run: no new item is begun, and those under way end where they are, before their next step.
- `isolated as lost`: an item that fails is set aside; the others go on.
  The loop gives what the others yielded, and `lost` is a
  `List<(Int, Text)>`: the position (from 1) and the reason of each failed
  item. `with kind` adds the [failure kind](#failure-kinds) as a third part; `with failure` makes it a
  `List<(Int, Failure)>`, with all that is known of each ([Failure](#failure)).
  A limit of the run, or a stop, still ends the run. The `notify` of an `on
  fail` written on the workflow is held back in such a loop, and said once
  if the workflow itself fails; one written on the task is said as it is. A
  program that names the failures has them in hand, and nobody is told;
  `isolated as _lost` says that they do not matter. A name nothing reads is
  warned of by `leash check`, and has their number sent to those who decide.
- `trip`: when failures are the loop's and not an item's: `trip N` in a
  row, `trip N in all`, `trip P%` of the items that ended (once five have),
  `trip P% of all` the items of the list; several joined by `or`. The loop stops at so
  many, and with `trip over N` at one more. `N` and `P` may be a
  name, a field or a sum in brackets. When it trips,
  no item after is begun, `loop.tripped` is written and the run fails, with the code `tripped`.
  Without it (or with `trip never`) every failure is set aside.
- `as it comes`: right after a task, the loop begins while its answer is
  still being written: each sentence, line, paragraph or list item is played
  as soon as it is whole, one after the other. What comes has passed no check
  yet, so a tool that acts `once`, a question to a person and a wait for a
  signal are refused in it. If the answer is then refused, the items that say
  the same stand, and from the first that differs on the new ones are played.
  A test plays the task, then the loop. See [Control
  flow](ch03-05-control-flow.md#an-answer-as-it-is-written).

There is no `while`: see [repeat](#repeat).

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(names: List<Text> = ["Ana", "Louis", "Mia"]) {
  agent: writer
  notes = for name in names parallel 2 isolated as lost {
    task greet -> note: Text {
      goal: "One welcome sentence to {name}"
      ensure note.contains(name)
      on fail { retry 1  notify owner "No note for {name}"  abort }
    }
    yield note
  }
  let missed = lost.map((n, why) => "{names.at(n)}: {why}")
  return "{notes.join("\n")}\n{missed.join("\n")}"
}
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), [SPEC §6, isolated as](https://github.com/nooticr/leash/blob/main/SPEC.md#items-that-fail-alone-isolated-as), [SPEC §6, as it comes](https://github.com/nooticr/leash/blob/main/SPEC.md#an-answer-gone-through-while-it-is-written-as-it-comes)

### repeat

```leash,fragment
[<name> =] repeat up to <N | expression> until <condition> [untold] { <steps>  yield <value> }
[<name> =] repeat until <condition> [untold] { <steps>  yield <value> }
```

**Meaning.** A loop that ends on a condition, read at the end of each round.
Its value is what the last round yielded.

- `repeat up to N until …`: at most N rounds. N may be worked out as the loop begins (`repeat up to rounds until …`):
  1 or more, and no more than `limit rounds` allows. If the condition still does not
  hold after the Nth, the workflow fails. Each round's tasks are told the
  condition, the round number, and what earlier rounds made.
- `repeat until …`: no ceiling of its own. The policy's `limit rounds` holds
  it (1 000 rounds if it calls a model, a tool or a person; 1 000 000 if it
  only computes): past it, the run fails. A loop over more than a thousand things says `policy { limit rounds 5000 }`, or
  goes over them with `for`, which has no such limit.
- `untold`: its tasks are told nothing of the loop, nor are those of a workflow it runs. Without it, a workflow
  that the body runs is told what a task in its place would be.

There is no `while` in Leash: a `repeat until` over a value carried with
`previous` is the loop that can end, and an `fn` that calls itself is a loop
in pure code.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(text: Text = "A first draft that is a good deal too long for its purpose.") {
  agent: writer
  short = repeat up to 3 until draft.words <= 8 {
    task cut -> draft: Text {
      goal: "Shorten this to eight words or fewer: {previous(draft) ?? text}"
      ensure draft.exists
    }
    yield draft
  }
  steps = repeat until n == 1 {
    let n = if (previous(n) ?? 27) % 2 == 0 { (previous(n) ?? 27) / 2 } else { (previous(n) ?? 27) * 3 + 1 }
    yield n
  }
  return "{short} ({steps})"
}
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), [SPEC §6, Computing without a bound](https://github.com/nooticr/leash/blob/main/SPEC.md#computing-without-a-bound)

### stages and go to

```leash,fragment
[<name> =] stages [from <stage>[(<input>: <value>, ...)]] [at most <N | expression>] {
  <stage>[(<input>: <Type> [= <default>], ...)] { <steps> }
  ...
}

go to <stage>[(<input>: <value>, ...)]
```

**Meaning.** Steps under names, one of them played at a time. `go to` ends the stage it
stands in and goes on at the one it names, forwards or back. A stage that comes to its end is the last.

- They begin with the first one written, or with the one after `from`.
- A stage reads its inputs, which `go to` gives by name, and what the workflow made before the `stages`; nothing made in another stage.
- `<name>` is what the last stage yielded. Then each stage that can be the last yields.
- `at most N`: how many are played in all; one more fails the run. Without it, `limit rounds` holds them (1 000 if they call a model, a tool or a person, 1 000 000 if they only compute).
- `round` is how many stages have begun, from 1.
- `go to` stands in a stage, or in an `if`, a `match` or a `hold` of it, and nothing follows it there. In a loop, a `race`, a `parallel` or a `try` it is refused.
- `return` ends the workflow, and `begin again` a run in favour of a fresh one. `break` and `continue` are refused.
- An input is as trusted as the least of what is given to it, and holds no agent.

**Example.**

```leash
use roles { editor }

agent writer { provider: anthropic  model: "claude-haiku-5-5" }

main(topic: Text = "a mug") {
  agent: writer
  text = stages at most 9 {
    draft(notes: Text = "") {
      task write -> text: Text { goal: "Write about {topic}. {notes}"  ensure text.words <= 200 else "200 words" }
      go to review(text: text)
    }
    review(text: Text) {
      ask editor -> good: Bool { label: "Can it go out?"  show: text }
      if !good { go to draft(notes: "The last one could not go out: {text}") }
      yield text
    }
  }
  return text
}
```

See [Going from one state to another](ch11-02-waiting.md#going-from-one-state-to-another-stages).
[SPEC §6, Steps a run goes between](https://github.com/nooticr/leash/blob/main/SPEC.md#steps-a-run-goes-between-stages-and-go-to)

### break and continue

```leash,fragment
for <item> in <list> { ... if <condition> { continue } ... }
for <item> in <list> { ... if <condition> { break } ... }
```

**Meaning.** Steps that leave the innermost `for` or `repeat` around them
early, most often from an `if` or a `match` inside it.

- `continue`: the rest of this item's steps are not played and not owed;
  what it yielded before stays. The loop goes on with the next item. In a
  `repeat`, the round's condition is not read: it counts as not met.
- `break`: the item ends there, and no later item (or round) is begun. The
  loop gives what was yielded up to then. A `repeat` with a name gives the
  last value yielded: one left by a `break` before any round yielded has none
  to give, and fails there. Yield first, then `break`.
- The journal says where: `item.skipped` for a `continue`, `loop.broke` for
  a `break`. A run played again leaves the loop at the same item, and
  `leash audit` does not owe the steps after it.
- Refused outside a loop, inside a `parallel { }` block, between a `start`
  and its `await`, in a `for … parallel N`, and in a `follow` or a `watch`.
  Allowed in an `isolated` loop. A step after them in the same block is
  refused: it could never be played.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

type Ticket { id: Text  closed: Bool  text: Text }

main(tickets: List<Ticket> = []) {
  agent: writer
  replies = for t in tickets {
    if t.closed { continue }
    task reply -> answer: Text {
      goal: "Answer this ticket: {t.text}"
      ensure answer.exists
    }
    yield "{t.id}: {answer}"
    if answer.contains("outage") { break }
  }
  return replies.join("\n")
}
```

[SPEC §6, Leaving a loop early](https://github.com/nooticr/leash/blob/main/SPEC.md#leaving-a-loop-early-break-and-continue)

### previous and round

```leash,fragment
previous(<name>)
round
```

**Meaning.** `previous(name)` is what `name` was at the end of the round
before (in a `repeat`) or the item before (in a `for` whose items come one
after the other). The first time it is none, so it is read with `??` or
`?.`. It is refused outside a loop and in a `for … parallel`. `round` is the
number of the current round of a `repeat`, from 1; in a nested `repeat` it
counts the inner loop's rounds.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(text: Text = "Leash runs agents.", steps: List<Text> = ["Translate to French", "Make it formal"]) {
  agent: writer
  made = for step in steps {
    task apply -> out: Text {
      goal: "{step}:\n\n{previous(out) ?? text}"
      ensure out.exists
    }
    yield out
  }
  return made.last ?? text
}
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)

### work

```leash,fragment
work(<task>).log
work(<task>).calls
work(<task>).called
work(<task>).so_far
work(<task or call>).failed
work(<task or call>).attempts
work(<task>).turns
work(<task>).tokens_in
work(<task>).tokens_out
work(<task>).by
work(<task>).conversation
work(<answer of an ask>).who | .role | .at | .reason | .asked
```

**Meaning.** What the agent of a task did, read in the steps after the one the task is
in. `log` is a text of all of it for the next agent: what it said, what it called, what was
answered. `calls` is a `List<TaskCall>`, each with `tool`, `input`, `answer`, `ok` and `failed` (why, or none).
`called` (a `Text?`) is a line for each of them, as a session with `calls` keeps them.
`so_far` is the answer, or as much of it as was written when the task was stopped or its model
failed. `failed` (a `Text?`) is why it gave nothing, none when it gave its result, and
`attempts` how often it was tried: of a task, or of a `call`, by the name it gives. `turns` is how
many times its model answered, over all its attempts, `tokens_in` and `tokens_out` how many tokens it was sent and
wrote over all of them, as its provider counts them (0 in a test). `by` (an `Agent?`) is the agent that did it, the last it was
handed up to if it was; none where a person gave the result, and of a `call`: `let same = work(sort).by ?? junior`.
`conversation` (a `Text?`) is the name a `remote` agent gave the conversation, for the `conversation:` of a later task.

- Of a question, by the name its answer has: `who` answered (their name, or the role where they gave none), as which
  `role`, `at` what moment, the `reason` given with it (a `Text?`), and how often it was `asked`.
- A task that never began did nothing. A task of a loop is read in the loop.
- It is as untrusted, and as private, as what the agent read.
- It comes from the journal: a run played again reads the same.
- In a test: `task tell takes 30s so_far "Once upon" returns "…"`.

**Example.**

```leash
use roles { owner }

agent teller { provider: local  model: hub::text::qwen_0_5b }

main(asks: Text = "Tell me a story.") -> Text {
  agent: teller
  race {
    task tell -> story: Text { goal: "{asks}"  ensure story.words <= 900 }
  } or {
    wait 1m
  }
  return work(tell).so_far
}
```

[SPEC §6, What the agent did](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-agent-did-worktask)

### parallel

```leash,fragment
parallel { <step> <step> ... }
parallel { <steps> } and { <steps> } [and { <steps> } ...]
parallel [<name>] [if <condition>] { ... } and [<name>] [after <a>, <b> | after <N> of <a>, <b>, <c>] [while <a>, <b>] [if <condition>] { ... }
stop <name>, <name>
```

**Meaning.** Work side by side, all of it waited for. In the first form each
step begins at once. In the second each block is a branch, whose own steps
follow one another. None reads what another is making; everything they made is
there once the block ends, by its name.

- A `let`, `ensure`, `yield`, `fail`, `return`, `break` or `continue` is refused
  in the first form, where it would follow nothing.
- A branch may hold any step, but no `yield`. Its `return` ends the workflow, and stops the others.
- `and report after news, size { … }`: this branch begins once those have ended, and reads what they made. They are written above it.
- `after 2 of a, b, c`: once two have ended; the third goes on. What any of them makes may be `none` in this branch.
- `if long`: whether the branch is played, asked as it would begin. What one that is left out would make is `none`, and has a type that says so (`Text?`). A
  branch that comes after it is played all the same, in its turn: once what the stopped one was waiting for has ended.
- `stop price, witness`, inside a branch, however deep: the branches of those names in a `parallel` around it go no further. What they
  would have made is `none`, and the rest goes on. Each is wound up as a cancelled run is: its workflows play their `undo` and
  `on cancel`, its locks are let go of, its questions are withdrawn. One that had ended stands as it is.
- `stop exam`, with the name of what a step gives, ends that step inside another branch, and `stop b` a branch of a `parallel` in there. The step gives
  `none`, what follows it is played, and it is not begun again until the `parallel` around the `stop` has ended. A task has its own name there.
- In a way of a `race` it ends a step in another way so, and in a loop with `parallel` the step of that name in all the other items, those that begin later too.
  Not inside a workflow that is `run`. Refused in a loop with `trip`.
- `parallel pause { wait 3d }`, a single branch with a name, gives a stretch of steps a name for a `stop` elsewhere; it is refused where none names it.
- `and watch while price, witness { … }`: this branch is stopped once those, written above it, have all ended, unless it stopped one of them itself.
- A wait in a branch that another one stops, or that goes on `while` others do, needs no `timeout`.
- Journal: `branch.begun`, `branch.skipped`, `stop.said`, `branch.stopped`, `branch.settled`, `branch.ended`, `block.left`.
- When a branch fails, the workflow fails, and the others are stopped: a wait, a question or a model's answer ends there, a call under way is let finish, a workflow that waits plays its `undo` and `on cancel`, and no later step of theirs begins.
- Two steps, or two branches, may not give the same name.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

workflow enrich(company: Text) -> Text {
  return "{company}: 40 people"
}

main(text: Text = "Nord makes anvils and ships them to forty countries.") {
  agent: writer
  parallel {
    task summary -> s: Text { goal: "One sentence that sums up: {text}"  ensure s.words <= 25 }
    task tags -> t: List<Text> { goal: "Three one-word tags for: {text}"  ensure t.len == 3 }
    run enrich("Nord") -> extra
  }
  return "{s} [{t.join(", ")}] {extra}"
}
```

[SPEC §6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches),
[Side by side, and whichever comes first](ch11-05-side-by-side.md)

### race

```leash,fragment
race [isolated as <lost> [with kind | with failure]] { <steps> } or { <steps> } [or { <steps> } ...]
<name> = race ... { <steps>  yield <value> } or { <steps>  yield <value> }
```

**Meaning.** Ways side by side, of which the first to end counts. The others are
stopped as a run is: a model's turn and a call that only reads are let go of, a call
that acts is waited for, a question is withdrawn, a lock let go of, `on cancel` played. The
workflow goes on once they have ended.

- With a name, every way yields a value of one type. Without one, what a way
  yields goes to the loop around the race, and a way may yield nothing.
- A way that fails fails the race. With `isolated as lost` it is set aside, and
  the race fails once every way has.
- Journal: `race.won`, `race.settled`, `race.failed`, `way.failed`,
  `turn.dropped`.

**Example.**

```leash
use roles { owner }

main(order: Text = "A-17") {
  answer = race {
    ask owner -> ok: Approval { label: "Send it before it is paid?"  show: order }
    yield "sent"
  } or {
    wait 2d
    yield "kept back"
  }
  return "{order} {answer}"
}
```

[SPEC §6, Whichever comes first](https://github.com/nooticr/leash/blob/main/SPEC.md#whichever-comes-first-race-and-first-n)

### together

```leash,fragment
together {
  <add | defer | close | mark | hand | refuse | note | emit> ...
}
```

**Meaning.** What the steps of the block write is one change, and its signals are said after it: all of it, or none. Where one
of them is refused or fails, the block fails, and names it.

- `let` (with `uuid()` and `now()`), `if` and a plain `for` may stand around them. A `call`, `task`, `ask`, `say`, `wait`, `remember` or
  `return` may not, nor a note `per run`.
- No step of the block reads a note that the block writes: work the value out with a `let` before it.
- `try { together { ... } } on fail { retry 3 backoff 1s }` says what is done when it fails.
- A run that stops between the change and the signals says them when it goes on.
- Journal: `together.kept`, with how many changes and signals, then a line for each step.

**Example.**

```leash
use roles { owner }
type Order { id: Text, count: Int }
queue orders: Order by id
notes shop { left: Int = 10 }
signal packed: Order

workflow pack() -> Text {
  for o in orders.ready {
    together {
      close orders o done
      note shop.left -= o.count
      emit packed(Order { ...o })
    }
  }
  return "packed"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried),
[All of it, or none](ch12-03-notes.md#all-of-it-or-none-together)

### try

```leash,fragment
[<name> =] try [within <duration>] {
  <steps>
  yield <value>
} on fail [<kind>, ...] [when <condition>] { [retry <N>] [backoff <duration>] [wait <duration>] [notify <role> "..."] [skip | abort] } ...
```

**Meaning.** Several steps that are one piece of work. When one of them fails, and its own
`on fail` has not dealt with it, the `undo`s of this try are played, then the policy: all the steps
again (`retry`), or the end, `skip` (the run goes on) or `abort` (it fails, as it does where no end is said).

- `<name>` is what the `try` yields last: a `T?` where a part of the policy says `skip`, a `T` where none does.
  Without a name, its `yield` is one of the block around it. `work(<name>).failure`, `.failed` and `.attempts` say how it went.
- A call that failed is sent by the next try under the same `Idempotency-Key`; one of a `once` tool that was answered is not made again,
  unless an `undo` right after it put it right.
- `within 10m`: each try has so long, by the clock, whatever its steps do or wait for (1 second to 10 years). Then they are stopped where they are, and the try has
  failed, `transient`, *it was not done within 10m* ([So long, and no longer](ch10-01-on-fail.md#so-long-and-no-longer-try-within)).
- `return` leaves the workflow. `break` and `continue` out of it, and `ask`, `escalate to` and `in place` in its policy, are refused.
- Journal: `item.failed` for each try that failed, `wait.started` for each wait, `tries.spent` when the policy gives up.

**Example.**

```leash
use roles { owner }

tools shop {
  tool reserve(sku: Text) -> Text acts "Sets one aside."
  tool release(id: Text)  -> Text acts "Lets it go."
  tool pay(id: Text)      -> Text once "Pays for it."
}

main(sku: Text = "lamp") -> Text {
  receipt = try {
    call reserve(sku: sku) -> held: Text
    undo { call release(id: held) }
    call pay(id: held) -> paid: Text
    yield paid
  } on fail transient { retry 3 backoff 5s }
    on fail { notify owner "{sku}: {failure_reason}"  skip }
  return receipt ?? "not ordered: {work(receipt).failure?.kind ?? "other"}"
}
```

[SPEC §6, Several steps as one piece of work](https://github.com/nooticr/leash/blob/main/SPEC.md#several-steps-as-one-piece-of-work-try)

### Failure

```leash,fragment
work(<name>).failure            // Failure?
isolated as <lost> with failure // List<(Int, Failure)>
Failure { kind: "validation", reason: "...", code: "...", title: "..." }
```

**Meaning.** What is known of a failure: `kind` (a `FailureKind`, one of the [nine](#failure-kinds)), `reason`, and where they are known `status` (an `Int?`),
`code` (the service's own word, read from its JSON, or the one of a [fail](#fail)), `title` (what such a failure is called, from the same places), `tool` and `step`. `kind` and `reason` are always given. `fail` takes one: the failure goes on up as it was.
A program with a type `Failure` of its own keeps that.

[SPEC §6, What failed, as a value](https://github.com/nooticr/leash/blob/main/SPEC.md#what-failed-as-a-value-failure)

### wait

```leash,fragment
wait <duration>
wait until <day or moment>
```

**Meaning.** Nothing happens for that long, up to 10 years: a duration written out (`3d`) or worked
out (`wait pause`, `wait n * 5m`); or up to a day (its first minute, in the run's [zone](#zone)) or a moment
(`"2027-01-04T09:00:00Z"`). A moment gone by is no wait. Up to an hour,
the process sleeps through it; a run killed while it waits waits only what is
left. Longer, the run is parked on its journal (`waiting`, with `wakes_at`),
and `leash serve`, or `leash run --journal`, picks it up when the moment has
passed. For something that recurs, use a [schedule](#schedule).

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(customer: Text = "Ana") {
  agent: writer
  let note = task "A short message to {customer} about their order"
  wait 3d
  let reminder = task "A gentle follow-up on: {note}"
  return reminder
}
```

[SPEC §6, Waiting for days](https://github.com/nooticr/leash/blob/main/SPEC.md#waiting-for-days-wait-3d)

### wait until … timeout

```leash,fragment
wait until <condition> timeout <duration> [-> <name>]
```

**Meaning.** The run is parked until the condition holds, or until the timeout (1 second to 10
years; it may be worked out). The condition reads something that other runs may change: a note, a record of a [memory](#memory) (`claims(id)?.state == "paid"`), a figure of
the team, `<queue>.status(<key>)` or `<queue>.figures()`, how another run stands (`!<workflow>.status(<id>).alive`: it is over, however it ended), and whatever else the run has. `<name>` is `true`, or
`false` when the time ran out; with no name, the step fails then. In a way of a `race`, or a branch that another one stops, `timeout` may be left out.
What a run does once it holds, another run may do as well: take a [lock](#lock) and look again.

**Example.**

```leash
type Fix { id: Text, what: Text }
queue fixes: Fix by id

main(f: Fix) {
  add fixes f
  wait until fixes.status(f.id).state == "done" timeout 3d -> mended
  return if mended { "{f.id} is mended" } else { "{f.id} is still open" }
}
```

[SPEC §6, Waiting until something holds](https://github.com/nooticr/leash/blob/main/SPEC.md#waiting-until-something-holds-wait-until)

### connect

```leash,fragment
connect <set> for <person> ["<why>"] timeout <duration> [-> <name>]
```

**Meaning.** From here to the end of the block, the calls of `<set>` (an `api` or `tools` block whose `oauth` says `account: per person`) act on this
person's own account at the service. The run waits until they have signed in, or until the timeout. `<name>` is `true`, or `false` when the time ran out; with
no name, the step fails then. `<person>` is a text or a number, and not one that a stranger wrote. A call of the set with no `connect` before it is refused.

**Example.**

```leash
use roles { member }

api drive {
  url: "https://api.drive.example.com"
  oauth { account: per person  issuer: "https://login.drive.example.com"  client: DRIVE_ID  secret: DRIVE_SECRET }
  tool files() -> List<Text> reads get "/files" "The names of their files."
}

main(user: Text) -> Int {
  access { run: [member] }
  connect drive for user "To count your files" timeout 1d
  call files() -> all: List<Text>
  return all.len
}
```

**With a key the run is given.**

```leash,fragment
connect <set> with <secret>
```

From here to the end of the block, `<set>`, whose key or sign-in says `per run`, is asked with this `Secret`: an input of the workflow, or what a tool answered.
It waits for nothing.

```leash
use roles { member }

api shop {
  url: "https://shop.example.com"
  key: per run
  tool points() -> Int reads get "/points" "The points of whoever asks."
}

main(token: Secret) -> Int {
  access { run: [member] }
  connect shop with token
  call points() -> n: Int
  return n
}
```

SPEC §3: [On a person's own account](https://github.com/nooticr/leash/blob/main/SPEC.md#on-a-persons-own-account-account-per-person),
[A key that the run is given](https://github.com/nooticr/leash/blob/main/SPEC.md#a-key-that-the-run-is-given-secret-and-key-per-run)

### wait for signal

```leash,fragment
wait for signal <signal> [where <condition>] [from now] timeout <duration> -> <name>
wait for signal <signal> and <signal> ... [where <condition>] [from now] timeout <duration> -> <name>, <name> ...
```

**Meaning.** The run is parked until a signal of that name arrives whose
value makes the condition true (inside `where`, `<name>` is the signal's
value), or until the timeout (1 second to 10 years; it may be worked out:
`timeout days * 1d`). `<name>` is then the
signal's value, or `none` when the time ran out. A signal is taken by a run
once, however often the run is played. One that came after the run began and before the wait
is heard, unless the wait says `from now`. Signals come from `emit`, `leash emit`
or `POST /signals`.

With `and` it waits for one of each, whichever comes first, that belong together by the `where`, which reads each of them. The names are given in the order
of the signals. It takes all of them, or, when the time runs out, none.

**Example.**

```leash
type Reply { thread: Text, text: Text }
signal customer_replied: Reply

main(tid: Text = "t-17") {
  wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
  let said = reply?.text ?? "no reply in three days"
  return said
}
```

[SPEC §6, Waiting for a signal](https://github.com/nooticr/leash/blob/main/SPEC.md#waiting-for-a-signal-wait-for-signal)

### listen

```leash,fragment
[<name> =] listen [from now] [timeout <duration>] [quiet <duration>] {
  on <signal> [where <condition>] [-> <name>] { <steps> }
  [until signal <signal> [where <condition>] [-> <name>] [{ <steps> }]]
  [until <condition>]
}
```

**Meaning.** Hears several kinds of signal, one after the other in the order
they came, and plays for each the steps of its `on`. Any number of `on` and of `until signal`, and one
condition.

- It is over with the signal of an `until signal`, when the condition holds (asked after each), after
  `timeout`, once nothing came for `quiet`, or with a `break`. None of them fails the run.
- One of `timeout` and `quiet` must be there, from 1 second to 10 years, except in a way of a `race` or in a branch that another one stops. Both may be
  worked out.
- `<name>` is the list of what the steps yielded. Inside, and in the `where` of a line, it is the list so far, and `round` counts the signals from 1.
- What comes while the steps are played is taken after them. `from now` leaves out what came before it began.
- `until signal a and b [where <condition>] [-> x, y]` ends it once one of each has come, and they belong together; `on a and b ...` plays its steps for each such pair. None of them is taken before all are there.
- `limit rounds` holds the number of signals (1 000 if its steps call a model, a tool or a person, 1 000 000 if not).

**Example.**

```leash
signal reading: Int
signal closed: Text

main(least: Int = 3) {
  seen = listen timeout 1d quiet 1h {
    on reading where r > 0 -> r { yield r }
    until signal closed
    until seen.len >= least
  }
  return "{seen.len}: {seen.sum}"
}
```

See [Hearing several signals until it is over](ch11-02-waiting.md#hearing-several-signals-until-it-is-over-listen).
[SPEC §6, Hearing several kinds of signal](https://github.com/nooticr/leash/blob/main/SPEC.md#hearing-several-kinds-of-signal-until-it-is-over-listen)

### follow

```leash,fragment
follow <tool>(<input>: <value>, ...) -> <name>: <type> every <duration> for <duration> until <condition>
  [wake on <signal> as <value name> [where <condition>]] [{ <steps> }]
```

**Meaning.** The tool is called at once, then after each interval, until the
condition holds or the time is over. `<name>` is the last look. After each
look that did not end it, the steps between the braces are played and the
run is parked. With `wake on`, a signal that fits brings the next look
forward. After it, the run goes on either way, and can test the value again.
`every`, `for` and `until` are all required.

**Example.**

```leash
type Pr { id: Int, checks: Text }
signal pr_updated: Pr

tools gh {
  url: "https://tools.example/mcp"
  tool get_pr(id: Int) -> Pr   "Read a pull request."
}

main(id: Int = 42) {
  follow get_pr(id: id) -> now: Pr every 30m for 2d until now.checks == "green"
  wake on pr_updated as u where u.id == id {
    say "still {now.checks}"
  }
  return now.checks
}
```

[SPEC §6, Following](https://github.com/nooticr/leash/blob/main/SPEC.md#following-follow)

### emit

```leash,fragment
emit <signal>(<value>) [{
  [id: <Text>] [type: <Text>] [subject: <Text>] [source: <Text>] [time: <moment>]
  [attributes: <Map of texts>]
  [expires: <30m | number * 1h | a date | a moment>]
}] [sent within <10s | number * 1s>]
```

**Meaning.** Says that something happened. Every workflow with
`on signal <signal> as <role>` begins a run of its own with the value as its
first input, and every run waiting for that signal whose `where` fits takes
it. The one that emits does not know who listens and does not wait. The
value is checked against the signal's type. A ring of signals that would
emit itself again is refused. Between the members of a workspace that run on
different machines the signal goes through a transport chosen at deployment
(`leash serve <member> --transport nats://host:4222`); the program does not
change.

In braces is what the signal says of itself, read with `received(<name>)` where it is heard. A second one of the same `id` is the same event, whichever run says it.
After it `expires`, nobody hears it.

With `sent within`, the step ends once each [`events` block](ch15-02-serving.md#until-it-has-gone-sent-within) that sends the signal has handed it over, and fails
where one could not in that time (10ms to a day). What was given up is not sent later.

**Example.**

```leash
use roles { owner }

type Spike { day: Text, signups: Int }
signal signup_spike: Spike

main(day: Text = "Monday", signups: Int = 120) {
  if signups > 100 {
    emit signup_spike(Spike { day: day, signups: signups })
  }
  return "{signups} on {day}"
}
```

[SPEC §8, A team](https://github.com/nooticr/leash/blob/main/SPEC.md#a-team-several-workflows-one-goal)

### post

```leash,fragment
post <metric> = <value>
post <metric> += <value>
post <metric> -= <value>
```

**Meaning.** Sets a team metric, or adds to it, or takes from it. Metrics live on a board
outside the runs, so every run of every workflow reads them as they stand. A
post is applied once, whatever is retried, and posts made side by side add up
exactly. The value must have the metric's type.

**Example.**

```leash
team {
  goal: "More people signing up"
  metric signups: Int = 0
  target signups >= 500
}

main(count: Int = 12) {
  post signups += count
  return "{signups} so far"
}
```

[SPEC §8, A team](https://github.com/nooticr/leash/blob/main/SPEC.md#a-team-several-workflows-one-goal)

### note

```leash,fragment
note <name> = <value> [anyway]
note <name> += <value>      // or -=
note <set>.<name> = <value> [anyway]
note <set>.<name> += <value>
```

**Meaning.** Writes a value the workflow keeps for its next run, declared in
its [notes](#notes) block (or, with `<set>.`, in the shared notes of that
name). `=` writes only if no other run wrote the note
since this run read it; otherwise the step fails and writes nothing.
`anyway` writes over whatever is there. `+=` adds to a number or an amount of money, or appends to
a list; `-=` takes from a number or an amount. Neither fails for that. Each write is one transaction, on record.

**Example.**

```leash
use roles { owner }

workflow desk() -> Text {
  schedule every 1d as owner
  notes {
    last_run: Text = ""
    runs:     Int = 0
    seen:     List<Text> = []
  }
  say "run {runs + 1}; the last was {last_run}"
  note last_run = today
  note runs += 1
  note seen += "{today}"
  return "{runs} runs"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried)

### hold

```leash,fragment
[<name> =] hold <lock>[(<key>, ...)] [shared], ... [within <duration>] { ... } [else { ... }]
[<name> =] hold <lock>(one of <list>) [within <duration>] -> <who> { ... } [else { ... }]
holds <lock>[(<key>, ...)] [shared], ... [within <duration>]          // above the steps: around all of them
```

**Meaning.** Plays the block while this run holds every [lock](#lock) named,
and lets go as it ends, whichever way it ends. It waits until they are free,
an hour or as long as `within` says (`within 0s`: not at all); not had in
time, the `else` is played, or the step fails and says who holds them. Two
branches of one `parallel`, or two items of a loop played side by side, keep
each other out like two runs do.
`shared` holds a lock with others who hold it `shared`. Several are taken
together, or none is. A name the block makes is read after it, unless there
is an `else`; with a name of its own, a `hold` is what its blocks `yield`. A
`hold` inside another takes only locks declared after those around it. A
`return` in one lets go of it and ends the workflow. Journal: `lock.waiting`, `lock.taken`,
`lock.timeout`, `lock.released`.

`desk(one of team)` takes the lock of any one of a list, and `-> who` is the
one: whoever holds it least, then whoever was given it longest ago, then the
first of the list. When none is free it waits for the first that is. An empty
list has none to wait for: the `else` is played, or the step fails. It is the
only lock its `hold` takes ([Who does the work](ch12-05-who.md)). In a test
`given who = "ana"` says which one.

**Example.**

```leash
use roles { owner }

lock account(id: Text)
lock deploy

workflow pay(from: Text, to: Text) -> Text {
  hold account(from), account(to) within 10m {
    say "{from} to {to}"
  }
  let said = hold deploy within 0s {
    yield "deployed"
  } else {
    yield "another run deploys"
  }
  return said
}
```

[SPEC §8, What one run does at a time](https://github.com/nooticr/leash/blob/main/SPEC.md#what-one-run-does-at-a-time-lock-and-hold)

### uuid()

```leash,fragment
let <name> = uuid()
let <name> = uuid(4)
```

**Meaning.** A version 7 UUID, as a `Text`: random, and beginning with the
time. `uuid(4)` gives one of version 4: chance alone. A step of its own, written on the journal (`uuid.made`): a run played
again reads the same one. It stands alone in a `let` of a workflow, not in
an `fn`, a rule or another value. In a test it is the same each time, or what
the test says: `given id = "t-1"`, or `given id = ["a", "b"]` for the ones
made one after the other.

**Example.**

```leash
workflow order(store: Text) -> Text {
  let id = uuid()
  return "{store}/{id}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### random()

```leash,fragment
let <name> = random(<Int>, <Int>[, seed: <Int or Text>])
let <name> = random(<List>[, seed: <Int or Text>])
```

**Meaning.** A whole number between the two, both included, each as likely as
another; or one of a list, each as likely as another. A step of its own, as `uuid()` is, on the journal (`random.drawn`): a
run played again does not draw again. The first may not be above the second:
the workflow fails, and says so; so it does of an empty list. In a test it is the same each time, or what
the test says: `given n = 4`, `given who = "ana"`. With `seed:` it is no chance: the same
seed and bounds give the same draw, in every run and on any machine.

**Example.**

```leash
workflow roll() -> Int {
  let n = random(1, 6)
  return n
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### in_turn()

```leash,fragment
let <name> = in_turn(<List>)
```

**Meaning.** The one of the list whose last turn is longest ago, over all the
runs of the program: one that has had none comes first, then in the order of
the list. A step of its own, on the journal (`turn.given`): a run played again
gives nobody a second turn. The items are texts, numbers, agents or one of a
few texts. The turns are kept on the board, for each such step apart, and for
each tenant. An empty list fails the workflow. In a test, each `run` goes on
from the one before, and `given who = "ana"` says whose turn it is.

**Example.**

```leash
use roles { owner, clerk }

workflow check(id: Text, team: List<Text>) -> Text {
  let who = in_turn(team)
  ask clerk(who) -> fine: Bool { label: "In order?"  show: id }
  return "{who}: {fine}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### least_busy()

```leash,fragment
let <name> = least_busy(<List>)
```

**Meaning.** The one of a list of people who has the fewest questions and items open, over all the runs of the program: of two who have as many, the
one who was given something longest ago, then the first of the list. The list is of names, or of records with a `name`. What counts is what is
theirs: a question put to them alone, taken by them or passed on to them, and an item of a queue in their hands. One who was just given counts as having
one more for a minute, or until they are asked. A step of its own, on the
journal (`least.given`). An empty list fails the workflow. In a test, each `run` goes on from the one before, and `given who = "ana"` says who it is.

**Example.**

```leash
use roles { owner, clerk }

workflow check(id: Text, team: List<Text>) -> Text {
  let who = least_busy(team)
  ask clerk(who) -> fine: Bool { label: "In order?"  show: id }
  return "{who}: {fine}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### present()

```leash,fragment
let <name> = present(<List>)
```

**Meaning.** Those of a list of people who are there: nobody has said that they are away ([Somebody is away](ch11-08-people.md#somebody-is-away)). The list is
of names, or of records with a `name`, and what it gives is a list of the same, in the same order. It may be empty. `least_busy`, `in_turn` and `random` leave out
whoever is away by themselves, as long as anybody is there. A step of its own, on the journal (`present.read`). In a test, `away ana` says who is not there.

**Example.**

```leash
use roles { owner, clerk }

workflow check(id: Text, team: List<Text>) -> Text {
  let here = present(team)
  if here.is_empty { return "nobody is in today" }
  ask clerk(here) -> fine: Bool { label: "In order?"  show: id }
  return "{work(fine).who}: {fine}"
}

test "ana is ill" {
  away ana
  run check(id: "C-1", team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ana refused "ben"
  answer fine with provide true as clerk who ben
  expect result == "ben: true"
}
```

[SPEC §8, Work given to people](https://github.com/nooticr/leash/blob/main/SPEC.md#work-given-to-people)

### worked()

```leash,fragment
let <name> = worked(<List>[, of: "<workflow>.<step>"][, within: <N>d])
```

**Meaning.** What each of these people has open and has done, over all the runs of the program: a `List<PersonWork>`, in the order of the list. A
`PersonWork` has `who`, `open` and `done` (how many questions and items), `failed` (how many they declined, or closed as `blocked`), `minutes` (how long one took them on average, from when it was theirs),
`last` (a `Text?`, the moment of the latest) and `steps`, a `Map<Text, Int>` of how often they did each: `"claim.paid"` is the question `paid` of the workflow `claim`,
`"fixes"` an item of that queue. `of: "claim.paid"` counts that step alone, `within: 90d` what was done in the last ninety days (1 to 366). The list may be of agents: their tasks are counted, those that passed their
checks as `done` and the others as `failed`. It is counted from the first run of a program that says `worked` or `least_busy`; nothing done before is.
A step of its own, on the journal (`worked.counted`). In a test, `given team = [PersonWork { ... }]` says it.

**Example.**

```leash
use roles { owner, clerk }

workflow check(id: Text, team: List<Text>) -> Text {
  let all = worked(team)
  let first = all.sort_by(p => 0 - (p.steps.get("check.fine") ?? 0))
  let who = first.map(p => p.who).first() ?? "clerk"
  ask clerk(who) -> fine: Bool { label: "In order?"  show: id }
  return "{who}: {fine}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### run_id()

```leash,fragment
let <name> = run_id()
```

**Meaning.** The name of the run, as a `Text`: the id the server gave it, or
its journal's. A step of its own (`run.named`). `status`, `cancel` and `tell`
take it, and so do the server's addresses. In a test, `given me = "run-1"`
says it.

**Example.**

```leash
workflow begin_export(what: Text) -> Text {
  let me = run_id()
  return "exporting {what}, ask about {me}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### run_version()

```leash,fragment
let <name> = run_version()
```

**Meaning.** The version of the program that the run is of, as a `Text` of 64
characters: its plan, the one `leash serve` and `leash status` print the beginning of, that stands on every line
of the journal, and that `GET /runs` gives as `plan`. Two runs that read the same one were played by the same program. A step of its
own (`version.read`). In a test, `given v = "v1"` says it.

**Example.**

```leash
workflow report(what: Text) -> Text {
  let version = run_version()
  return "{what}, made by version {version.first_chars(12)}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### this_run()

```leash,fragment
let <name> = this_run()
```

**Meaning.** What a run knows of itself, as a `ThisRun`: `id` (what `run_id()` gives), `workflow`, `started` (UTC), `program` and `version` (a `Text?`
each), `tags` (`List<Text>`), `metadata` (`Json`), `plan` (what `run_version()` gives) and `leash`, the version that plays it. What its [`program`](#program)
and workflow say is as it was when the run began. A step of its own (`run.described`). In a test, `given me = ThisRun { … }` says it, every field of it.

**Example.**

```leash
program shop.reports { version: "1.4.0" }

workflow report(what: Text) -> Text {
  let me = this_run()
  return "{what}, by {me.program ?? "a program"} {me.version ?? ""}"
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-program-says-it-is-program)

### with metadata

```leash,fragment
with metadata { <name>: <text, number, true, false, none, [...] or { ... }>, ... } <step>
```

**Meaning.** What the step after it is for, in your words. A `task`, a `call`, a `run` and a `workflow` written in place have it as if it stood in their own braces, where the same
name wins. Any other step has it beside it, on record as `step.marked`, and on its span in the trace if it has one. Before a block it is said of every task, call, run and workflow in
the block too. It is written out and in no plan: a run that waits goes on when it is added or taken away.

**Example.**

```leash
use roles { owner, clerk }

main(order: Text = "A7") {
  with metadata { cost: "a person's time" }
  ask clerk -> ok: Bool { label: "Send it again?"  show: order }
  with metadata { why: "the bank is slow" } wait 1s
  return "{order}: {ok}"
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-program-says-it-is-program)

### env()

```leash,fragment
let <name> = env("<VARIABLE>" [, <text>])
```

**Meaning.** What a variable of the machine holds, as a `Text`; the second
text where it is not set. With none, `leash run` and `leash serve` ask for the
variable before they begin, and `leash doctor` lists it. A step of its own
(`env.read`), read once: a run played again has the same. A name that ends in
`KEY`, `TOKEN`, `SECRET`, `PASSWORD` or `CREDENTIALS` is refused: a key is named
where it is used (`key: NAME`). In a test, `given bucket = "b"` says it; unsaid,
it is the second text, or the variable's name.

**Example.**

```leash
workflow kept_at(name: Text) -> Text {
  let bucket = env("CLAIMS_BUCKET", "claims-test")
  return "{bucket}/{name}"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### seal(), unseal()

```leash,fragment
let <name> = seal(<text>, key: <VARIABLE> [per tenant])
let <name> = unseal(<text>, key: <VARIABLE> | [<VARIABLE>, ...])
```

**Meaning.** `seal` gives a text that only who holds the key can read: a JWE in
its compact form (`dir`, `A256GCM`). `unseal` gives what was sealed, as a
`Text?`: `none` where it was changed, sealed with another key, or is no sealed
text. The variable holds 32 bytes, in base64 or hexadecimal
(`openssl rand -base64 32`). Each is a step of its own (`text.sealed`,
`text.unsealed`) and stands on the run's record with what it gave; the key
never does. A test has a key of its own for each variable, and
`given said = none` says what `unseal` gives.

**Example.**

```leash
workflow there_and_back(text: Text) -> Text {
  let sealed = seal(text, key: BOX_KEY)
  let said = unseal(sealed, key: [NEW_BOX_KEY, BOX_KEY])
  return said ?? "not ours"
}
```

[SPEC §8, Sealed and signed](https://github.com/nooticr/leash/blob/main/SPEC.md#sealed-and-signed-seal-unseal-sign-signed)

### sign(), signed()

```leash,fragment
let <name> = sign(<text>, key: <VARIABLE> [per tenant])
let <name> = signed(<text>, <mark>, key: <VARIABLE> | [<VARIABLE>, ...])
```

**Meaning.** `sign` gives a mark of the text that only who holds the key can
make: HMAC-SHA256 in hexadecimal, or, where the variable holds a private key in
PEM, that key's signature in base64url (Ed25519, ES256, RS256). `signed` is
whether a mark is that of the text: in hexadecimal or base64, with `sha256=`
before it or not; its key may be the public half. Steps of their own
(`text.signed`, `mark.checked`). In a test `given ours = false` says what
`signed` gives.

**Example.**

```leash
workflow take(text: Text, mark: Text) -> Text {
  let ours = signed(text, mark, key: PARTNER_KEY)
  if !ours { fail "not from our partner" }
  return text
}
```

[SPEC §8, Sealed and signed](https://github.com/nooticr/leash/blob/main/SPEC.md#sealed-and-signed-seal-unseal-sign-signed)

### now()

```leash,fragment
let <name> = now()
let <name> = now("ms")
```

**Meaning.** The moment the step is reached, as a `Text` in UTC:
`"2027-01-01T23:30:00Z"`. A step of its own, written on the journal
(`now.read`): a run played again reads the same one. `now("ms")` is to the
millisecond, `"2027-01-01T23:30:00.250Z"`. It stands alone in a `let`
of a workflow, not in an `fn`, a rule or another value. `started` is the moment
the run began. In a test it is where `clock` stands, moved on by `later`.

**Example.**

```leash
use roles { owner }

main(order: Text = "A-17") {
  let asked = now()
  ask owner -> ok: Approval { label: "Send it?"  show: order }
  let answered = now()
  return "answered after {asked.minutes_until(answered)} minutes"
}
```

[SPEC §8, A name nobody else has](https://github.com/nooticr/leash/blob/main/SPEC.md#a-name-nobody-else-has-uuid)

### events()

```leash,fragment
let <name> = events()
```

**Meaning.** How many events the run has on its record so far, an `Int`. A step of its own,
written on the journal (`events.counted`): a run played again reads the same number. It stands
alone in a `let` of a workflow. It is for a run that goes on for years, to know when to
[begin again](ch11-06-long-lives.md#begin-again-by-how-much-there-is-to-read).

[SPEC §6, A run that lives for years](https://github.com/nooticr/leash/blob/main/SPEC.md#a-run-that-lives-for-years-begin-again)

### Queue steps: add, defer, close

```leash,fragment
add <queue> <item> [replacing] ["<reason>"]
defer <queue> <item> [replacing] until <YYYY-MM-DD | moment | rule(<values>)> ["<reason>"]
defer <queue> <item> [replacing] for <duration> ["<reason>"]
for <item> in <queue>.ready [where <condition>] [limit <N | a value>] { ... }
close <queue> <item> done ["<reason>"]
close <queue> <item> blocked "<why>"
close ... anyway
```

**Meaning.** Steps on a [queue](#queue) of work carried between runs.

| Step | What it does |
|---|---|
| `add q item` | carries the item, ready at once |
| `defer q item until 2027-01-04` | ready on that date, or a moment |
| `defer q item for 1d` | ready this long after the step |
| `defer q item until connected(item.store)` | ready when the rule holds, asked each time a run looks |
| `for f in q.ready limit 20 { … }` | takes what is ready (the urgent first, then the first due, then the oldest), and loops over it; `limit most` takes as many as a value says, none where it is 0 |
| `for f in q.ready where f.kind == "letter" { … }` | takes those for which the condition holds; the others [keep their place](ch12-03-notes.md#only-some-of-them-where) |
| `close q f done` / `close q f blocked "why"` | ends the item; `blocked` says why |
| `close q f done "why" anyway` | though a person has it in hand; without `anyway` the step fails |

An item found again while open is the same item, and stays as it was first carried; with
`replacing`, it takes the new value, reason and time ([The last
word](ch12-03-notes.md#the-last-word-replacing)). A taken item is held by the
run; one the run does not close is let go when the run ends. In the loop, the
item has its fields plus `f.attempts` and `f.reason`. No step reads a queue
except by taking what is ready, or by looking one item up by its key:

```leash,fragment
let <name> = <queue>.status(<key>)
```

`s.state` is a `CarriedState` (`"none"`, `"ready"`, `"deferred"`, `"taken"`,
`"done"`, `"blocked"`), `s.by` the workflow whose run took, closed or last
carried it, `s.owner` the queue's owner, `s.reason` and `s.attempts`, `s.aside`
whether it was set aside after runs failed on it; the
look is a line `queue.looked` of the journal, read back when the run is
played again. Of a queue `owned by` an agent, only the workflows that agent
works in may take (`.ready`), close, or begin on ready work (`on ready`);
any workflow may `add` and `defer`.

**Example.**

```leash
use roles { owner, ops }

type Fix { store: Text, problem: Text }
queue fixes: Fix by store

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool store_status(store: Text) -> Text  get "/stores/{store}/status"  "Whether a store is connected."
  tool repair(store: Text, problem: Text) -> Text  once post "/stores/{store}/repair"  "Repair a store."
}

rule connected(store: Text) = check store_status(store: store) == "connected"

workflow desk(scan: List<Fix> = []) -> Text {
  on ready fixes as ops
  on fail { notify owner "The desk stopped"  abort }
  for f in scan {
    defer fixes f until connected(f.store) "waiting for the store"
  }
  for f in fixes.ready limit 20 {
    if f.attempts > 3 {
      close fixes f blocked "tried {f.attempts - 1} times; last: {f.reason}"
    } else {
      call repair(store: f.store, problem: f.problem) -> out: Text
      close fixes f done "repaired: {out}"
    }
  }
  return "done"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried)

### release, pass, restart

```leash,fragment
release <question | queue item> [fresh] ["<why>"] [-> <moved>]
pass <question | queue item> to <"<person>" | role | role(<person>, ...)> [fresh] ["<why>"] [-> <moved>]
restart <question | queue item> ["<why>"] [-> <moved>]
```

**Meaning.** The program moves work that somebody has in hand, or that is put to them: a question of the same workflow, by the name it
gives, or an item of a [queue](#queue) `for` people. `release` gives it back to all it is for; one that was put to a single person goes to all of their role.
`pass … to "bo"` puts it in Bo's hands; `pass … to manager` makes it the managers', and nobody else's. `restart` leaves it with whoever has it, and they
begin from nothing. `fresh` drops the draft. The text is a note for whoever has it next. `moved` is a `Bool`: `false` where there was nothing to move.

- A question is found while it is open. The step stands in another way of its `race`, in another branch of its `parallel`, or ahead of a question
  that is `early: yes`; elsewhere the compiler refuses it. In a loop it is the question of the same round.
- A person is one of a role it is asked of, and no `not` leaves them out: else the step fails. A name that untrusted text gives is refused.
- An item that a run has in hand is not moved. `close q f done anyway` closes one that a person has.

**Example.**

```leash
use roles { owner, clerk, manager }

signal lawyer: Text

workflow refund(order: Text) -> Text {
  race {
    ask clerk -> word: Text { label: "What do they say?"  show: order }
    return "{word}, says {work(word).who}"
  } or {
    wait for signal lawyer where s == order -> s
    pass word to manager fresh "a lawyer wrote"
    wait for signal lawyer where t == order -> t
    return "it is in court"
  }
}

test "the managers have it now" {
  run refund(order: "A-1") as owner
  answer word with claim as clerk who ana
  signal lawyer("A-1")
  answer word with provide "we pay" as manager who mia
  expect result == "we pay, says mia"
}
```

[SPEC §8, Work given to people](https://github.com/nooticr/leash/blob/main/SPEC.md#work-given-to-people),
[What the program does to it](ch11-08-people.md#what-the-program-does-to-it)

### Work items: mark, hand, refuse

```leash,fragment
add <queue> <item> ["<reason>"] [priority <urgent|high|normal|low>] [due <date> | due in <duration>]
    [else emit <signal>(<value>)] [then emit <signal>(<value>)]
    [expires <date> | expires in <duration> [else [notify <role> "<message>"] [emit <signal>(<value>)]]]
    [assign <agent | role | "<name>">] [stage "<text>"] [next "<text>"] [evidence <value>] [comment "<text>"]
close <queue> <item> done ["<reason>"] [evidence <value>] [...]
mark <queue> <item> [priority ...] [due ...] [expires ...] [assign ...] [stage ...] [next ...] [evidence ...] [comment ...]
hand [<queue>] <item> to <queue> [within <duration>] [done within <duration>]
    [else [notify <role> "<message>"] [emit <signal>(<value>)]]
refuse <queue> <item> "<why>"
let <name> = <queue>.figures()
```

**Meaning.** What a work item says besides its value, and how it changes
hands. The clauses go on the same line as the step, in any order.

| Clause or step | What it does |
|---|---|
| `priority high` | `q.ready` takes the urgent first, then the earliest due, then the oldest |
| `due in 2d`, `due "2026-12-20"` | the date it is due; past it, the item is `overdue` |
| `due in 2d else emit late(f)` | said once, if it is still open when it is due |
| `then emit mended(f)` | said once it is closed, by a run or by a person |
| `expires in 30m else emit gone(f)` | (or `expires in n * 1m`, as `due in n * 1h`) nobody takes it after that: still in nobody's hands, it is closed `blocked`, its reason `expired`, and the `else` said [once](ch12-03-notes.md#until-when-expires) |
| `assign ops`, `stage "…"`, `next "…"` | who is to do it (written on it, and held to by nobody: an agent, a role, or a name as a text), where it is, what is to be done next |
| `evidence "…"` | what proves it; added to the item's list |
| `comment "…"` | a line in the item's history |
| `mark q f …` | changes them without taking the item; a helper may only add `evidence` and `comment` |
| `hand q f to r within 1d done within 3d` | closes `f` in `q` (stage `handed to r`), puts it in `r` with the terms; accepted when a workflow of `r` takes it. Not taken, or not done, in time: once, `escalated`, made `urgent`, and the role of `else notify` told, the signal of `emit` said |
| `refuse r f "why"` | the receiver says no: blocked in `r`, and open again where it came from, `reopened` |
| `q.figures()` | a `CarriedFigures`: `open`, `ready` (by priority: `ready_urgent`, `ready_high`, `ready_normal`, `ready_low`), `taken`, `done`, `blocked`, `overdue`, `reopened`, `escalated`, `handed_in`, `take_minutes`, `close_minutes`, `accept_minutes` |

A taken item reads `f.priority`, `f.due`, `f.expires`, `f.assignee`, `f.stage`, `f.next`,
`f.evidence`, `f.reopened` and `f.overdue`; `q.status(key)` adds
`responsible`, `handed_by`, `accepted`, `accept_by`, `done_by`, `escalated`
and `refused`. Each is a line of the journal (`queue.marked`,
`queue.handed`, `queue.refused`, `queue.counted`; `queue.released` where work that is given up gives back what it had taken), read back when the run is
played again. `leash carried <program> --figures` and `GET /carried/figures`
give the figures per queue and per owner, and how long approvals waited.

**Example.**

```leash
use roles { owner }

agent ops { provider: http  url: "http://agent.invalid" }
agent pricer { provider: http  url: "http://agent.invalid" }

type Fix { store: Text, problem: Text }
queue fixes: Fix by store owned by ops at most 2 taken
queue pricing: Fix by store owned by pricer

workflow desk(scan: List<Fix> = []) -> Text {
  agent: ops
  for f in scan {
    add fixes f "found" priority high due in 2d next "repair it"
  }
  for f in fixes.ready {
    if f.problem == "price" {
      hand fixes f to pricing within 1d done within 3d else notify owner "pricing did not take {f.store}"
    } else {
      close fixes f done evidence "repaired {f.store}"
    }
  }
  let w = fixes.figures()
  return "{w.open} open"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried)

### fail

```leash,fragment
fail "<reason with {values}>" [as <kind> [code "<word>"]]
fail <a Failure>
```

**Meaning.** The workflow stops there, failed, for that reason, of that [kind](#failure-kinds) (`other` where none is said) and with that code, for
who reads the [failure](#failure). The failure
policy and the hooks (`on error`, `on finalize`) are played; whoever started
the run is told. In a loop with `isolated as`, only that item fails.

**Example.**

```leash
main(count: Int = 5) {
  if count > 100 { fail "{count} is too many" }
  return "ok: {count}"
}
```

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### return and yield

```leash,fragment
return <value>
return task "<goal>"
yield <value>
```

**Meaning.** `return` ends the workflow with its result, which must have the
workflow's type. In a branch of an `if` or a `match` it ends the workflow from there, and
what comes after the branch is not played. In a loop, a `parallel`, a `race` or a `hold` it ends the workflow too: what
is under way beside it is stopped, as the ways of a race that lost are. It is refused in an `undo`, a `follow` and a `watch`. A step written after `return` is refused. `yield` is the
value a block hands out: each item of a `for`, each round of a `repeat`, a
branch of an `if` or `match` that holds steps. A nested workflow returns by
giving its `-> <output>` name a value.

**Example.**

```leash
main(names: List<Text> = ["ana", "louis"]) {
  upper = for n in names {
    yield n.upper
  }
  return upper.join(", ")
}
```

[SPEC §4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task)

### undo

```leash,fragment
undo { <steps> }
undo                       // alone, under a `note`, a `remember`, an `add` or a `together`
```

**Meaning.** How what was just done is taken back, or, written ahead of a call, what to do
if the call may have been done. Nothing is played where it stands; the values its steps
read are kept. If the workflow then fails, or its run is stopped (`leash cancel`), the
`undo`s it reached are played, the last first, each once, before `on error` and `on
cancel`; a run that died is taken up again there. One that fails is told to those who
decide, and the others are still played. Those of work that is given up while the workflow goes on (a way that lost its `race`, an item a `first`
no longer needs, a branch that a `stop` or a `while` ended) are played before the steps after the block begin. A step that waits for a person, a signal or days
is refused in it, and an `undo` is refused in a `follow` or a `watch`.

Alone, it is of the step right above it, and the engine puts back what that step changed: what `+=` added to a note is
taken out again, what `=` wrote over stands there again, each field a `remember` changed is as it was, and an item that was
added is out of its queue. What somebody changed since stays as it is, and is said in the reason the workflow failed for.
Under any other step it is refused.
Journal: `undo.ready`, `undo.begun`, `undo.done`, `undo.failed`, `undo.stands` (of one that is not to be played: its way won).

**Example.**

```leash
use roles { owner }
notes trips { booked: Int = 0 }

main(price: Int = 500) {
  say "Hotel booked"
  undo { say "Hotel let go of" }

  say "Flight booked"
  undo { say "Flight let go of" }

  note trips.booked += 1
  undo

  if price > 400 { fail "the card was refused for {price}" }
  return "Paid {price}"
}
```

[SPEC §6, Putting right what was done](https://github.com/nooticr/leash/blob/main/SPEC.md#putting-right-what-was-done-undo),
[Putting right what was done](ch10-03-undo.md)

## Hooks and failures

### on fail

```leash,fragment
on fail {
  [retry [<N>] [in place]]
  [escalate to <agent>] ...
  [notify <role> "<message>"] ...
  [ask <role> "<message>" { retry | provide | abort } | skip | abort]
}
on fail <kind>[, <kind>] { [retry <N | unlimited> [in place] [for <duration>]] [backoff <duration> [by <N> | plus <duration>] [up to <duration>] [jitter [equal | full | decorrelated | <duration> to <duration>]]] [wait [<duration>]] [notify ...] [ask ... | skip | abort] }
on fail as <a policy with a name>
```

**Meaning.** What happens when a task fails (its attempts are refused, or its
model fails). A tool that fails is told to the agent, which goes on, unless a section for
that [kind of failure](#failure-kinds) ends the attempt. It is written in a workflow, a task or an agent. A
task plays the nearest: its own, else its agent's, else the workflows' around
it, the nearest first. Actions are written in the order they are played:
`retry`, then any `escalate to`, then the `notify`s, then one `ask`, `skip` or
`abort`. `skip` goes on without the step, whose result is then `none`. Any other order is refused. `then` between actions is optional. An
`on fail` must tell or ask someone. With no `on fail` anywhere, the engine's
own holds: `retry 2`, then the run fails and whoever started it is told. A
[call](#call) takes one of its own, which ends with `abort` or `skip`.

`retry 2 in place` has the agent mend a refused result in the same conversation, with all that its tools answered
still before it; without the two words, the next attempt is a new conversation, told what was refused. It is for a result: in the
plain `on fail`, or in a section for `output`.

`retry unlimited` goes on until it works, `retry for 1h` for an hour, `retry 5 for 1h` five times and an hour at the most. They stand in a section for a kind, and say how long they wait: `on fail
transient { retry unlimited backoff 2s up to 5m }`.

`on fail as patient` stands for all that the [policy of that name](#failures) says.

In the `ask` of an `on fail`, the person chooses: `retry` (one more attempt),
`provide` (they supply the result, held to the same `ensure`s) or `abort`.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  on fail {
    retry 2
    ask owner "The note for {name} is not getting there" { retry | provide | abort }
  }
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name)
    on fail { retry 1 then notify owner "Draft failed for {name}" then abort }
  }
  return note
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)

### Failure kinds

```leash,fragment
on fail transient { retry 3 backoff 2s }
on fail auth { ask <role> "<message>" { retry | abort } }
on fail quota { wait 1h  retry }
on fail validation, capability { notify <role> "{failed_tool}: {failure_reason}"  abort }
on fail [<kind>] when <yes or no> { retry 5 backoff 200ms jitter }
```

**Meaning.** Every failure of a tool or a model is read into one of nine
kinds; `on fail <kind>` says what each does. Any other name after `on fail`
is refused.

| Kind | What it is | Read from |
|---|---|---|
| `transient` | passing: later it works | 408, 425, 5xx, a timeout, a dropped connection |
| `auth` | the credential is missing, expired or refused | 401, 403, 407; a sign-in turned down (`invalid_client`, `invalid_grant`) |
| `quota` | a limit is reached; room later | 402, 429, "rate limit"; a 402 that names a price is `validation` |
| `validation` | the call was malformed | 400, 409, 413, 415, 422 |
| `capability` | the tool cannot do this | 404, 405, 410, 501 |
| `unavailable` | the tool's server is not there (a refused connection plays the section for `transient` where there is none for `unavailable`) | "not connected", a refused connection |
| `output` | the model's result was refused (type or `ensure`) | the engine |
| `declined` | the model will not do it | the provider's `refusal`, or its filter |
| `other` | none of these (a shut gate, a person's no, a policy limit) | |

- A section for a kind is written beside the plain `on fail`, in any order;
  several kinds may share one. A kind is written once per level.
- `when` holds a section for the failures its condition is true of
  (`on fail transient when failure_reason.contains("deadlock") { … }`); it reads what the
  messages read, and is asked before the sections with none.
- Its order: `retry n` (with `backoff 2s`, doubled each time, an hour at most, or `backoff 2s up to 30s`; `backoff 2s by 3`, three times
  as long each time; `backoff 2s plus 5s`, five seconds longer each time; `backoff 2s jitter` takes up to
  half off each, differently in each run; `jitter 1s to 5s` adds so much), `wait 1h` (or
  `wait` alone: as long as the service asked), then `notify`, then one `ask`
  or `abort`. `escalate to` belongs to the plain block. `wait` and `backoff`
  are refused for `output`.
- A section that says only how to try again leaves the end to the plain `on fail`: past its
  retries, that one's `escalate to`, `notify`, `ask`, `abort` or `skip` is played.
- Levels are read nearest first. A level with a section for the kind plays
  it; a level with only a plain `on fail` plays that, and stops there.
- In the messages: `failure` (the kind), `source` (the tool set or provider),
  `failed_tool`, `failure_status`, `failure_code`, `failure_title`, `failure_step`, `failure_path`, `failure_at`, `failure_reason`.

**Example.**

```leash
use roles { owner }

agent clerk { provider: local  model: hub::text::qwen_0_5b }

api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool find(email: Text) -> Text  get "/contacts/{email}"  "Find a contact."
}

main(email: Text = "ana@nord.example") {
  agent: clerk
  on fail transient { retry 3 backoff 2s }
  on fail auth      { ask owner "Reconnect {source}" { retry | abort } }
  on fail quota     { wait 1h  retry }
  on fail validation, capability { notify owner "{failed_tool}: {failure_reason}"  abort }
  on fail { retry 2  notify owner "The lookup failed"  abort }
  who: Text = task look {
    goal:  "Find the contact {email} with find and give their name"
    tools: [find]
    ensure who.words >= 1
  }
  return who
}
```

[SPEC §7, Failure kinds](https://github.com/nooticr/leash/blob/main/SPEC.md#failure-kinds-on-fail-by-kind)

### escalate to

```leash,fragment
on fail { [retry <N>]  escalate to <agent>[(<values>)]  ...  notify <role> "..."  abort }
```

**Meaning.** Once the task's agent is out of attempts, the task goes to the
named agent with everything refused so far. That agent has as many attempts,
unless it has an `on fail` of its own, which is then played from there.
Several may be written, each the next one up. A person's no or a shut gate
ends the task without going up. An agent that escalates to itself, or agents
that hand a task round in a ring, are refused.

**Example.**

```leash
use roles { owner }

agent small { provider: local  model: hub::text::qwen_0_5b }
agent big   { provider: local  model: hub::text::qwen3_4b }

main(text: Text = "Leash runs agents and holds them to checks.") {
  agent: small
  on fail {
    retry 1
    escalate to big
    notify owner "Neither model could summarise the text"
    abort
  }
  summary: Text = task sum {
    goal: "One sentence of at most twelve words that sums up: {text}"
    ensure summary.words <= 12
  }
  return summary
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks), [SPEC §2, An agent's own on fail](https://github.com/nooticr/leash/blob/main/SPEC.md#an-agents-own-on-fail)

### failures

```leash,fragment
[public] failures <name> {
  on fail [<kind>, ...] [when <condition>] { <actions> } ...
}
```

**Meaning.** What is done about failures, said once at the top of a file and used by name: `on fail as <name>` stands wherever an `on fail` does, and
means what the policy says as if it were written there. What the place says itself, written before it, holds first: for the kinds it has a section of, and for every failure
where it has a plain `on fail`. `leash check` warns of a policy that nothing uses.

**Example.**

```leash
use roles { owner }

failures patient {
  on fail transient { retry 5 backoff 2s up to 1m jitter }
  on fail { notify owner "{failed_tool}: {failure_reason}"  abort }
}

api shop {
  url: "https://shop.example"
  tool stock(item: Text) -> Int get "/stock/{item}" "How many are left."
}

main(item: Text = "lamp") -> Int {
  call stock(item: item) -> left: Int { on fail as patient }
  return left
}
```

[SPEC §7, Failure kinds](https://github.com/nooticr/leash/blob/main/SPEC.md#failure-kinds-on-fail-by-kind)

### oauth, basic, digest, aws, oci

```leash,fragment
[public] oauth <name> { ... [documents: ["<host>" ...]] }
[public] basic <name> { user: <VARIABLE> | "<name>"  password: <VARIABLE>  [documents: ["<host>" ...]] }
[public] digest <name> { user: <VARIABLE> | "<name>"  password: <VARIABLE>  [documents: ["<host>" ...]] }
[public] aws <name> { id: <VARIABLE>  secret: <VARIABLE> ... [documents: ["<host>" ...]] }
[public] oci <name> { tenancy: ...  user: ...  fingerprint: ...  key: <VARIABLE>  [documents: ["<host>" ...]] }
```

**Meaning.** How one signs in to a service, said once at the top of a file for every [`api`](#api), [`tools`](#tools) and [`agent`](#agent) that names it: `oauth: <name>`, `basic: <name>`,
`digest: <name>`, `aws: <name>`, `oci: <name>`. The braces hold what they hold in an `api`. With `account: per person`, the `api`s that share a sign-in share each person's account, and `connect <name> for …`
asks for it. An [`events`](#events) block may name one too. `documents:` are the hosts whose documents (a schema, an OpenAPI document, a prompt) [`leash fetch`](ch13-04-documents.md) reads signed in this way. `leash check` warns of one that nothing uses.

**Example.**

```leash
use roles { owner }

basic shop { user: "shop-17"  password: SHOP_PASSWORD }

api stock {
  url: "https://stock.example.com"
  basic: shop
  tool left(item: Text) -> Int get "/left/{item}" "How many are left."
}
api prices {
  url: "https://prices.example.com"
  basic: shop
  tool price(item: Text) -> Number get "/{item}" "What it costs."
}

main(item: Text = "lamp") -> Text {
  call left(item: item) -> left: Int
  call price(item: item) -> price: Number
  return "{left} at {price}"
}
```

[SPEC §3, A sign-in with a name](https://github.com/nooticr/leash/blob/main/SPEC.md#a-sign-in-with-a-name)

### tls

```leash,fragment
tls <name> {
  hosts: ["<host>" | "*.<domain>", ...]
  [cert: <VARIABLE> | "<file>"  key: <VARIABLE>]
  [ca: <VARIABLE> | "<file>"]
}
```

**Meaning.** For what the program sends to these hosts: the certificate it shows (`cert`, with its private `key`), and the authority whose word is taken for theirs
(`ca`), in place of the machine's. Each is PEM: a variable that holds it or the path of its file, or a file beside the program. A key is a variable, always. It holds for an [`api`](#api), a
[tool server](#tools), a model, a sign-in, a database ([`db`](#db)) and a broker of [`events`](#events). Refused: a host in two blocks, `*` alone, an `http://` address at one of the hosts, and a host that no address of the program is at.

**Example.**

```leash
tls bank {
  hosts: ["api.bank.example"]
  cert: BANK_CERT
  key:  BANK_KEY
}

api accounts {
  url: "https://api.bank.example"
  tool holder(iban: Text) -> Text reads get "/accounts/{iban}/holder" "Whose account it is."
}

main(iban: Text = "DE02120300000000202051") -> Text {
  call holder(iban: iban) -> who: Text
  return who
}
```

[SPEC §3, A certificate of one's own](https://github.com/nooticr/leash/blob/main/SPEC.md#a-certificate-of-ones-own-tls)

### Hook actions

| Action | Where | Meaning |
|---|---|---|
| `log <word>` | any hook but `on fail` | a line on the journal |
| `notify <role> ["<message>"]` | any hook | tell the people of a role |
| `call <handler>` | any hook but `on fail` | POST to a [handler](#handlers) |
| `emit <signal>(<value>)` | any hook of a workflow but `on fail` and `on cancel` | says a [signal](#signal) |
| `retry [N]` | `on fail` | N more attempts (one if no number) |
| `retry [N] for <duration>` | `on fail <kind>` | as many as begin within so long |
| `backoff <duration> [by <N> \| plus <duration>]` | `on fail <kind>` | wait before each retry, doubled each time, `N` times as long, or so much longer |
| `wait [<duration>]` | `on fail <kind>` | hold the work before each retry |
| `escalate to <agent>` | plain `on fail` | hand the task to another agent |
| `ask <role> "<message>" { retry \| provide \| abort }` | `on fail` | a person decides |
| `abort` | `on fail`, an `ask` timeout | stop: the task fails |
| `then` | anywhere between actions | optional, for reading |

**Meaning.** A hook's message may name anything the workflow that says it reads or makes, also while a workflow it runs is played;
what is not there yet shows as `{?}`. A name nothing bears is refused, with
the closest one.

**Example.**

```leash
use roles { owner }

handlers app { url: "https://my-app.example/hooks"  use: [alert_ops] }

main {
  before task { log audit }
  on error { notify owner "The run failed"  call alert_ops }
  say "nothing to do"
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)

### before and after

```leash,fragment
before <task | workflow> { <actions> }
after <task | workflow> { <actions> }
```

**Meaning.** Hooks that observe: played before or after each task inside the
workflow, or the workflow itself. They hold for everything the workflow
contains. They change nothing in the run.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  before task    { log audit }
  after workflow { notify owner "Finished the note for {name}" }
  return task "One welcome sentence to {name}"
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)

### around

```leash,fragment
around <kind>[, <kind>...] [when <condition>] {
  <steps>
  proceed
  <steps>
}
```

**Meaning.** Steps played before and after each step of these kinds. `proceed` is the step itself. In a workflow it is for the steps written there; at the top of the program, for those of every workflow but the ones it runs itself.

- The kinds: `task`, `call`, `run`, `spawn`, `ask`, `wait`, `emit`, `say`, `notify`, `post`, `let`, `if`, `match`, `fail`, `for`, `repeat`, `try`, `race`, `parallel`, `listen`, `stages`, `follow`, `hold`, and `step` for any.
- `when` reads `step.kind`, `step.name` and `step.given`, and in a workflow its inputs. What it says of the kind and the name is worked out as the program is read, and the rest is asked in the run, before the step: `when step.name == "shop.pay" && step.given.amount > 100`.
- The steps read `step.kind`, `step.name`, `step.given` (its inputs by name; `step.given.at("sku")` reads it as a `Json`, for steps whose inputs differ) and, after `proceed`, `step.output`; in a workflow, its inputs too.
- `step.given` of a `fail` is `{ reason, kind, code, title }`. `step.output` of a `let` is its value; of an `if` and a `match`, what they yield. `{step.output ?? "-"}` may stand around steps that give nothing and ones that do, whatever its type.
- They are a `call`, a `run`, a `let`, a `say`, a `notify`, an `emit`, a `post`, a `wait`, an `if`, a `match`, a `try`, an `ensure`, a `fail`, or a step that keeps something. A task, a question or a loop goes in a workflow that is `run`.
- Of several, the first one written is the outermost.
- If a step before `proceed` fails, the step is not played. If the step fails, what stands after `proceed` is not.
- The tools an agent calls in its turns are no steps of the program: [gate](#gate) and [policy](#policy) hold those.

**Example.**

```leash
use roles { owner }

tools shop { url: "https://shop.example/mcp"  tool reserve(item: Text) -> Text once "Reserves" }

main(item: Text = "lamp") -> Text {
  around call {
    let begun = now()
    proceed
    say "{step.name}, asked for at {begun}, gave {step.output}"
  }
  call reserve(item: item) -> reference: Text
  return reference
}
```

See [Steps around each step](ch10-01-on-fail.md#steps-around-each-step-around).
[SPEC §7, Steps around each step of a kind](https://github.com/nooticr/leash/blob/main/SPEC.md#steps-around-each-step-of-a-kind-around)

### on event

```leash,fragment
on event <event name> { <actions> }
```

**Meaning.** Listens to what happens inside the workflow, by the journal's
event names: `task.done`, `task.attempt_failed`, `task.failed`,
`ensure.failed`, `ensure.passed`, `should.asked`, `should.unmet`, `judge.voted`, `judge.sampled`, `candidate.dropped`, `candidate.picked`, `output.rejected`, `output.fixed`, `output.taken`,
`turn.asked` (a model is asked), `agent.turn` (it has answered), `tool.called`, `tools.together`, `tool.denied`, `context.trimmed`, `context.summed`, `task.reused`, `gate.blocked`, `notify.sent`, `branch.taken`, `fail.given`
`queue.aside` (an item failed for the last time), `item.failed`, `tries.spent` (a `try` gave up) and others. It does not see the run begin or end (use `before workflow`,
`on finalize`, `on error`, `on cancel`). An event that does not exist is
refused.

**Example.**

```leash
agent writer { provider: local  model: hub::text::qwen_0_5b }

handlers app { url: "https://my-app.example/hooks"  use: [on_task_done] }

main(name: Text = "Ana") {
  agent: writer
  on event task.done { call on_task_done }
  return task "One welcome sentence to {name}"
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)

### on error, on finalize, on cancel

```leash,fragment
on error    { <actions> }
on finalize { <actions> }
on cancel   { <log | notify | call> }
```

**Meaning.** Hooks at the end of the workflow that declares them (not the
workflows inside it).

- `on error`: the workflow ends failed. It observes the failure; it does not
  turn it into a success. Its messages read `failure` and `failure_reason`.
- `on finalize`: the workflow ends, done, failed or stopped. Its messages read `failure_reason` and `stopped`.
- `on cancel`: the run was told to stop while this workflow was under way.
  It holds only `log`, `notify` and `call`, and its messages read `failure_reason`, the reason given. `on finalize` plays after it;
  `on error` does not.

`on error` and `on finalize` do not fire while the workflow waits for a
person or a time; the run has not ended.

**Example.**

```leash
use roles { owner }

handlers app { url: "https://my-app.example/hooks"  use: [archive_run, release_seat] }

main {
  on error    { notify owner "Failed" }
  on finalize { call archive_run }
  on cancel   { log stopped  call release_seat }
  say "working"
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)

### gate

```leash,fragment
gate tool_call <set>.<tool or *> { require <condition> }
```

**Meaning.** A condition every matching tool call must meet, read at the
moment of the call. A call that does not meet it is refused to the agent
(`gate.blocked`), and the task fails on it at once, with no retry. In a
workflow it holds for everything inside; in the [policy](#policy), for every
run. A gate that matches no declared tool is refused.

**Example.**

```leash
use roles { owner }
use context { quota }

agent writer { provider: local  model: hub::text::qwen_0_5b }

tools mail {
  url: "https://tools.example/mcp"
  tool send(to: Text, text: Text) -> Text once   "Send a mail."
}

main(to: Text = "ana@nord.example") {
  agent: writer
  gate tool_call mail.* { require quota.week < 400 }
  sent: Text = task write {
    goal:  "Write and send, with send, a two-line welcome to {to}"
    tools: [send]
    ensure sent.exists
  }
  return sent
}
```

[SPEC §7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks), [SPEC §8, The policy](https://github.com/nooticr/leash/blob/main/SPEC.md#the-policy-what-holds-for-every-run)

## People and access

### use roles and use context

```leash,fragment
use roles { <role>, ... }
use context { <name>[: <type>], ... }
```

**Meaning.** `use roles` declares the kinds of people the program knows. A
role that is not declared is refused wherever it is named. `use context`
declares values given when a run starts (`leash run --context JSON`, or
`context` in `POST /runs`), read by name. With a type (`use context { quota: Int, note: Text? }`), what is
given is held to it before the run begins, one that is missing and is no `?` is refused by name, and the compiler
knows the type. Without one it is not known before the run. A workflow that reads context cannot be scheduled or exposed.

**Example.**

```leash
use roles { owner, admin, member }
use context { quota }

main {
  say "this week: {quota.week}"
}
```

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), [SPEC §8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)

### access

```leash,fragment
access {
  run:    [<role>, ...]
  watch:  [<role>, ...]
  decide: [<role>, ...]
  [answer <question>: [<role>, ...]]
  [cancel: [...]] [pause: [...]] [tell: [...]] [fork: [...]]
  [pass: [...]] [release: [...]] [suspend: [...]] [offered: [...]] [taken: [...]]
}
```

**Meaning.** Who may start the workflow (`run`), follow it (`watch`), and
decide in it (`decide`): answer what a policy or a failure asks where neither names a role, be
told what is notified, speak to its agents. An `ask` step names whom it asks itself. `leash run` starts as the first role that
may run the workflow, unless `--as` says who. A nested workflow may narrow
its parent's access, never widen it. A workflow that runs another cannot be
started by a role the other does not allow. `answer finalise: [director]` says who may answer the question `finalise`, whoever it is put to: the others it is for
see it, take it and prepare it, and are refused when they answer ([Who may answer](ch11-08-people.md#who-may-answer-answer-finalise)).

No `watch` is no secret: whoever the server lets in may then look at a run in any role, with its questions and whom they are put to. Say
`watch` for one that is not everybody's to read: it is for the roles named, and for those who may run it or decide in it.

The rest is said where it differs. `cancel`, `pause` and `fork`: who may stop a run, hold it up and
begin again from a point of it, instead of those who may run it or decide in it. `tell`: who may speak to its agents, instead of those who decide (or, where nobody is said to, who may run it). `pass`: who hands a question on, instead of whoever has it (`holder`, in that list, is them).
`release`: who takes it out of somebody's hands, instead of the others it is for. `suspend`: who may stop and restart the time of any question, whether it says `suspend up to` or not.
`offered` and `taken`: who sees, on their [worklist](ch11-08-people.md#who-sees-it-and-who-may-meddle), the questions nobody has taken, and those in
somebody's hands, beside those they are for.

**Example.**

```leash
use roles { owner, admin, member }

main {
  access {
    run:    [owner, admin]
    watch:  [owner, admin, member]
    decide: [owner]
  }
  ask owner -> ok: Approval { label: "Go ahead?" }
  return "approved"
}
```

[SPEC §8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)

### autonomy

```leash,fragment
autonomy: auto | notify | ask
```

**Meaning.** In a task, or in a workflow, for each of its tasks. A `call` step
is no task: what holds it is `approve tool_call` in the [policy](#policy), or
an `ask` before it.

| Value | Meaning |
|---|---|
| `auto` | runs and goes on |
| `notify` | runs, goes on, and tells those who decide |
| `ask` | waits for a person's approval before running |

A nested workflow's autonomy cannot be looser than its parent's. `notify`
and `ask` need someone to tell: an `access { decide: [...] }`.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  autonomy: ask
  access { decide: [owner] }
  return task "One welcome sentence to {name}"
}
```

[SPEC §8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)

### policy

```leash,fragment
policy {
  approve tool_call <pattern> by <role> [timeout <duration>]
  gate tool_call <pattern> { require <condition> }
  rule <name> for <target> { ... }         // see Rules the owner can adjust
  limit tool_call <pattern> to <N>
  limit total <set>.<tool>.<input> to <N>
  limit turns <N>
  limit tokens [input | output] <N> [per run]
  limit money "<amount>" <CURRENCY> [per day]
  limit rounds <N | unlimited>
  limit steps <N | unlimited>
  limit depth <N | unlimited>
  tools verified only
  retries idempotent only
  keep journals <duration>
  keep journals last <N>
  migrate waiting runs <auto | ask | never> [for <workflow>, ...]
  keep notes <duration>
  keep carried <duration>
  redact <emails | phones | cards | ibans | ssns>, ... after <duration>
  sign journals with <VARIABLE>
  mask <kinds> before model                 // see Data in flight
  deny <kinds> to model <*|agent|local>
  deny <kinds> to tool <pattern>
  allow <kinds> to model <...> | tool <pattern>
  egress allow [<host>, ...]                // see egress
  egress deny private
}
```

**Meaning.** What holds for every workflow and task of every run, whatever
they say. A program has one policy; imported files add their lines to it.

| Line | Meaning |
|---|---|
| `approve tool_call mail.* by owner timeout 24h` | no such call goes out before a person of that role says yes to that very call; no answer in time is a no |
| `gate tool_call …` | a condition on every matching call, reading context and team metrics |
| `limit tool_call x.* to 20` | calls per run; the one too many is refused |
| `limit total shop.refund.cents to 50000` | the sum of one `Int` input over a run's calls |
| `limit turns 300` | model turns per run |
| `limit tokens input 200000`, `limit tokens output 20000`, `limit tokens 250000` | tokens the models of a run read, write, or both; counted from the journal, looked at before each turn |
| `limit money "2.00" USD` | money per run; `per day` for every run together. Every agent needs a `price` |
| `limit rounds`, `limit steps`, `limit depth` | rounds of a `repeat until`, signals of a `listen`, `stages` gone through, expressions per evaluation, `fn` calls open at once |
| `tools verified only` | every tool needs a contract with `describe` and `output`, a test that calls it, and a lock entry for MCP tools |
| `retries idempotent only` | a task that can be tried again (an `on fail`, the engine's own retries, a crash) is offered no tool that acts unless it is `once` (see [once](#once)) |
| `keep journals 90d` | a finished run's journal is deleted this long after its last line |
| `keep journals last 1000` | the newest so many finished runs of each workflow are kept, in each tenant's folder, and the older deleted (looked at once an hour, and by `leash prune`) |
| `keep notes 180d`, `keep carried 30d` | the same for notes and closed queue items |
| `migrate waiting runs auto` | when a new version is deployed, every waiting run the compiler proves can go on in it is moved (`ask`: proposed to the owner, who approves with `leash versions migrate --approve yes`; `never`: left as it is, the default). `for a, b` limits the line to those workflows. Each move is a `run.migrated` line with its proof; the engine says the signal `version_deployed` (type `VersionDeployed`: `member`, `plan`, `previous`, `policy`, `moved`, `stayed`, `proposed`, `reasons`) once per deployment, to workflows that `on signal version_deployed` |
| `redact emails, cards after 7d` | these kinds of data are scrubbed from finished runs once this old |
| `sign journals with JOURNAL_KEY` | every journal line is signed (Ed25519) with the key in that variable (64 hex characters: `openssl rand -hex 32`); a run is refused without it. Journals are always chained; `leash audit --verify` checks both |

Each line can also be written as a sentence, which means the same:
`owner approves mail.* within 24h`, `at most 20 calls to mail.*`,
`at most 50000 in total for shop.refund.cents`, `at most 300 turns`,
`at most 200000 input tokens`, `at most 2.00 USD`, `at most 20.00 USD per day`, `at most 5000 rounds`,
`only verified tools`.

A line that could never apply (a tool or role that does not exist, a currency
no agent is priced in) is refused.

A changed policy can be put to the journals of runs that already happened
before it is adopted: `leash policy check new/ --against runs/` says which of
their calls it would now refuse, ask a person about, notify or let through,
against what happened, calling no model and no tool (`--format json` for a
pipeline); each task is put to the `autonomy` it would have now, and `limit
money … per day` is replayed over the runs given. See [SPEC §8, What a policy would have done](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-policy-would-have-done-leash-policy-check).
`sign journals with KEY` signs every journal line, and `leash audit <program>
<journal> --verify` shows the first line edited, removed or added ([SPEC §11, A
journal that shows when it was edited](https://github.com/nooticr/leash/blob/main/SPEC.md#a-journal-that-shows-when-it-was-edited)).

**Example.**

```leash
use roles { owner }

agent writer {
  provider: local
  model:    hub::text::qwen_0_5b
  price { input: "0.10" output: "0.40" currency: USD }
}

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool refund(order: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order."
}

policy {
  approve tool_call shop.refund by owner timeout 24h
  limit tool_call shop.* to 20
  limit total shop.refund.cents to 50000
  limit turns 300
  limit tokens input 200000
  at most 20000 output tokens
  limit money "2.00" USD
  at most 20.00 USD per day
  limit rounds 5000
  keep journals 90d
  redact emails, cards after 7d
}

main(order: Text = "A-17") {
  agent: writer
  on fail { retry 1  notify owner "No refund for {order}"  abort }
  receipt: Text = task pay {
    goal:  "Refund order {order} for 1500 cents with refund"
    tools: [refund]
    ensure receipt.exists
  }
  return receipt
}
```

[SPEC §8, The policy](https://github.com/nooticr/leash/blob/main/SPEC.md#the-policy-what-holds-for-every-run), [SPEC §3, What the engine fetches, sends and keeps](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-engine-fetches-sends-and-keeps)

### Rules the owner can adjust

```leash,fragment
policy {
  rule <name> for <target> {
    [always] <level> [for <tools>] when <condition> [even untrusted] [, else <role> after <duration>] [, timeout <duration> [skip "<why>"]] [, refused skip ["<words>"]] [, queued [as asked]]
    [always] <level> for <tools> ...
    ...
    <level> otherwise [even untrusted] ...
    <role> may change it up to <level> [in one run] [for <tools>] [when <condition>] [even untrusted]
    ...
  }
}
```

`<target>` is a tool, `set.*`, a list `[a.x, b.*]`, `every action` (every
tool that acts) or `every action in [set, ...]`. `<tools>` is a tool, a
pattern or a list.

`<level>` is `auto`, `notify`, `ask <role>` or `never`, from the loosest to
the strictest. A step: `propose rule <name> <level> [when <condition>]
because "<why>"`.

**Meaning.** For each call to the tools `<pattern>` names (a tool, or
`set.*`), the first arm whose condition holds says how far the agent goes
alone. A condition reads the call's arguments by name, as a `require` does.

| Level | Meaning |
|---|---|
| `auto` | the call is made |
| `notify` | the call is made, and the workflow's `decide` roles are told |
| `ask owner` | as `approve`: a person of that role says yes to this very call first; no model is called while the run waits; a no fails the attempt, which a plain `retry` does not play again (`on fail other { retry 1 }` does), or, with `refused skip`, is told to the agent, which goes on |
| `never` | the call is refused, as by a shut gate, and the attempt that made it fails: a plain `retry` does not play it again, `on fail other { retry 1 }` does. Where a person set the level and the rule says `refused skip`, the agent is told instead, with their reason, and goes on |

The last arm is `otherwise`. A `may change` line says which role may loosen
the rule while the program runs, how far, and for which calls; anything else
can only be tightened, and what the code says `never` to stays `never`. With
`in one run`, the line is a bound on `approve --always run` alone. The
setting is kept on the board beside the runs, versioned, with its history:
`leash rules <program>` shows it, `leash rules <program> set <rule> <level>
[when <condition>] --as ROLE [--reason TEXT]` and `… reset <rule> --as ROLE`
change it (`GET /rules`, `POST /rules/{name}` on the server). A change
counts from the next call; the level each call went at is on the journal
(`rule.applied`), so a run played again never reads the setting. A setting
looser than the code allows is held to the ceiling call by call; a change
beyond any ceiling the role has is refused, naming the ceiling.

**Many tools, scopes, clients.** An arm or a bound with `for <tools>`
speaks of those tools only. `always` keeps an arm's level against every
setting. An `ask` arm's backup and timeout work as on `approve` and belong to
the arm the code decides the call by. A setting speaks of every call or of a
scope: `for <name>` (a tool, set, agent or workflow, read by its name), `for
tool|set|agent|workflow <name>`, or several joined by `and`. The most
specific setting that speaks of a call decides (tool, then set; then
workflow, then agent; the last written among equals), held to the code's
bounds. `leash rules <program> set <rule> <level> [for <scope>] [when
<condition>]`, `… reset <rule> [for <scope>]`; `POST /rules/{name}` takes
`"for": "<scope words>"` or `"scope": {"tool"?, "set"?, "agent"?,
"workflow"?}` (an unknown scope is a `422`). `GET /rules` lists, for each
rule, every scope it can be set for with what holds there (`now`, `from`,
`set_by`, `set_at`), what the code says there and what each role may set.
Settings are on the tenant's board. `approve always` on a rule over several
tools sets the tool asked about.

**Untrusted text.** A rule of the program's policy that asks a person of
every call to a tool (no arm for it looser than `ask`) is a way out for
untrusted text, as `approve` is; so is one whose looser arms each end with
`even untrusted` (`auto otherwise even untrusted`), beside an arm that asks. A bound that lets a role loosen such calls
to `auto` or `notify` is refused unless it ends with `even untrusted`; with
it, each call that goes out on such a setting, or such an arm, carries `untrusted: true` on
its `rule.applied` line, with `scope`, `set_by`, `set_at` and `version`.

The strictest line wins: a rule, `approve`, a `gate` and a limit must each
let a call through. Answering a rule's question with `leash answer RUN ID
approve --always [--when COND]` lets this call through and sets the rule to
`auto` for calls like it (the same arm, and the `when`), if the person's role
may loosen it that far; `reject --always` sets `never`. `--always run` does the
same for the rest of this run only: it is on its journal, and sets nothing. Either way,
questions already open in the run about calls like it get the same answer. A `propose rule`
step asks the roles of the `may change` lines; only a yes sets the rule.

The compiler refuses a rule with no `otherwise`, an arm after it, a role not
in `use roles`, a condition that reads what the tool does not take, a ceiling
of `never`, a ceiling no looser than the arms, and a ceiling that reaches the
calls the code says `never` to; an arm or bound `for` a tool the rule does
not speak of, `always auto`, a backup or timeout on an arm that does not ask,
`even untrusted` on a ceiling or an arm of `ask`, or in a rule that asks nobody. In a test: `rule refunds set auto
[for <scope>] [as owner] [when cents <= 10000]`, `rule refunds reset [for
<scope>]`, `answer t with approve always`, `answer t with approve always this run`,
and `expect rule refunds notify` (the level of the last call the rule
weighed).

**Example.**

```leash
use roles { owner, clerk }

agent desk { provider: local  model: hub::text::qwen_0_5b }

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool refund(order: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order, in cents."
}

policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000
    notify     when cents <= 10000
    ask owner  when cents <= 50000
    never      otherwise
    owner may change it up to auto when cents <= 20000
  }
}

main(order: Text = "A-17", cents: Int = 1500) {
  agent: desk
  access { run: [owner, clerk]  decide: [owner] }
  receipt: Text = task pay {
    goal:  "Refund order {order} for {cents} cents with refund"
    tools: [refund]
    ensure receipt.exists
  }
  propose rule refunds auto when cents <= 5000 because "small refunds have all gone well"
  return receipt
}

test "a small refund goes alone" {
  run main(cents: 1500) as clerk
  task pay calls refund(order: "A-17", cents: 1500) returns "refunded"
  tool refund returns "ok"
  answer propose_refunds with reject
  expect done
  expect rule refunds auto
}
```

[SPEC §8, Rules the owner can adjust](https://github.com/nooticr/leash/blob/main/SPEC.md#rules-the-owner-can-adjust)

### Policy for one agent

```leash,fragment
policy for <agent> {
  allow tools [<pattern>, ...]
  deny tools <pattern>, ...
  approve tool_call <pattern> by <role> ...
  gate tool_call <pattern> { require <condition> }
  limit ...
  rule <name> for <pattern> { ... }
}
```

**Meaning.** What holds for one agent, on top of the program's own `policy`.
The effective rule for a call is both together, the strictest of each; a
policy for an agent can only tighten. It holds for the agent and for every
agent that starts from it (`agent b from a`): `b` has `a`'s policy and its
own, and a limit in `a`'s block is one counter they share.

| Line | Meaning |
|---|---|
| `allow tools [crm.find, mail.draft]` | every tool it does not name is `never` for this agent (the engine's `calc` is `leash.calc`). Several lines each hold |
| `deny tools mail.send, shop.*` | `never`; a `deny` beats an `allow` |
| `approve`, `gate`, `limit`, `rule` | as in the program's policy, for this agent's calls and turns. `limit` takes `per`, see [Limits over time and by key](#limits-over-time-and-by-key) |

The compiler follows every agent a task may be performed by (the one it
names, every agent an `Agent` value may hold, every agent an `escalate to`
may hand the task up to) and refuses a task offered a tool that one of them
is denied. `leash check` prints the matrix of what each agent may do with each
tool, `auto`, `notify`, `ask finance`, or `never`; `leash policy show
<program>` prints it always. A call by an agent with a policy writes
`policy.applied` on the journal, read back when the run is played again.

**Example.**

```leash
use roles { owner, finance }

agent care {
  provider: local
  model:    hub::text::qwen_0_5b
}

agent billing {
  provider: local
  model:    hub::text::qwen_0_5b
}

api crm {
  url: "https://crm.example/api"
  tool find(email: Text) -> Text get "/contacts/{email}" "Find a contact."
}

api mail {
  url: "https://mail.example/api"
  tool draft(to: Text, text: Text) -> Text post "/drafts" "Write a draft."
  tool send(to: Text, text: Text) -> Text post "/mail" "Send a message."
}

policy {
  limit tool_call mail.send to 40 per hour
}

policy for care {
  allow tools [crm.find, mail.draft]
}

policy for billing {
  deny tools mail.send
  approve tool_call crm.find by finance
}

main(email: Text = "ana@example.com") {
  agent: care
  on fail { retry 1  notify owner "No draft for {email}"  abort }
  text: Text = task draft {
    goal:  "Find {email} and write a draft"
    tools: [find, draft]
    ensure text.exists
  }
  return text
}
```

[SPEC §8, Policy for one agent](https://github.com/nooticr/leash/blob/main/SPEC.md#policy-for-one-agent)

### Limits over time and by key

```leash,fragment
policy {
  limit tool_call <pattern> to <N> per <window> [per <name>(<input>)] [for <agent>]
  limit total <set>.<tool>.<input> to <N> per <window> [per <name>(<input>)]
  limit money "<amount>" <CURRENCY> per <window> [for <agent>]
  limit turns <N> per <window>
  <a limit per window> else wait
}
```

`<window>` is `hour`, `day`, `week`, `month`, or a duration: `30d`, `12h`;
`sliding hour`, `sliding day`, `sliding week` or `sliding <duration>` for the
time just before each call. A slice of the clock is a minute at least, and a sliding window a second:
`5 per sliding 1s else wait` is five calls a second, for all the runs together.

**Meaning.** A limit over a fixed slice of time, counted for every run of the
program together, and, with `per name(input)`, for each value of one input
of the call (`per customer(to)`). Without `per` it is for the run, as ever;
`limit money ... per day` with no agent is the program's day, as ever.

| Line | Meaning |
|---|---|
| `limit tool_call mail.send to 40 per hour` | at most 40 calls an hour |
| `limit tool_call mail.send to 3 per day per customer(to)` | at most 3 to each address a day (`to` is an input of the call; `customer` is its name) |
| `limit total shop.refund.cents to 50000 per 30d per customer(customer_id)` | at most 500.00 refunded to one customer in 30 days |
| `limit money "300.00" USD per month for support` | what `support` (and the agents that start from it) spends; each needs a `price` |
| `limit turns 200 per hour` | model turns an hour |
| `limit tool_call mail.send to 40 per sliding hour` | at most 40 in any sixty minutes: a burst at 09:59 and 10:00 is one window |
| `limit turns 60 per 1m else wait` | at most 60 a minute: the turn after them waits for the next minute |
| `limit tool_call crm.find to 5 per sliding 1s else wait` | five calls a second, and those after them in the order they came |

With `else wait`, what does not fit waits until it does, where it is
otherwise refused. Under a `sliding` window each that waits is given a moment of its own, so
they go out in the order they came, however many wait. The run is parked for a long wait, and `leash status`
says under which limit it waits. What can never fit (a single call over the
whole limit) is refused at once.

An hour begins on the hour, a day at 00:00 UTC, a week on Monday, a month on
the first; `30d` blocks are counted from 1970-01-01; a sliding window keeps each call
with its moment and lets it go as it leaves. The counters live on the
board, changed in one transaction. The moment is read from the clock once per
call and written on the journal with the decision (`limit.window`); a call
weighed again, and a run played again, read that line and neither the clock nor
the board. A call is counted by its key: made again after a refused attempt
or a crash it counts once. A limit hit is refused like any limit: `the policy
allows 3 call(s) to mail.send per day for each customer(to): ...`, a
`gate.blocked`, and the task fails on it without a retry (where the tool has already answered this attempt, the agent is told
once and may still hand in its result). A test sets the
clock with `clock "2026-03-02T10:00:00Z"`.

**Example.**

```leash
use roles { owner }

agent writer {
  provider: local
  model:    hub::text::qwen_0_5b
  price { input: "0.10" output: "0.40" currency: USD }
}

api shop {
  url: "https://api.shop.example/v1"
  tool refund(order: Text, customer: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order."
}

policy {
  limit tool_call shop.refund to 5 per hour
  limit total shop.refund.cents to 50000 per 30d per customer(customer)
  limit money "300.00" USD per month for writer
  limit turns 200 per hour
}

main(order: Text = "A-17") {
  agent: writer
  on fail { retry 1  notify owner "No refund for {order}"  abort }
  receipt: Text = task pay {
    goal:  "Refund order {order} for customer ana, 1500 cents, with refund"
    tools: [refund]
    ensure receipt.exists
  }
  return receipt
}
```

[SPEC §8, Limits over time and by key](https://github.com/nooticr/leash/blob/main/SPEC.md#limits-over-time-and-by-key)

### Separation of duties

```leash,fragment
policy {
  approve tool_call <pattern> by <role> [, not starter] [, quorum <N> of [<role>, ...]] [, else <role> after <duration>] [timeout <duration> [skip "<why>" | fail]] [, refused skip ["<words>"] | refused fail]
  gate tool_call <pattern> { require business_hours("<zone>"[, "<from>", "<to>"][, holidays: ["<YYYY-MM-DD | MM-DD>", ...]]) }
}
```

**Meaning.** Who may say yes, and who may not.

| Line | Meaning |
|---|---|
| `by finance, not starter` | the person who started the run cannot say yes to its calls |
| `quorum 2 of [finance, owner]` | two different people, each of one of those roles, must say yes; the engine asks one question for each |
| `else admin after 4h` | a question nobody answered in 4 hours may be answered by `admin` too; the journal says so once (`ask.escalated`). An `ask` step takes it as well: `ask ... else admin after 4h` |
| `timeout 24h skip "why"` | unanswered in time, an agent's call is not made and the agent goes on (`approval.skipped`, with the reason); `fail` (the default) is a no. A `call` step cannot be skipped |
| `refused skip "Offer a voucher"` | a person's no does not fail the task: the agent is told that the call was refused, the reason if one was given (`leash answer ... reject --reason`), and these words, and goes on. `refused fail` (the default) fails it |
| `business_hours("Europe/Berlin")` | true on a weekday, in that zone, from 09:00 up to 17:00 (or the hours given); read from the clock the journal holds for this call, so a run played again gets the same answer. `holidays: ["2026-04-06", "12-25"]` shuts it on those days, a date or a day of every year; no country's calendar is known |

A person is named with `--who NAME` when a run is started
(`leash run --as clerk --who ana`) and when a question is answered (`leash
answer RUN ID approve --as finance --who dana`); the server's `POST /runs`
and `POST /runs/{id}/answers` take `"who"`, and a test writes `run main() as
clerk who ana` and `answer settle with approve as finance who dana`. Without
a name the person is the role. A yes that the policy does not take (the
starter's, or a second yes from one person) is refused where it is given,
with the reason, and the engine reads the journal again before it goes on.

**Example.**

```leash
use roles { owner, finance, clerk }

agent desk { provider: http  url: "http://agent.invalid" }

api shop {
  url: "https://api.shop.example/v1"
  tool refund(order: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order, in cents."
}

policy {
  approve tool_call shop.refund by finance, not starter, quorum 2 of [finance, owner] timeout 4h
  gate tool_call shop.refund { require business_hours("Europe/Berlin") }
}

main(order: Text = "A-17") {
  agent: desk
  access { run: [owner, clerk]  decide: [owner, finance] }
  receipt: Text = task pay {
    goal:  "Refund order {order} for 1500 cents with refund"
    tools: [refund]
    ensure receipt.exists
  }
  return receipt
}

test "two people, neither the starter" {
  clock "2026-03-02T10:00:00Z"
  run main() as clerk who ana
  task pay calls refund(order: "A-17", cents: 1500) returns "refunded"
  tool refund returns "ok"
  answer pay with approve as finance who dana
  answer pay with approve as owner who omar
  expect done
}
```

[SPEC §8, Separation of duties](https://github.com/nooticr/leash/blob/main/SPEC.md#separation-of-duties-who-may-say-yes)

### Data in flight

```leash,fragment
policy {
  mask <kinds> before model [as tokens]
  deny <kinds> to model <* | agent | local>
  deny <kinds> to tool <pattern>
  allow <kinds> to model <* | agent | local>
  allow <kinds> to tool <pattern>
}
policy for <agent> { mask ... deny ... allow ... }
```

**Meaning.** What a model is sent and what a tool is given, by the detectors
`redact` has. Kinds: `emails`, `phones`, `cards`, `ibans`, `ssns` (the
singular too), `pii` for all five, `pii(email, iban)` for some, `secrets` for
the values of the machine's keys.

| Line | Meaning |
|---|---|
| `mask emails, phones before model` | each value in what a model reads is a placeholder (`[email#1]`, the same for the same value); the engine swaps the real values back in a call's arguments and in the result handed in, where the contract, the `require`s, the policy and the `ensure`s read them |
| `deny cards to model *` | a turn that would send one is not made: `data.denied`, and the attempt fails as a shut gate does. `*` is every agent, `local` the models on this machine, or an agent's name |
| `deny pii to tool web.*` | a call whose arguments hold one is not made: `tool.denied`, reason `data` |
| `allow ibans to tool bank.*` | an exception to a `deny` written in the same place; with nothing to be an exception to, the compiler refuses it |

In a `policy for <agent>`, `to model` is that agent's own; its lines only
tighten the program's. The journal keeps the masked words (`agent.turn`,
`sent`), a count (`data.masked`) and what was refused, by kind and never by
value; a run played again reads them and sends nothing. A placeholder the
model made up is not a value and the call is refused.

**Example.**

```leash
use roles { owner, clerk }

agent care { provider: http  url: "http://agent.invalid" }

type Customer { id: Text, email: Text pii(email), iban: Text pii(iban) }

api crm {
  url: "https://api.crm.example/v2"
  tool find(id: Text) -> Customer reads get "/customers/{id}" "Find a customer."
  tool add_note(id: Text, text: Text) -> Text once post "/customers/{id}/notes" "Add a note."
}

policy {
  mask emails, phones before model
  deny cards, ssns to model *
  deny pii to tool *
  allow emails to tool crm.*
}

main(id: Text = "c1") {
  agent: care
  access { run: [owner, clerk] }
  call find(id: id) -> c: Customer
  let to = c.email
  said: Text = task write {
    goal:     "Write a short note for {to} and add it to their file"
    tools:    [add_note]
    requires: [add_note]
    ensure said.contains(to)
    ensure said.words >= 3
  }
  return said
}

test "the model reads a placeholder and the file gets the address" {
  run main() as clerk
  tool find returns Customer { id: "c1", email: "ana@example.com", iban: "DE89370400440532013000" }
  task write calls add_note(id: "c1", text: "Note for [email#1]") returns "Wrote to [email#1]"
  tool add_note when text.contains("ana@example.com") returns "ok"
  expect done
  expect result.contains("ana@example.com")
  expect event data.masked in write
}
```

[SPEC §8, Data in flight](https://github.com/nooticr/leash/blob/main/SPEC.md#data-in-flight-mask-deny-allow)

## Teams, signals and work over time

### signal

```leash,fragment
signal <name>: <type> [priority <urgent|high|normal|low>] [kept <1h ... 3650d>]
```

**Meaning.** Something that can happen, and the type of what is known when it
does. A signal is emitted by [emit](#emit), by
`leash emit <program> <signal> --as <role> --value '{…}'`, or by `POST /signals`. It begins the workflows
that listen ([on signal](#on-signal)) and wakes runs that
[wait for it](#wait-for-signal). A signal nobody listens to is still on
record. `priority urgent` is what the runs it begins read in `received`. It is kept for seven days for a run that
begins to wait only then, or as long as `kept` says.

**Example.**

```leash
use roles { owner }

type Spike { day: Text, signups: Int }
signal signup_spike: Spike

workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as owner
  return "{spike.signups} people joined on {spike.day}"
}
```

[SPEC §8, A team](https://github.com/nooticr/leash/blob/main/SPEC.md#a-team-several-workflows-one-goal)

### on signal

```leash,fragment
on signal <signal> as <role> [gather <duration> [until <condition>]] [at most <N> per hour] [skip <name> when <condition>] [urgent <name> when <condition>]
on signal <signal> and <signal> ... [where <condition>] [within <duration>] as <role>
```

**Meaning.** In a workflow: each time the signal is emitted, a run of this
workflow begins, as that role, with the value as its first input (which must
have the signal's type). The other inputs need defaults.

- `skip r when …`: read first for each signal; one it holds for begins
  nothing. No model, tool or person is asked.
- `gather 2m`: signals are kept; once the first has waited two minutes, one
  run begins with the **list** (the first input is then `List<Signal>`).
- `gather 1d until batch.len >= 100`: the run begins sooner, once this holds for the list (called as the first
  input is), with the first so many that it holds for.
- `at most 6 per hour`: counts runs begun in the last hour; the rest waits
  for the next run. It needs `gather`.
- `urgent e when …`: read for each signal not skipped; one it holds for
  begins a run of its own at once (a list of one), with no window, neither
  held back nor counted by `at most`, and on record as urgent. It needs
  `gather`.
- `on signal a and b where …`: one run for one of each, as soon as the last of
  them has come. Its first inputs are the signals, in the order they are named;
  `where` says by those inputs which belong together, `within 3d` how far apart
  they may come. No signal is in two runs of the workflow. It takes none of the
  words above.

The run reads `received`, a `List<Received>`: for each signal that began
it, its `id`, the moment it `at` arrived, who emitted it (`by`) and the
`priority` its declaration gives (`signal site_down: Alert priority urgent`,
else `normal`). A signal delivered again under the same id is the same
event, with the moment it first came, and begins nothing twice.

**Example.**

```leash
use roles { owner }

type Review { id: Text, stars: Int }
signal review_received: Review

workflow triage(batch: List<Review>) -> Text {
  on signal review_received as owner gather 2m at most 6 per hour skip r when r.stars >= 4 urgent r when r.stars == 1
  let worst = batch.min_by(r => r.stars)
  return "{batch.len} reviews; the worst: {worst?.id ?? "none"}"
}
```

[SPEC §6, Events that do not flood](https://github.com/nooticr/leash/blob/main/SPEC.md#events-that-do-not-flood-gather-at-most-skip)

### team

```leash,fragment
team {
  goal: "<what the team works towards>"
  metric <name>: <Int | Text | Bool> = <start value>
  target <condition on metrics>
}
```

**Meaning.** The workflows of one program form a team. The `team` block
declares a goal, figures (`metric`) that every workflow reads by name and
moves with [post](#post), and `target`s that say when the goal is met. Every
agent is told the goal, the targets and where the figures stand. A gate may
read the figures. A program has one `team`. `leash team <program>` shows it.

**Example.**

```leash
use roles { owner }

team {
  goal: "More people signing up, on a platform that stays up"
  metric signups_this_week: Int = 0
  metric open_incidents:    Int = 0
  target signups_this_week >= 500
  target open_incidents == 0
}

main(new_signups: Int = 40) {
  post signups_this_week += new_signups
  if open_incidents > 0 { say "on hold: an incident is open" }
  return "{signups_this_week} this week"
}
```

[SPEC §8, A team](https://github.com/nooticr/leash/blob/main/SPEC.md#a-team-several-workflows-one-goal)

### workspace

```text
workspace <name> {
  goal:    "<what the organization works towards>"
  members: ["<folder>", ...]
  outside: [<signal>, ...]
}
```

**Meaning.** The file `workspace.leash` at the root of a folder makes it an
organization: each folder of `members` holds a program (a `main.leash`), run
alone as any program is. A member is named by the last folder of its path
(`employees/care` is `care`). `outside` lists the signals that no member says
and the outside world does (`leash emit`, `POST /signals`); every other signal
a member hears must be emitted by a member. The file is Leash, read like the
rest, and it is not a program: `leash check`, `test`, `org`, `serve` and
`emit` take it, every other command takes a member.

**Example.** (`examples/org/workspace.leash`; each member has a `main.leash`)

```text
workspace shop {
  goal:    "Customers are answered, billed and shipped to"
  members: ["shared/types", "employees/care", "employees/finance", "employees/shipping"]
  outside: [order_placed, complaint_received]
}
```

[SPEC §8, An organization](https://github.com/nooticr/leash/blob/main/SPEC.md#an-organization-several-programs-one-workspace)

### public (a member's interface)

```leash,fragment
public type <Name> { ... }
public signal <name>: <type>
```

**Meaning.** In a member of a workspace, `public` on a signal or a type is
what the other members may name: it is the member's interface. What is not
public is the member's own. A workflow is never part of an interface: members
do not start each other's workflows, they hear each other's signals. A public
signal or type made of one that is not public is refused. In a program that
is in no workspace, `public` at the top says nothing more than it did.

**Example.** The shipping member of `examples/org`, which declares what it
says:

```leash
use roles { owner, warehouse }

public type Customer { name: Text, email: Text }
public type Shipment { order: Text, customer: Customer, tracking: Text }

public signal order_shipped: Shipment

workflow pack(order: Text, customer: Customer) -> Text {
  access { run: [warehouse] }
  emit order_shipped(Shipment { order: order, customer: customer, tracking: "TRK-42" })
  return "TRK-42"
}

test "a parcel is packed and said to be shipped" {
  run pack(order: "A-1", customer: Customer { name: "Ana", email: "ana@example.org" }) as warehouse
  expect done
  expect emitted order_shipped
}
```

[SPEC §8, An organization](https://github.com/nooticr/leash/blob/main/SPEC.md#an-organization-several-programs-one-workspace)

### use member

```text
use <member> { <public signal, type, rubric, fn, rule, trait or lock>, ... }
```

**Meaning.** Brings a public signal, type, rubric, `fn`, rule, trait or
[lock](#lock) of another member of the workspace in, as that member declares it, with the types
it is made of (and, for an `fn` or a rule, the fns and rules it calls, each of
which must be public). A type comes with the methods its member writes for it,
and with the traits they answer to, which must be public: the two sides of
a signal hold the same declaration, so their types agree by construction. The
names stay plain (`order_paid`, `Payment`). Taking a name that is not public,
one that is not there, a member that is not one, or a name this program
declares itself is refused. Two members may use each other. A type that takes
types crosses as written (`Page<T>`), and each member makes its own
`Page<Order>`. Each member's code calls the methods its own program has: a
method a member writes for a type it does not declare goes with that member's
code and is called by it alone (share one as a public trait). Two members
that each give a type a method of one name with the type or a trait are
refused, naming both. A rule of a policy does not cross.
What is taken is part of the member's plan.

**Example.** (`examples/org/employees/shipping/main.leash`)

```text
use finance { order_paid }          // Payment comes with it

workflow pack(payment: Payment) -> Text {
  on signal order_paid as warehouse
  ...
}
```

[SPEC §8, An organization](https://github.com/nooticr/leash/blob/main/SPEC.md#an-organization-several-programs-one-workspace)

### leash org

```text
leash org <workspace> [--format text|mermaid|json]
```

**Meaning.** How the whole organization works, on one page: each member with
its agents and models, roles, public interface and what it `use`s; each
workflow with its schedules, the signals it begins on, waits for and says, where
it asks a person, what it exposes; the `approve` lines of each policy and the
rules the owner may adjust; then each signal with its type, who declares it, who
says it and who hears it. `mermaid` draws the graph, a box for each member and
an arrow named by the signal from the workflow that says it to the one it
begins; `json` gives the same as data.

**Example.**

```sh
leash org examples/org
leash org examples/org --format mermaid > org.mmd
leash serve examples/org        # all members in one process: runs in runs/<member>/
```

[SPEC §8, An organization](https://github.com/nooticr/leash/blob/main/SPEC.md#an-organization-several-programs-one-workspace)

### schedule

```leash,fragment
schedule cron "<min hour day month weekday>" [zone "<IANA zone>"] as <role> [with (<input>: <value>, ...)] [late <duration>] [overlap allow]
schedule every <duration> as <role> [with (...)]
schedule after <duration> as <role> [with (...)]
schedule at "<YYYY-MM-DDTHH:MM>" [zone "<zone>"] as <role>
schedule at start as <role> [with (...)] [overlap allow]
```

**Meaning.** In a top-level workflow: `leash serve` begins a whole run on the
clock, as the role named. `cron` takes the five usual fields. `every` counts
from the round hour in UTC, in seconds if need be (`every 10s`). `after` begins a run that long after the last one has ended, and the first as soon as a server runs. `at` happens once. `at start` is each time a server starts with the program. `zone` is an IANA time zone:
the program's [zone](#zone) if unset, else UTC. `with (…)` gives the run its inputs, written out; every other
input needs a default. While the last scheduled run has not ended, the next
moment is skipped, unless `overlap allow`. `late 12h` lets the last moment
missed while no server ran begin that much after its time (a quarter of an
hour if unset). `leash schedule <program>` shows the next moments.

**Example.**

```leash
use roles { owner }

workflow digest(topic: Text = "the week") -> Text {
  schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner
  schedule every 6h as owner
  schedule at "2027-01-04T09:00" zone "Europe/Paris" as owner
  schedule every 1d as owner with (topic: "yesterday")
  return "A digest of {topic}"
}
```

[SPEC §6, Starting on its own](https://github.com/nooticr/leash/blob/main/SPEC.md#starting-on-its-own-schedule)

### program

```leash,fragment
program <name>.<name> {
  leash: "2.9"
  version: "1.4.0"  title: "<text>"  summary: "<text>"
  tags: ["<word>", ...] | { <key>: <text, number, true or false>, ... }
  metadata: { <name>: <text, number, true, false, none, [...] or { ... }>, ... }
}
```

**Meaning.** What the program says it is, once, at the top of one of its files. Every line may be left out. A workflow may have a `version:`, `tags:` and `metadata:` of its own, a
`task`, a `call` and a `run` `metadata:`, and [any step](#with-metadata) `with metadata { … }` before it. A run keeps them as it began: `leash runs --tag eu`, `GET /runs?tag=eu`, and attributes of its trace. `leash doc` and `GET /workflows` show them; the card, the OpenAPI
document, the A2A card and the MCP server say the version, title and tags. None of it is in the plan.
A tag with a key is `region=eu`: `--tag region=eu` finds it, and `--tag region`; a workflow's stands in the place of the program's with the same key.
`leash:` is the version of Leash it is written for: that one and the later ones play it, up to the next first number. Any other refuses it with one error.

[SPEC §1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)

### zone

```leash,fragment
zone "<IANA zone>"
```

**Meaning.** At the top of a file, once per program: the time zone a run
reads its day in. `today` is the day the run began there; `started` stays the
moment in UTC. Without it, UTC. A `tenant` profile with a field `zone: Text`
names each tenant's own, which wins over the program's (an empty one leaves
the program's). A schedule with no `zone` counts its hours in this one. The
zone is written on the run's first line and read from there whenever the run
is played. In a test, the moment a `clock` line sets is read in it. A name
that is not a zone of the IANA database, or a second `zone`, is refused.

**Example.**

```leash
zone "Europe/Paris"

workflow stamp() -> Text {
  return today
}

test "half past midnight in Paris is already the second" {
  clock "2027-01-01T23:30:00Z"
  run stamp()
  expect result == "2027-01-02"
  expect started == "2027-01-01T23:30:00Z"
}
```

[SPEC §6, Whose day it is](https://github.com/nooticr/leash/blob/main/SPEC.md#whose-day-it-is-zone)

### watch

```leash,fragment
watch <name>: <type> in <tool>(<inputs>) every <duration> as <role> by <key> [changed] [from now | from start] emit <signal>(<value>)
```

**Meaning.** At the top of a file: a workflow of its own (`watch_<signal>`)
that calls a tool on a clock (1 minute to 1 day), reads each item's key with
`by`, and emits the signal for each item it has not seen. `changed` also
emits an item seen again with other content. `from now` (the default) only
notes what is there at the first look; `from start` emits everything. No
model is called.

**Example.**

```leash
use roles { owner }

type Review { id: Text, stars: Int }
signal review_received: Review

tools shop {
  url: "https://tools.example/mcp"
  tool list_reviews() -> List<Review>   "The latest reviews."
}

watch r: Review in list_reviews() every 10m as owner by r.id from now emit review_received(r)

workflow thank(review: Review) -> Text {
  on signal review_received as owner
  return "review {review.id}: {review.stars} stars"
}
```

[SPEC §6, Watchers that cost no model](https://github.com/nooticr/leash/blob/main/SPEC.md#watchers-that-cost-no-model-watch)

### notes

```leash,fragment
notes {
  <name>: <type> [untrusted] = <start value>
  ...
}
```

```leash,fragment
notes <set> [per run] {
  <name>: <type> [untrusted] = <start value>
  ...
}
```

**Meaning.** In a workflow that begins runs (not one another workflow `run`s):
values kept for its next run. Each note is read by its name like an input, as
it stood when the run began, and written with [note](#note). A note is typed,
and at most 64 KB as JSON. No workflow reads another's notes.
`leash notes <program>` shows and edits them.

At the top of a file, under a name, the notes are shared: every workflow
that begins runs reads them as `<set>.<name>` (as they stood when its run
began, on its first line under `shared`) and writes them with `note
<set>.<name> = …`. Versions, conflicts, journal lines, untrusted text,
retention and `leash notes <program> <set>` are as for a workflow's own.

`notes <set> per run` is the data of one case: each run has its own, which begins as declared, and all the
workflows it plays read and write it. It is on the run's journal (`leash status` shows it, a fork has it), and
no other run sees it ([The data of one case](ch12-03-notes.md#the-data-of-one-case-per-run)).

**Example.**

```leash
use roles { owner }

notes desk {
  last_weekly: Text = ""
}

workflow tally(found: Int = 3) -> Text {
  schedule every 1h as owner
  notes {
    total: Int = 0
    last:  Text = ""
  }
  note total += found
  note last = today
  return "{total} so far; the last weekly was {desk.last_weekly}"
}

workflow weekly() -> Text {
  schedule cron "0 8 * * 1" as owner
  note desk.last_weekly = today
  return "done"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried)

### queue

```leash,fragment
queue <name>: <record type> by <field> [owned by <agent>] [helped by <agent>, ...] [for <role>, ...] [seen by <role>, ...]
    [at most <N> taken] [at most <N> attempts] [evidence <type>] [begin at once]
    [expires in <duration> [to <queue>]]
```

**Meaning.** At the top of a file: a durable queue of work carried between
runs. Each item is a record of the type, named by the field after `by` (a
text or a number): the same key is the same item, whichever run finds it.
Items are put, taken and closed with the [queue steps](#queue-steps-add-defer-close).
`owned by reviews`: only the workflows run by that agent take, close or begin
on its items; any workflow hands work over with `add` and `defer`, and reads
where an item stands with `q.status(key)`. `helped by care`: workflows of
`care` may add evidence and a comment with `mark`. `for clerk, manager`: people of these roles take, begin, pass on, share,
release, note, draft, lay aside and close its items by hand, each under their name, and find them on their
[worklist](ch11-08-people.md#a-queue-that-people-work). `seen by manager`: these roles see them there too, and nobody else but the `for` roles does. `at most 2 taken`: no more
than two items held at once. An item whose run failed waits before it is
ready again (five minutes, then four times longer each time, six hours at
most) and comes after those that have not failed; after three failed runs, or
the `at most 5 attempts` the queue says, it is set aside until `leash carried
<program> <queue> ready ID`. `evidence Photo`: what `evidence` says on the
items is a `Photo`, not a text. `expires in 2h to missed`: how long an item that says no time of its own is for anybody, and
the queue it goes to then ([Until when](ch12-03-notes.md#until-when-expires)). `leash carried <program>` shows them, and the
owner; see [Work items](#work-items-mark-hand-refuse).

**Example.**

```leash
use roles { owner }

type Fix { store: Text, problem: Text }
queue fixes: Fix by store

main(store: Text = "north") {
  add fixes Fix { store: store, problem: "feed empty" } "found in the nightly scan"
  return "carried"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried)

### lock

```leash,fragment
[public] lock <name>[(<key>: <type>, ...)] [at most <N>] [guards <what>, ...]
```

**Meaning.** At the top of a file: what one run of the program holds at a
time, or `at most` so many. With a key (each part a `Text`, an `Int` or a type
of a few texts) there is one for each value: `account("A")` and `account("B")`
are two. A workflow holds it with [hold](#hold). Every process that shares the
runs folder shares its locks, and each tenant has its own. `leash locks <program>`
shows who holds what, and lets go of one whose run is gone.

`guards shop, balances`: shared notes, a figure, a queue, a memory or a session that no workflow changes but inside a `hold` of this
lock, nor reads but inside one, which may be `shared`. The compiler refuses any other. With a key, the lock held and the step name the
same one: `balances(id)` inside `hold account(id)`. Not for a lock of `at most` more than one.

`public`: a lock of the [workspace](#workspace). Another member takes it with
`use finance { account }`, and one run of them all holds it at a time: over the
transport the members are given, or, on one machine, in `.locks/` beside their
runs folders. It is taken before the program's own, in a `hold` of its own.

**Example.**

```leash
use roles { owner }

lock account(id: Text)
lock gpu at most 2

main(id: Text = "A") {
  hold account(id), gpu {
    say "one run for {id}, and two in all"
  }
  return "done"
}
```

[SPEC §8, What one run does at a time](https://github.com/nooticr/leash/blob/main/SPEC.md#what-one-run-does-at-a-time-lock-and-hold)

### memory

```leash,fragment
memory <name>: <record type> by <field> {
  keep <duration>
  redact <emails | phones | cards | ibans | ssns>, … after <duration>
  erase on request
  recall by <agent> [of <field>, …]                    // an agent that `does: embedding`
}
```

**Meaning.** At the top of a file: what the program remembers of each
subject (a customer, an order) from one run to the next, one record per
subject, named by the field after `by`. A task reads a subject as it begins
(`reads: [customer(c.id)]`: the value is called `customer`, and it is on the
journal with its version), and proposes what to keep with `remembers:
customer(c.id) { language, last_issue: r.issue }`. The engine writes it only
after every `ensure` of the task has passed, and only if nobody wrote that
subject since the task read it. A subject nobody wrote about reads as the
blank of its type, so each field is a text, a number, a `Bool`, a list or
optional (`Lang?`). Text that someone outside wrote may be kept only in a
field marked `untrusted`; the compiler refuses the rest. A record is at most 512 KB as JSON: what grows without end (the
messages of a conversation) is kept as a record for each.

`keep` drops a subject nobody wrote about for that long; `redact` takes
personal data out of what is kept; `erase on request` lets `leash memory
<program> erase customer c-42` write a tombstone and take the subject out of
finished journals. `leash memory <program> [list M | show M KEY | erase M KEY]`
shows what is kept.

Three steps do it with no task: `recall customer(id) -> found` (a `Profile?`), `remember customer(id) { visits: customer.visits + 1 }`
(the fields named, on the record as it stands) and `forget customer(id)`; they have [an entry of their own](#recall-remember-and-forget).

`recall by` lets a task read the subjects nearest a text in meaning: `reads:
[cases similar(problem) top 3]` binds `cases`, a `List` of the three nearest,
recorded as `memory.recalled`. With `of problem`, the text is compared with that field and not with the whole record. `where cases.open` after it, or in its place, keeps those the condition holds for. A task that recalls may not write that memory.

**Example.**

```leash
agent care { provider: local  model: hub::text::qwen_0_5b }
use roles { owner }

type Lang = "en" | "de"
type Profile {
  customer_id: Text
  language:    Lang?
  visits:      Int
  last_words:  Text untrusted
}
type Ticket { customer_id: Text, text: Text untrusted }
type Reply  { text: Text, language: Lang }

memory customer: Profile by customer_id {
  keep 365d
  redact emails after 30d
  erase on request
}

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task reply -> r: Reply {
    goal: "Answer {ticket.text}. They came {customer.visits} time(s) before."
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) {
      language,
      visits:     customer.visits + 1,
      last_words: ticket.text
    }
    ensure r.text.words >= 3
  }
  return r.text
}

test "a customer is remembered" {
  given customer("c-1") = Profile { customer_id: "c-1", language: none, visits: 2, last_words: "" }
  run handle(ticket: Ticket { customer_id: "c-1", text: "Where is it?" }) as owner
  task reply returns Reply { text: "It arrives tomorrow.", language: "en" }
  expect done
  expect customer.first.visits == 3
}
```

[SPEC §8, What is remembered of each subject](https://github.com/nooticr/leash/blob/main/SPEC.md#what-is-remembered-of-each-subject-memory)

### recall, remember and forget

```leash,fragment
recall <memory>(<key>) -> <name>                                         // T?, none where nobody wrote
recall <memory> [similar(<text>) top <N>] [where <condition>] [top <N>] -> <name>   // List<T>
recall <session>(<key>) -> <name>                                        // its turns
remember <memory>(<key>) { <field>: <value>, ... }
remember <session>(<key>) { user: <text>, assistant: <text> }
forget <memory or session>(<key>)
```

**Meaning.** Steps of a workflow that read, write and erase what a [memory](#memory) or a [session](#session) keeps, with no
agent. `recall` looks at that moment, each time it is reached; with no key it gives the subjects the `where` holds for, the last
written first (100 when `top` is not said, 10000 at most; the journal says of how many, where some were left out), or, with `similar`, the nearest in meaning. `remember` writes the fields it names on
the record as it stands: within the braces the memory's name is that record, and `visits: people.visits + 1` is worked out again
on what another run has just written. Where another run has changed a field whose new value was not worked out that way, the step fails and says
which run. `forget` leaves nothing, and needs no `erase on request`. A field takes text from outside only when it is marked `untrusted`.

**Example.**

```leash
use roles { owner }

type Person { id: Text, name: Text, visits: Int }

memory people: Person by id { keep 365d }

workflow visit(id: Text, name: Text) -> Text {
  recall people(id) -> before
  remember people(id) { name  visits: people.visits + 1 }
  return if before.exists { "Hello again, {name}." } else { "Hello, {name}." }
}

test "a visit is counted" {
  given people("u-1") = Person { id: "u-1", name: "Ana", visits: 2 }
  run visit(id: "u-1", name: "Ana") as owner
  expect result == "Hello again, Ana."
  expect people.first.visits == 3
}
```

[SPEC §8, What is remembered of each subject](https://github.com/nooticr/leash/blob/main/SPEC.md#what-is-remembered-of-each-subject-memory),
[Reading and writing without an agent](ch12-01-memory.md#reading-and-writing-without-an-agent)

### knowledge

```leash,fragment
knowledge <name> {
  from:  "<path or glob, from this file's folder>"     // files of the program
  index: bm25 | meaning by <agent>                     // shared words, or meaning (an agent that `does: embedding`)
  lock                                                 // knowledge.lock pins each file by its hash
}
knowledge <name> { from tool <set>.<tool> }            // asked of a tool; untrusted
```

**Meaning.** At the top of a file: text the program holds, found by the
engine before a task's model is asked. A task says `knows: [policies top 4
about question]`: the engine finds the four passages that best answer the
words after `about` (with none, the task's goal) and puts them in front of the
agent. The task's goal and checks can name `policies`: a `List<Text>` of the
ids of the passages found, so `ensure a.sources.all(s => policies.contains(s))`
says that every source an answer cites was among those given.

Files are part of the program: the plan's fingerprint covers each one, a kept
version holds them, and `knowledge.lock` (`leash knowledge <program> lock`)
pins them. A file is cut at its Markdown headings; a passage's id is the
file's name and the heading's slug (`returns.md#refunds`). Ranking is BM25, in
pure Rust: the same words and files give the same passages. With `index:
meaning by embedder`, the passages are ranked by the cosine of their vectors
and the question's, as the agent turns them into numbers over OpenAI's
`/embeddings`; `leash test` plays the agent with a stand-in that hashes words. The passages
found are on the journal (`knowledge.retrieved`: ids, hashes, scores, text),
and a run played again does not search again.

A source `from tool` is asked of a tool that takes `query: Text`, only reads,
and has a contract; the engine calls it through the policy's gates, and what
it answers is untrusted text, so a task given it is not offered a tool that
acts.

**Example.**

```leash
agent care { provider: local  model: hub::text::qwen_0_5b }
use roles { owner }

api crm {
  url: "https://crm.example/api"
  tool search_articles(query: Text, limit: Int) -> Text get "/articles" "Search the help articles."
}

knowledge articles { from tool crm.search_articles }

type Answer { text: Text, sources: List<Text> }

workflow ask(question: Text) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task answer -> a: Answer {
    goal:  "Answer from the help articles: {question}"
    knows: [articles top 3 about question]
    ensure a.sources.len >= 1                         else "cite a source"
    ensure a.sources.all(s => articles.contains(s))   else "cite only the articles you were given"
    ensure a.text.words >= 3
  }
  return a.text
}

test "an answer cites what it was given" {
  run ask(question: "How long does a refund take?") as owner
  tool search_articles returns "[{\"id\": \"a-1\", \"text\": \"Refunds take five business days.\"}]"
  task answer returns Answer { text: "Five business days.", sources: ["a-1"] }
  expect done
  expect event knowledge.retrieved in answer
}
```

[SPEC §3, Knowledge](https://github.com/nooticr/leash/blob/main/SPEC.md#knowledge-text-the-program-holds-found-before-the-model-is-asked)

### session

```leash,fragment
session <name> by <key> {
  window <N> turns
  calls                                                // a turn keeps what its agent's tools answered
  names                                                // a turn keeps who spoke and which agent answered
  summarized                                           // what leaves the window waits for a summary
  keep <duration>
  redact <kinds> after <duration>
  erase on request
}
```

**Meaning.** At the top of a file: the last turns of each conversation, kept
by a key (a ticket, a chat). A task says `reads: [chat(m.ticket)]` to be given
`chat`, a list of the turns so far (`{ user, assistant }`, oldest first, at
most `window`), and `remembers: chat(m.ticket) { user: m.text, assistant:
r.text }` to add one, once every `ensure` has passed. The turns are text that
someone outside wrote and a model made from it: a task that reads a session is
a task that reads untrusted text. Versions, `keep`, `redact`, `erase on
request` and `leash memory <program>` are as for a [memory](#memory).

With `calls`, a turn has a third field, `calls: Text?`: the tools its agent
called and what they answered, a line each. The engine writes it, and
`history: chat` sends them to the model as the calls they were, each with its answer:

```text
- shop.find with {"what":"tea","most":2}: answered "Two sorts:\nmint, sage"
- shop.price with {"of":"mint"}: failed, "no such tea"
```

An answer is written as JSON writes a text, so that a call is one line; `- (2 before these are left out)`
heads a turn that called for more than the 8000 characters kept.

With `names`, a turn has `by: Text?`, the agent that answered, and `from: Text?`, who spoke to it. `history: chat` sends what another
agent answered on the user's side, with its name before it.

`conversation: chat` in the head of a workflow puts all its steps in one conversation of the session
([Workflow settings](#workflow-settings)).

With `summarized`, the turns that leave the window are kept beside it (at most
1000, and within what a conversation may weigh) until a task reads them with
`reads: [chat(t) leaving]` and passes its checks; that task must write a
memory, may not add a turn, and the turns it read are let go with its write. A
step reads them too, and lets none go: `recall chat(t) leaving -> waiting`.

**Example.**

```leash
agent care { provider: local  model: hub::text::qwen_0_5b }
use roles { owner }

session chat by ticket {
  window 10 turns
  keep 30d
}

type Message { ticket: Text, text: Text untrusted }

workflow reply(m: Message) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task answer -> r: Text {
    goal: "Continue this conversation: {chat}. The customer now says: {m.text}"
    reads:     [chat(m.ticket)]
    remembers: chat(m.ticket) { user: m.text, assistant: r }
    ensure r.words >= 3
  }
  return r
}

test "the turn is kept" {
  given chat("t-1") = [ChatTurn { user: "Hi", assistant: "Hello, how can I help?" }]
  run reply(m: Message { ticket: "t-1", text: "Where is my parcel?" }) as owner
  task answer returns "It left on Monday."
  expect done
  expect chat.first.len == 2
}
```

[SPEC §8, What is said in a conversation](https://github.com/nooticr/leash/blob/main/SPEC.md#what-is-said-in-a-conversation-session)

### rubric

```leash,fragment
rubric <name> {
  "<a criterion>"
  must "<a criterion>"
  should "<a criterion>"
}
```

**Meaning.** At the top of a file: criteria with a name, declared once, judged
one by one by `ensure judge [by <judges>] rubric <name>`. Each criterion is a
question put to the judge, so each is journaled and priced as any judge turn;
with a list of judges and a `quorum`, the quorum is read for each criterion.
A `must` (the default) that does not hold refuses the result; a `should` is
judged, reported and told to the writer, and refuses nothing alone. A rubric
has at least one `must`. The refusal names the criteria that failed, and the
writer is shown the criteria before it writes. `public rubric` shares one
with the other members of a workspace (`use member { name }`).

**Example.**

```leash
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_1_5b }
agent expert { provider: anthropic  model: "claude-opus-5-5" }

rubric brand_voice {
  "speaks as 'we', never as 'I'"
  must "promises nothing the product cannot do"
  should "uses at most one emoji"
}

workflow main(product: Text = "a mug") -> Text {
  agent: writer
  on fail { retry 2  notify owner "stopped"  abort }
  copy: Text = task describe {
    goal: "Two sentences about {product}."
    ensure copy.words <= 40
    ensure judge by expert rubric brand_voice
  }
  return copy
}
```

[SPEC §5, A rubric](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)

### lessons

```leash,fragment
lessons <name> {
  window <N>
  keep <duration>
  redact <kinds> after <duration>
  erase on request
}
```

**Meaning.** At the top of a file: what a task's checks, its judges and its
owner refused, kept for the task so that it can be shown on the next run. A
task says `learns: <name> [last N]`; a question says `teaches: <task>`. Each
turn is `{ refused, reason, source, better }`, kept under the task's name, at
most `window` (5 by default). It is read once as the task begins, on the
journal (`memory.read`), written as results are refused (`memory.written` with
`lesson: true`), masked by the agent's data policy like everything it reads, and
untrusted. Nothing else changes: the checks, the criteria and the rules stay the
owner's, and `leash learn` only proposes.

**Example.**

```leash
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_1_5b }

lessons copy_lessons { window 5  keep 90d  erase on request }

workflow main() -> Text {
  agent: writer
  on fail { retry 2  notify owner "stopped"  abort }
  copy: Text = task describe {
    goal:   "Two sentences about a mug."
    learns: copy_lessons last 3
    ensure copy.words <= 8  else "at most eight words"
  }
  ask owner -> ok: Approval { label: "Publish?"  show: copy  teaches: describe }
  return copy
}

test "a refusal is kept" {
  run main() as owner
  task describe returns "Our mug is the best mug in the world, buy it now"
    then returns "A mug, made by hand."
  answer ok with approve
  expect done
  expect copy_lessons.first.len == 1
}
```

[SPEC §8, What a business learns](https://github.com/nooticr/leash/blob/main/SPEC.md#what-a-business-learns-from-what-is-refused-lessons)

### tenant

```leash,fragment
tenant Shop {
  name:               Text
  voice:              Text
  refund_limit_cents: Int  = 5000
  zone:               Text = "Europe/Paris"
  from tool crm.client          // optional: a tool serves the profile
}

quota {
  runs 120 per hour
  concurrent 3
  weight 2
  money "40.00" USD per day
}
```

**Meaning.** At the top of a file: what the program must know of each client
business (tenant) it serves, read in workflows, gates, rules and tests as
`tenant.name`. Each run belongs to one tenant, said on its first line with the
profile (read once as the run begins, from `tenants/<id>.json` beside the
program or from the tool, held to the declaration, then read back from the
journal on replay). A tenant's state is a folder, `<runs>/tenants/<id>/`;
`default` is the runs folder itself. `quota` says what one tenant may use of
a server and its weight in the fair queue (`leash serve --max-runs N`), one for all or
each tenant's own (`weight tenant.share`, an `Int` of the profile). In a
test, `tenant acme` (profile from `tenants/acme.json`) or `tenant acme = Shop {
... }` says which tenant the run is for. A windowed `limit` may say `per
tenant` (it is always counted on the tenant's board). A field `zone: Text`
of the profile is the tenant's time zone: its runs read `today` there, in
place of the program's [zone](#zone); one that is not a zone refuses the run.

**Example.**

```leash
use roles { owner }

tenant Shop { name: Text  refund_limit_cents: Int = 5000 }

workflow main(cents: Int) -> Text {
  return if cents > tenant.refund_limit_cents { "{tenant.name}: the owner decides" } else { "refunded" }
}

test "acme" {
  tenant shop1 = Shop { name: "Acme", refund_limit_cents: 100 }
  run main(cents: 500) as owner
  expect done
}
```

[SPEC §8, tenants](https://github.com/nooticr/leash/blob/main/SPEC.md#one-program-many-client-businesses-tenants)

### when and on change

```leash,fragment
when <condition> as <role>
on change <notes>.<note> | <figure> | <memory> as <role>
```

**Meaning.** In a workflow: a run of it begins, as the role, because something the program keeps has
changed, whichever run or person changed it. `when` begins one as its condition comes to hold, and no other
before it has stopped holding; it reads shared notes, figures, and `q.figures()` of a queue, and gives
the run nothing, so every input needs a default. `on change` begins one at each change, and gives the first input what
it has become, where that input is of its type; of a memory, one for each record that a run writes, and the record.
The run that wrote looks right after its write; `leash serve` looks every second, and `leash tick` once. A run that is owed begins
once, also after a crash. A workflow that begins itself that way through `on change` says how deep, `depth: 4`. On record: `when.began`.

**Example.**

```leash
use roles { owner, clerk }
type Plan { id: Text, tier: Text }
memory plans: Plan by id
notes shop { mugs: Int = 5 }

workflow order() -> Text {
  when shop.mugs < 3 as clerk
  note shop.mugs += 10
  return "ordered"
}

workflow welcome(plan: Plan) -> Text {
  on change plans as clerk
  return "{plan.id} is on {plan.tier}"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried),
[Something changed](ch12-03-notes.md#something-changed-when-and-on-change)

### on ready

```leash,fragment
on ready <queue> as <role> [ahead] [skip <item> when <condition>]
```

**Meaning.** In a workflow whose inputs all have defaults: a run of it begins,
as the role, when the queue has an item ready (added, deferred to a moment
that came, or made ready from outside). `leash serve` looks every second, and at
the moment an item put off is due, and begins one unless a run it began that way is still going. `ahead`
says that somebody waits for what is in the queue: the runs go before the
tenant's other waiting runs, and a window of its quota shorter than a day does
not refuse them. `skip j when j.kind != "letter"`: such an item begins no run.

**Example.**

```leash
use roles { owner, ops }

type Fix { store: Text, problem: Text }
queue fixes: Fix by store

workflow desk() -> Text {
  on ready fixes as ops
  on fail { notify owner "The desk stopped"  abort }
  for f in fixes.ready limit 5 {
    close fixes f done "seen"
  }
  return "done"
}
```

[SPEC §8, What outlives a run](https://github.com/nooticr/leash/blob/main/SPEC.md#what-outlives-a-run-notes-and-work-carried)

### expose

```leash,fragment
expose "<path>" as <role> {
  [describe: "<what it does>"]
  key: <VARIABLE> | open: yes | signed_in: <"<issuer>" | VARIABLE> for <"<audience>" | VARIABLE> [tenant "<claim>"]
  [claims: { <input>: "<claim>", ... }]
  [introspect: { client: <"<name>" | VARIABLE>  secret: <VARIABLE>  [at: <"<address>" | VARIABLE>]  [keep: <duration, 0s to 10m>] }]
  [limit: <N> per <second | minute | hour | day>]
  [origins: ["<scheme://host>", ...] | any]
  [wait: <duration, 1s to 10m>]
  [a2a: <yes | no>]
  [ag_ui: <yes | no>]
  [mcp: <yes | no>]
  [page: <yes | no | chat>]                 // chat { hello: "…"  try: ["…"]  placeholder: "…" }
                                            // with signed_in: { client: <VARIABLE>  secret: <VARIABLE>  scopes: ["…"]  lasts: <duration> }
  [streams: <task> | [<task>, <workflow>.<task>, ...]]
}
```

**Meaning.** In a top-level workflow: puts the workflow at a path of
`leash serve`, for callers outside. It says as whom a caller acts (a role
allowed to run the workflow) and who may call: `key:` names the variable that
holds the token callers present, `open: yes` lets anyone in, or `signed_in:` takes the token of
a person who signed in at that issuer, and is for this program; `claims:` then reads inputs from it, which
are not the caller's to give, and each person's runs are theirs alone; `introspect:` has the place asked whether the token is still good
([Callers who signed in](ch15-02-serving.md#callers-who-signed-in-signed_in)). There is no
default. `wait:` is the longest a call may be held until its run is done, and holds only one that asks for it, with `?wait=20` in its address
or `Prefer: wait=20`. A caller can begin a run, follow it, answer what it asks
the caller's role, and stop it; nothing else leaves. With `a2a: yes` it is also
an agent others find and call over [Agent2Agent](https://a2a-protocol.org): its
card is at `<path>/.well-known/agent-card.json`. With `ag_ui: yes` a page written for the [Agent User
Interaction protocol](https://docs.ag-ui.com) talks to it at its path
([A chat page you have already](ch15-02-serving.md#a-chat-page-you-have-already-ag_ui)). With `mcp: yes` it is a tool
that an assistant is given over the [Model Context
Protocol](https://modelcontextprotocol.io), at the server's `/mcp`, and at `/mcp/sse` for a client that asks for an SSE address. With `page: yes`
a person who opens the path in a browser is given a form for the inputs, the run as it goes, its
questions and its result ([A page for people](ch15-02-serving.md#a-page-for-people-page)), and with `page: chat`
one to talk on: a message begins a run ([A page to talk on](ch15-02-serving.md#a-page-to-talk-on-page-chat)). Beside `signed_in:`
the page signs people in, as the `client:` it is at that place ([A page people sign in to](ch15-02-serving.md#a-page-people-sign-in-to)). `streams` names
the tasks whose words the caller is sent while they are written, before their checks have read
them ([The answer as it is written](ch15-02-serving.md#the-answer-as-it-is-written-streams)). A workflow
that reads context cannot be exposed. `describe:` is what callers are told it does, in every one of these lists; where it is left out, the `///` lines
above the workflow are, or its `label:`.

**Example.**

```leash
use roles { owner, client }

agent writer { provider: local  model: hub::text::qwen_0_5b }

workflow main(goal: Text, seller: Text = "Atelier Nord") -> Text {
  agent: writer
  expose "/sdr" as client {
    describe: "Drafts the first message to one company"
    key:      SDR_KEY
    limit:    30 per hour
    origins:  ["https://app.example.com"]
    wait:     20s
    a2a:      yes
    mcp:      yes
  }
  access { run: [owner, client]  decide: [owner] }
  on fail { retry 1  notify owner "No message"  abort }
  message: Text = task draft {
    goal: "For {seller}: {goal}"
    ensure message.words <= 120
  }
  return message
}
```

[SPEC §12, expose](https://github.com/nooticr/leash/blob/main/SPEC.md#a-workflow-reached-from-outside-expose)

### route

```leash,fragment
route <get | post | put | patch | delete> "<path, with {inputs}>" as <role> {
  key: <VARIABLE> | open: yes | signed_in: <"<issuer>" | VARIABLE> for <"<audience>" | VARIABLE> [tenant "<claim>"]
  [claims: { <input>: "<claim>", ... }]
  [introspect: { client: <"<name>" | VARIABLE>  secret: <VARIABLE>  [at: <"<address>" | VARIABLE>]  [keep: <duration, 0s to 10m>] }]
  [limit: <N> per <second | minute | hour | day>]
  [origins: ["<scheme://host>", ...] | any]
  [wait: <duration, 0s to 10m>]
  [reply: <json | html | text>]
  [streams: <task> | [<task>, <workflow>.<task>, ...]]
  [body: <input>]
  [headers: { <input>: "<Header-Name>", ... }]
  [scripts: [<text import>, ...]]
  [describe: "<what it does>"]
}
```

**Meaning.** In a top-level workflow: puts it at a plain address of `leash
serve`. A request begins a run, and what the workflow returns is the answer: JSON,
or the `Text` of a page. A workflow that returns `HttpReply { status: Int, body: Text, location: Text?, type: Text?, headers: Map<Text, Text>?, file: File? }`, a
type the program has once it has a route, says the status itself, and what the body is. The
inputs come from the path, then the query, then a form or a JSON body; one not of its type is a 400,
and begins nothing. `body: order` gives the whole body to one input, and `headers: { browser: "User-Agent" }`
reads an input from a header of the request, and from nowhere else (not `Authorization` nor `Cookie`); `claims: { person: "sub" }`
reads one from the token of who `signed_in`. A run
that failed is a 500 with the words of the check's `else`; one not done after
`wait` is a 202. `streams: answer` sends the words of that task as they are written: plain text with `reply: text`, broken off
where a check refuses what was begun; events with `reply: json` ([An answer that comes as it is
written](ch15-02-serving.md#an-answer-that-comes-as-it-is-written)). In a page run the scripts that `scripts:` names (`import "chat.js" as chat_js`), and no other. The body is at most 1 MB;
where an input is a file, which a form sends in parts, 16 MB. A workflow may have several routes.

**Example.**

```leash
use roles { owner, visitor }

type Order { what: Text, count: Int }

workflow show(id: Text, lang: Text = "en") -> HttpReply {
  route get "/orders/{id}" as visitor { open: yes  reply: html  limit: 60 per minute }
  access { run: [visitor, owner]  decide: [owner] }
  if id == "0" {
    return HttpReply { status: 404  body: "<p>No such order</p>" }
  }
  return HttpReply { status: 200  body: "<p lang={lang.escape_html}>{id.escape_html}</p>" }
}

workflow place(shop: Text, order: Order) -> Order {
  route post "/shops/{shop}/orders" as owner { key: SHOP_KEY  body: order }
  return order
}

test "one nobody placed" {
  run show(id: "0") as visitor
  expect result.status == 404
}
```

[SPEC §12, route](https://github.com/nooticr/leash/blob/main/SPEC.md#a-workflow-at-a-plain-address-route)

### webhook

```leash,fragment
webhook "<path>" from <github | stripe | slack | shopify | linear | gitlab | telegram | standard | cloudevents | a2a | header "<name>" | token "<name>"> key <VARIABLE> as <role> {
  [event: "<header>"]
  [id: "<header>"]
  [verify: <VARIABLE>]
  [trail: shared]
  on <"<event>" [, "<event>"] | any> <name>: <Type> [where <condition>] emit <signal>(<value>) [{ id: … subject: … }]
  ...
}
```

**Meaning.** At the top of a file: an address of `leash serve` that another
service calls to say that something happened. The call is held to the signature
the service documents, made with the key the variable holds; its body is read as
the type of the first line whose event and `where` fit, and that line says the
signal, as the role. The delivery's id is the signal's: one sent twice is taken
once. `event:` and `id:` are for `from header` and `from token`, and name the headers that hold
them. `trail: shared` is for `from cloudevents`: `received(x).trail` goes on from [the trail the event has](ch15-02-serving.md#from-one-program-to-the-next-trail-shared). `from header` is for a service that signs its body; `from token` for one that sends the key itself in that header, as GitLab (with a secret token) and
Telegram do. `from a2a` is for an agent that was given a task (`call_back`, [a2a and rpc](#a2a-and-rpc)): the events are the states of the task, `"artifact"` and `"message"`, and the value a `RemoteTask`. `verify:` names the word a service asks with first, by a `GET`, as Meta does (WhatsApp). All of a body is untrusted text, unless its type marks the fields that are.
`leash webhook` tries one without the service.

**Example.**

```leash
use roles { till }

type Object { id: Text, amount_paid: Int }
type Data { object: Object }
type Paid { data: Data }

signal invoice_paid: Object

webhook "/stripe" from stripe key STRIPE_WEBHOOK_SECRET as till {
  on "invoice.paid" p: Paid emit invoice_paid(p.data.object)
}

workflow note(invoice: Object) -> Text {
  on signal invoice_paid as till
  return "{invoice.id}: {invoice.amount_paid}"
}
```

[SPEC §12, webhook](https://github.com/nooticr/leash/blob/main/SPEC.md#what-another-service-says-webhook)

### events

```leash,fragment
events <name> {
  url: <"https://..." | "mqtts://..." | "amqps://..." | "tls://..." | "kafkas://..." | "rediss://..." | "sqs://..." | "wss://..." | ... | VARIABLE>
  [asyncapi: "<file or address>"] [server: "<name>" [{ <variable>: "<value>" ... }]]
  [key: <VARIABLE> | oauth { ... } | basic { ... } | digest { ... } | aws { ... } | oci { ... } | oauth: <name> | ...]
  [header: "<header>"]
  source: "<address>"
  [form: <whole | headers | plain>]
  [data: <json | avro | protobuf>] [registry: <"https://..." | VARIABLE>]
  [ids: <whole | own>]
  [trail: shared]
  [group: "<name>"]
  [subscribe: <"text" | ["text" ...]>]
  send <signal> [<name>] [as "<type>"] [to <"<place>" | operation "<name>" [{ <part>: <value> ... }]>] [headers { "<name>": <value> ... }] [, <signal> ...]
  hear <"<place>" [, "<place>"] | operation "<name>" [{ <part>: "<text>" ... }]> as <role> {
    on <"<event>" [, "<event>"] | any> <name>: <Type> [where <condition>] emit <signal>(<value>) [{ id: … subject: … }]
    ...
  }
  ...
}
```

**Meaning.** At the top of a file: where some of the program's signals go besides, as CloudEvents 1.0 over HTTP, one `POST` for each. `leash serve` sends each as it is said, from
the run's journal, at least once and in order, and tries again until it is taken; `leash run` sends its own at its end. `key:` is sent as `Authorization: Bearer`, or alone in the header that
`header:` names; in its place, `oauth`, `basic`, `digest`, `aws` or `oci` signs in as an [`api`](#api) does. `form: headers` puts the attributes in `ce-` headers and the value alone in the body; `form: plain` sends the value alone, with no event around it and no `source`. `to "/orders"` is a path under `url`, and `headers` says headers of the message's own. An event answered with `400`, `413`, `415` or `422` is written down in `runs/events/<name>.jsonl` and
not sent again. An event's `type` is the one its signal says, else the one after `as`, else the signal's name. Its `id` is `<signal>/<the signal's id>`, or with `ids: own` the signal's id alone. With `trail: shared`,
an event says [where its signal has been](ch15-02-serving.md#from-one-program-to-the-next-trail-shared), and what the block hears goes on from there. A signal
[taken back](ch11-01-signals.md#what-a-signal-says-of-itself) before it is sent does not go. A program hears them with a [webhook](#webhook) `from cloudevents`. Tests send nothing.

With the address of a message broker (MQTT 3.1.1 and 5, RabbitMQ, AMQP 1.0, NATS, Kafka, Redis, Amazon SQS and SNS, Google Pub/Sub, STOMP, Pulsar, Mercure, Anypoint MQ, a WebSocket: [the addresses and places of each](ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others)), `to` says the topic, the queue or the subject of each signal, which may hold parts of its value, `to "orders/{o.city}"`; the `key:` is `name:password`, or `oauth { ... }` signs in with a token; and the block hears too.
`hear` names the place, with the broker's own signs for several, and says a signal as a [webhook](#webhook) does: a CloudEvent is known by its `type`, any other message by its topic. A message is taken once its signal is on
disk, and one that cannot be read is written in `runs/events/<name>.refused.jsonl`. `group:` lets several servers share what comes. `subscribe:` is what is said first over a WebSocket.

`data: avro` or `data: protobuf` puts the values in bytes: each type of the block is then read from a schema of that sort, `type Parcel from "parcel.avsc"`. `registry:` is the address of the schema registry whose numbers stand before the values. The program reads from it and registers nothing
([Avro, Protobuf and a schema registry](ch15-02-serving.md#avro-protobuf-and-a-schema-registry)).

With `asyncapi:` the compiler holds the places, the types, the headers and which way each message goes to the AsyncAPI document of the broker, and the `url` may be left out: it is that of the document's `server:`. A place may then be said by the name of an operation of the document, `to operation "placeOrder" { city: o.city }`
([Held to the broker's own document](ch15-02-serving.md#held-to-the-brokers-own-document)).

**Example.**

```leash
use roles { owner }

type Order { id: Text, total: Int }
signal order_placed: Order

events shop {
  url:    EVENTS_URL
  key:    EVENTS_KEY
  source: "https://shop.example"
  send order_placed as "com.example.order.placed"
}

workflow sell(o: Order) -> Text {
  emit order_placed(o) { id: o.id }
  return "sold"
}
```

At a broker:

```leash
use roles { carrier }

type Parcel { number: Text, state: Text }
signal parcel_moved: Parcel

events shop {
  url:    BROKER_URL
  source: "https://shop.example"
  hear "parcels/#" as carrier { on any p: Parcel emit parcel_moved(p) }
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return "{p.number} is {p.state}"
}

test "a parcel moves" {
  run follow from events shop "parcels/7" Parcel { number: "P1", state: "out" }
  expect result == "P1 is out"
}
```

[SPEC §12, events](https://github.com/nooticr/leash/blob/main/SPEC.md#where-signals-go-besides-events),
[a message broker](https://github.com/nooticr/leash/blob/main/SPEC.md#a-message-broker-events-that-sends-and-hears)

## Tests and evals

### test

```leash,fragment
test "<name>" {
  run <workflow>(<input>: <value>, ...) [as <role>]
  <test lines>
  expect <outcome | condition | ...>
}
```

**Meaning.** A test plays a whole run on the real engine, with no model, no
key and no network. The agents' and the people's answers are written in the
test. `leash test` plays every test, then says which wrong results each
task's checks would let through. A test cannot pass by accident: it is
refused if it names a task, tool, input or event that does not exist, and it
fails if a task ran that the test did not script, or if a scripted answer was
never asked for.

| Line | Meaning |
|---|---|
| `run wf(a: v) [as role]` | the run to play (required) |
| `given name = value` | a context value, a team metric or a note, as the run begins |
| `given id = "t-1"` | what `let id = uuid()` gives, or a `random`, a `run_id()` or a `run_version()`; a list for the ones made one after the other. One that no step made fails the test |
| `given tool("value") = answer` | a tool done `once by` an input was done for that value before the run, with that answer |
| `given <set> [for "<person>"] not connected`, `connect <set> for "<person>"` | nobody, or this person, is signed in to a service of [their own account](#connect) (unsaid, everybody is); and they sign in, from this line on |
| `given <workflow>(<which>) running \| waiting [shows v]` | another run there is: by what it is `one per` of, or by its id, which a `spawn` is then given |
| `given <workflow>(<which>) done [after <duration>] returns v`, `failed "<why>"`, `cancelled "<why>"` | one that is over, or will be after so long |
| `given queue q has [<item>, ...]` | items in a queue before the run: the type's fields, and `state`, `priority`, `due`, `assignee`, `stage`, `next`, `evidence`, `reopened`, `handoff` |
| `given db <name> holds <text> [on <VARIABLE>]` | the test has a database of its own, which the text's statements fill: tools of that `db` with no `tool` line play their own query on it. SQLite, or on the Postgres or MySQL for tests that the variable leads to ([Databases](ch08-08-databases.md#its-queries-tried-in-a-test)) |
| `task t returns v` | what the agent hands in for task `t` |
| `task t returns v then returns w` | by attempt: the first, the next, the last for every attempt after. The test fails if one of them was never asked for |
| `task t calls tool(a: v) returns v` | the agent calls a tool, then hands in; `calls a(…) calls b(…)` are two calls of one turn: those that only read go out together, as in a run |
| `task t calls a(…) then calls b(…) then returns v` | turn by turn: it calls `a`, reads the answer, calls `b`, hands in. Where a call fails the attempt, what is left is for the next attempt |
| `task t hands over to <agent> ["<why>"] then …` | its agent gives the task, or the floor, to another; what follows `then` is that one's ([Agents that work together](ch08-05-together.md)) |
| `task t … then says "<words>" then …` | the words of a speaker who was given the floor |
| `task t fails "<words>" then returns v` | its model does not answer, with these words (`529 overloaded`): the kind of the failure is read from them; then it does |
| `task t takes <duration> returns v` | the answer comes after so long, when a `later` brings it on; without it, at once |
| `task t costs <amount> returns v` | what the turn of its model costs (`0.10 USD`), for a `budget { cost: … }` or a `limit money`; without it, nothing. Its agent has a `price` in that currency |
| `task t when <condition> returns v` | answers only when the condition holds (the loop's item, `round` …) |
| `tool x [when <condition>] returns v` | what a tool answers (the condition reads its arguments) |
| `tool x returns v then returns w` | in turn, for each set of arguments: the first call, the next, the last for every call after; `fails "<words>"` in the place of a `returns`: that call fails |
| `tool x takes <duration> returns v` | a tool the program calls itself answers after so long, when a `later` brings it on |
| `judge t returns true \| false ["why"]` | what the `judge` of task `t` says, with the reason for a no; several lines are its answers in turn |
| `judge t by critic returns true \| false ["why"]` | what that judge says, when `ensure judge by` names several |
| `judge t by critic returns true unsure` | a cascade's judge says yes and is not sure |
| `judge t by expert picks 2 ["why"]` | the candidate a `best of` picker names, among those that passed (from 1) |
| `trusted t [since N]` | before the run: the sampled checks of task `t` have their record, and `N` runs have gone by without a judge |
| `answer q with approve \| reject \| retry \| abort` | what a person answers to `q`; lines go in order to the open questions named `q`, in the order of the plan (item 1 of a `parallel` loop first) |
| `answer q with reject "<why>"` | a no, and its reason |
| `answer q with provide <value>` | a person provides the value |
| `answer q with ... as <role> [who <name>]` | the same, given by a person of that role (`"Bo Lind"`, or a plain word) |
| `answer q with ... as <role> who <name> refused ["<words>"]` | their answer is not taken, for a reason with these words, and `q` waits for the next line. `refused` ends the lines about an item of a queue too |
| `answer q with claim \| begin \| release \| pass "<name>" \| share "<name>" \| note "<words>" \| draft <value> \| suspend \| resume as <role> who <name>` | the question is taken in hand, begun, given back, passed on, shared, written about, half answered, and its time stopped and let go on ([Work given to people](ch11-08-people.md#in-whose-hands-it-is)); it stays open |
| `take \| release <queue> "<key>" as <role> who <name>` | a person takes that item of a queue `for` them, or gives it back |
| `pass <queue> "<key>" to "<name>" as …`, `note <queue> "<key>" "<words>" as …` | they pass it on, or write a line on it |
| `close <queue> "<key>" done \| blocked ["<why>"] [evidence <value>] as …` | they close it, and what `then emit` says is said |
| `away <name> [until "<date>" \| for <duration>] [cover <name>] [fresh] [as <role> who <name>]`, `back <name>` | somebody is not there, from this line on; and is there again ([Somebody is away](ch11-08-people.md#somebody-is-away)) |
| `answer q when <condition> with …` | answers each question `q` the condition holds for (the loop's item, `round` …, and the inputs of the call it is about: `when order == 2`); a line without a `when` leaves those to it |
| `run ...` (a second one) | a second run, on what the first left (notes, memories, sessions, queues, locks); the lines under it are about it ([Several runs in one test](ch14-01-tests.md#several-runs-in-one-test)) |
| `run begun <workflow>[(<input>: v, ...)]` | the run that a `spawn`, a signal, a `when` or a `begin again` above began, played with what it was given; the first not played yet that has these inputs ([A whole process](ch14-01-tests.md#a-whole-process-the-runs-that-a-run-begins)) |
| `run above <workflow>[(<input>: v, ...)]` | goes on with the run above that was left waiting: the lines below are about it again |
| `events b sends`, `fails "<words>" then sends` | what becomes of each signal that a step waits to see sent by that block (`emit x(v) sent within 10s`), in turn; the last stands from then on. Unsaid, each is sent |
| `later <duration>` | time goes by, stopping at each moment something waits for on the way (200 at most): a timeout or a wait comes; after the run, the board looks at its handoffs again |
| `run wf from webhook "<path>" ["<event>"] <body \| "<file>">` | the run that this call of another service begins, as the role that listens ([webhook](#webhook)); `expect refused` when it begins nothing |
| `webhook "<path>" ["<event>"] <body \| "<file>">` | that call arrives while the run waits |
| `run wf from events <name> "<place>" ["<event>"] <value>` | the run that this message begins, which comes at that place of a broker ([events](#events)) |
| `events <name> "<place>" ["<event>"] <value>` | that message arrives while the run waits |
| `signal s(<value>)` | a signal arrives while the run waits; several are sent one at a time, each once the run waits again |
| `cancel as role ["<reason>"]` | the run is told to stop where it waits |
| `expect done \| failed \| waiting \| cancelled \| refused` | how the run ended |
| `expect failed "<words>"` | the run failed, for a reason that has these words |
| `expect refused "<words>"` | it was not begun, for a reason that has these words ([require](#require-of-a-workflow)) |
| `expect <condition>` | over `result`, the metrics, notes and queues; when it does not hold, the values are said |
| `expect said "<text>"`, `expect !said "<text>"` | a `say` has this text, or none has |
| `expect event <name> [in <step>]` | the journal holds this event |
| `expect called <tool or handler>[(<input>: <value>, ...)] [then <another> ...]` | the call went out, with these inputs; `then`: one after the other |
| `expect called <tool> <N> times`, `expect !called <tool>` | so many went out, or none; one made again because it failed is one |
| `expect begun <workflow>[(<input>: <value>, ...)]` | a `spawn`, a signal or a `begin again` began that workflow, with these inputs |
| `expect told <task> "text"`, `expect !told <task> "text"` | the agent of that task was sent this text in its first message (what it is shown of `lessons`, a rubric's criteria), or when a result it handed in was not taken, or was not |
| `expect cancelled <workflow>(<which>) ["<why>"]`, `expect told <workflow>(<which>) "<text>"` | the run stopped that other one, or said this to its agents; `!` and `<N> times` as for a call |
| `expect cancelled <workflow> ["<why>"]` | the run stopped a run of it, whichever: for one whose id a `spawn` gave |
| `expect asked <agent> [in <task>] [<N> times]`, `expect !asked <agent>` | an attempt of a task, of that one when it is named, was that agent's, or it was asked as a judge; so many times, or not at all |
| `expect loaded <skill> [<N> times]`, `expect !loaded <skill>` | the run loaded that skill (`load_skill`), so many times, or not at all |
| `expect read <skill> "<path>" [<N> times]`, `expect !read …` | the run read that file of the skill (`read_skill_file`), or did not |
| `expect emitted <signal>[(<field>: <value>, ...)]`, `expect emitted <signal>("<text>")` | the run said that signal, with this in it, whoever listens (in a workspace, another member) |
| `expect notified <role> ["<words>"]` | a `notify` went to that role, with these words in it |
| `expect event \| begun \| emitted \| notified ... <N> times`, `expect !event ...` | so many of them, or none |
| `expect db <name> "<select ...>" == [<row>, ...]` | the rows that query gives in the test's own database, all of them, in its order; `[]` for none |
| `expect snapshot ["<name>"] [of <expr>]` | the value (`result` when no `of`) is the one kept in `snapshots/<test>[-<name>].snap`; a new or changed one fails until `leash test --snapshots accept` keeps it ([Snapshots](ch14-01-tests.md#snapshots-expect-snapshot)) |

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

workflow welcome(name: Text, company: Text) -> Text {
  agent: writer
  on fail {
    retry 2
    ask owner "The note is not getting there" { retry | provide | abort }
  }
  note: Text = task draft {
    goal: "A two-sentence welcome note for {name}, who just joined {company}"
    ensure note.contains(name)   else "the note names the person"
    ensure note.words >= 8       else "two sentences, not a name"
    ensure note.words <= 40      else "at most forty words"
  }
  ask owner -> ok: Approval { label: "Send this note?"  show: note }
  return note
}

test "a note that is too long is refused, then accepted" {
  run welcome(name: "Ana", company: "Atelier Nord") as owner
  task draft
    returns "Welcome Ana, we are so very glad, and so on, and so on, for far more than forty words, because this first draft does not know when to stop and keeps going well past the point where anyone would still be reading it at all."
    then returns "Welcome, Ana. Atelier Nord is glad you are here."
  answer ok with approve
  expect done
  expect result.contains("Ana")
  expect event ensure.failed in draft
}
```

**Example, with a tool, the context, a signal and time going by.**

```leash
use roles { owner }
use context { quota }

agent writer { provider: local  model: hub::text::qwen_0_5b }

tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page."
}

type Reply { thread: Text, text: Text }
signal customer_replied: Reply

main(site: Text = "https://nord.example", tid: Text = "t-1") {
  agent: writer
  on fail { retry 1  notify owner "No summary of {site}"  abort }
  call fetch_page(url: site) -> page: Text
  summary: Text = task sum {
    goal: "One sentence on what this page says: {page}"
    ensure summary.words >= 4
    ensure summary.words <= 30
  }
  wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
  say "quota left: {quota.week}"
  return "{summary} / {reply?.text ?? "no reply"}"
}

test "the page is summed up, and the reply is read" {
  run main(site: "https://nord.example", tid: "t-1") as owner
  given quota = { week: 120 }
  tool fetch_page returns "Nord makes anvils and ships them worldwide."
  task sum returns "Nord makes anvils for the whole world."
  signal customer_replied(Reply { thread: "t-1", text: "Thanks!" })
  expect done
  expect result == "Nord makes anvils for the whole world. / Thanks!"
  expect event tool.called
}

test "with no reply in three days, the run goes on" {
  run main() as owner
  given quota = { week: 120 }
  tool fetch_page returns "Nord makes anvils."
  task sum returns "Nord makes anvils for the whole world."
  later 3d
  expect done
  expect result.ends_with("no reply")
}
```

[SPEC §9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language), [SPEC §9, What the checks would let through](https://github.com/nooticr/leash/blob/main/SPEC.md#what-the-checks-would-let-through)

### eval

```leash,fragment
eval "<title>" {
  cases from "<file.json>" | cases from "<folder of runs>" | cases [<value>, ...]
      | cases from run <workflow>(<input>: <value>, ...) [as <role>]
  run <workflow>(<input>: case.<field>, ...) as <role>
  [times <N>]
  [answer <question> with <choice> [<value>]]
  [run <workflow>(<input>: <value>, ...) [as <role>] -> <name>]
  score "<name>": <condition on case and result> [at least <N>%] [because <text>]
  score "<name>": <number> [at least <N> | at most <N>] [because <text>]
}
```

**Meaning.** An eval plays the run on the real models and measures how often
they get it right. Each case is `case`; `result` is what the run returned. A
run that did not end done holds no score. `at least N%` is the share of runs
a score must hold on; `leash eval` exits 1 when one is under it. `leash eval`
also reports cost, tokens and time.

`cases from run` takes the list a workflow returns, played once before the
runs. A case with a field `id` is called by it, and `leash eval --case ID`
plays it alone. A second `run ... -> name` says something of each run, for the
scores to read. `because` keeps why a score came to what it did.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

workflow main(name: Text) -> Text {
  agent: writer
  note: Text = task draft {
    goal: "One welcome sentence to {name}"
    ensure note.contains(name)
  }
  return note
}

eval "the note names the person" {
  cases [{ name: "Ana" }, { name: "Louis" }]
  run main(name: case.name) as owner
  times 3
  score "named": result.contains(case.name) at least 90%
  score "short": result.words <= 30
}
```

[SPEC §9, Evals](https://github.com/nooticr/leash/blob/main/SPEC.md#evals-how-often-the-models-get-it-right)

### against

```leash,fragment
eval "<title>" {
  against <Agent input>: [<agent>, <agent>, ...]
  ...
}
```

**Meaning.** The same cases are played by each agent in turn, through an
input of type `Agent` of the workflow (not given in `run`). The report is one
column per agent, then a choice: of the agents that hold every `at least`,
the cheapest, else the fastest. Each agent must need nothing handed to it.

**Example.**

```leash
use roles { owner }

agent small { provider: local  model: hub::text::qwen_0_5b }
agent big   { provider: local  model: hub::text::qwen3_4b }

workflow main(name: Text, brain: Agent = small) -> Text {
  agent: brain
  on fail { retry 1  notify owner "No note for {name}"  abort }
  note: Text = task draft {
    goal: "One welcome sentence to {name}"
    ensure note.contains(name)
  }
  return note
}

eval "which model writes the note" {
  against brain: [small, big]
  cases [{ name: "Ana" }, { name: "Louis" }]
  run main(name: case.name) as owner
  times 3
  score "named": result.contains(case.name) at least 90%
}
```

[SPEC §9, One eval, several models](https://github.com/nooticr/leash/blob/main/SPEC.md#one-eval-several-models-against)

### Eval templates

```leash,fragment
eval <name>(<input>: <type> [= <default>], ...) { ... }
eval "<title>" = <name>(<values>)
```

**Meaning.** An eval written with inputs is a template: it is not played. Each
`eval "title" = name(values)` is an eval made from it, as if the template were
written out with the values in. `cases from <input>` and `times <input>`
take values written out. `case` and `result` cannot be inputs.

**Example.**

```leash
use roles { owner }

agent small { provider: local  model: hub::text::qwen_0_5b }
agent big   { provider: local  model: hub::text::qwen3_4b }

workflow main(name: Text, brain: Agent = small) -> Text {
  agent: brain
  on fail { retry 1  notify owner "No note for {name}"  abort }
  note: Text = task draft {
    goal: "One welcome sentence to {name}"
    ensure note.contains(name)
  }
  return note
}

eval notes(brain: Agent, rounds: Int = 3) {
  cases [{ name: "Ana" }, { name: "Louis" }]
  run main(name: case.name, brain: brain) as owner
  times rounds
  score "named": result.contains(case.name) at least 90%
}

eval "on the small model" = notes(small)
eval "on the big model, five rounds" = notes(big, rounds: 5)
```

[SPEC §9, One eval, played with different values](https://github.com/nooticr/leash/blob/main/SPEC.md#one-eval-played-with-different-values)

### eval live

```leash,fragment
eval live "<title>" sample <N>% {
  [workflow <name>]
  judge <agent>
  score "<name>": "<what the judge says yes to>" [at least <N>%]
  ...
}
```

**Meaning.** Scores what the program really did. A run is in the share when
a hash of the eval's name and the run's id falls under `N%`, so the same runs
are always chosen. For each finished run in the share (ended `done`; only the
runs of `workflow` when it is given), the judge is shown the inputs, the
calls and the result, read from the journal, and answers each `score` yes or
no. The judge is the only model call; it is written in a journal of its own
under `runs/scores/`. `leash score <program>` does it for the runs not yet
scored (`leash serve` does it by itself); `leash scores <program>` says how
often each score held, the latest misses and what the judge cost, and exits 1
when a score is under its `at least`.

**Example.**

```leash
use roles { owner }

agent writer  { provider: local  model: hub::text::qwen_0_5b }
agent referee { provider: local  model: hub::text::qwen_0_5b }

workflow main(name: Text) -> Text {
  agent: writer
  note: Text = task draft {
    goal: "One welcome sentence to {name}"
    ensure note.contains(name)
  }
  return note
}

eval live "tone" sample 10% {
  workflow main
  judge referee
  score "polite": "The sentence is polite and warm" at least 90%
}
```

[SPEC §9, Live scoring](https://github.com/nooticr/leash/blob/main/SPEC.md#live-scoring-eval-live)

### trial

```leash,fragment
trial <name> {
  agent: <the agent of today>
  tries: <another> <N>% [, <another> <N>%]
  [by: <an input of the run, or a field of one>]
}
```

**Meaning.** A share of the real runs have another agent in the place of one.
Which is drawn as the run begins, by a hash of the trial's name and of what
`by:` reads (the run's id, unsaid), and written on its first line. The agent
keeps its name: its policies, limits and approvals hold for the variant. The
program is checked with each variant in the agent's place. A test and an eval
draw nothing: `trial <name> takes <agent>` in a test, `--trial name=agent` for
`leash eval` and `leash run`. `leash trial <program>` says what each gave
and whether more than chance tells them apart.

**Example.**

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }
agent terse from writer { system: "You answer in one sentence." }

trial terse_notes {
  agent: writer
  tries: terse 25%
  by:    name
}

workflow main(name: Text) -> Text {
  agent: writer
  note: Text = task draft {
    goal: "One welcome sentence to {name}"
    ensure note.contains(name)
  }
  return note
}
```

[SPEC §9, Two agents on real runs](https://github.com/nooticr/leash/blob/main/SPEC.md#two-agents-on-real-runs-trial)

## Common mistakes the compiler refuses

Each program below is refused by `leash check`. The compiler names the line
and, for a misspelt name, the closest one. The full list is in
[SPEC §10](https://github.com/nooticr/leash/blob/main/SPEC.md#10-what-the-compiler-refuses).

### A task with no ensure

A task written out says what "ready" means.

```leash,fails
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  task draft -> note: Text {
    goal: "A welcome note for {name}"
  }
  return note
}
```

```text
main.leash:5:8: task `draft` has no `ensure`: nothing says what "ready" means
       5 |   task draft -> note: Text {
```

The compiler says:
`task draft has no ensure: nothing says what "ready" means`. Fix: add `ensure note.contains(name)`, or write the short form
`let note = task "A welcome note for {name}"`.

### A task held by a judge alone

A `judge` is a model; a task needs at least one check the engine computes.

```leash,fails
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  task draft -> note: Text {
    goal: "A welcome note for {name}"
    ensure judge "the note is warm"
  }
  return note
}
```

```text
main.leash:5:8: task `draft` rests on `judge` alone: add a check the runtime computes itself
       5 |   task draft -> note: Text {
```

Fix: add a computed check beside it, such as `ensure note.words <= 40`.

### A task with no agent

With several agents, or one that takes inputs, a task must know whose it is.

```leash,fails
agent a { provider: local  model: hub::text::qwen_0_5b }
agent b { provider: local  model: hub::text::qwen3_4b }

main(name: Text = "Ana") {
  return task "A welcome note for {name}"
}
```

```text
main.leash:5:3: task `answer` has no agent: add `by: name`, or `agent: name` on a workflow above
       5 |   return task "A welcome note for {name}"
```

Fix: `agent: a` in the workflow, or `by: a` in the task.

### A task that can leak

It reads private data and untrusted text, and is offered a tool that reaches
the network, even one that only reads (a search is a request, and what it asks
is a message): an injected instruction could send what it read out.

```leash,fails
use roles { owner }

agent writer { provider: http  url: "http://agent.invalid" }

type Ticket { id: Text, email: Text pii(email), body: Text untrusted }

api crm {
  url: "https://api.crm.example/v2"
  tool find(id: Text) -> Ticket reads get "/tickets/{id}" "Find a ticket."
  tool search(id: Text, q: Text) -> Text reads post "/tickets/{id}/search" "Search a ticket's history."
}

main(id: Text = "t1") {
  agent: writer
  call find(id: id) -> t: Ticket
  let to = t.email
  said: Text = task write {
    goal:  "Write a note for {to} that answers: {t.body}"
    tools: [search]
    ensure said.contains(to)
  }
  return said
}
```

```text
main.leash:17:21: task `write` reads private data (the field `email` of `Ticket`, marked private) and untrusted text (the field `body` of `Ticket`, marked untrusted), and is offered `crm.search` (it reaches api.crm.example). Text from outside can tell the agent to send what it read out through a tool: that takes all three. Have a person approve each call (`approve tool_call crm.search by <role>` in the `policy`), give the tool to a task that reads one of them, or hand the task only what it needs
      17 |   said: Text = task write {
```

The compiler says: `task write reads private data (…) and untrusted text (…),
and is offered crm.search (it reaches api.crm.example)`. Fix: `approve tool_call
crm.search by owner` in the `policy`, or give the tool to a task that reads only
one of the two.

### An on fail that tells nobody

No failure is silent: an `on fail` must `notify` or `ask` someone.

```leash,fails
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  on fail { retry 2  abort }
  return task "A welcome note for {name}"
}
```

```text
main.leash:7:3: `on fail` must `notify` or `ask` someone: no failure is silent
       7 |   on fail { retry 2  abort }
```

Fix: `on fail { retry 2  notify owner "No note for {name}"  abort }`.

### on fail actions out of order

The order is `retry`, `escalate to`, `notify`, then one `ask` or `abort`.

```leash,fails
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  on fail { notify owner "failed"  retry 2  abort }
  return task "A welcome note for {name}"
}
```

```text
main.leash:7:3: `on fail` is played in this order: `retry`, then `escalate to`, then `notify`, then one `ask`, `skip` or `abort`: `retry` is out of place
       7 |   on fail { notify owner "failed"  retry 2  abort }
```

Fix: `on fail { retry 2  notify owner "failed"  abort }`.

### A field that does not exist

```leash,fails
type Lead { name: Text, size: Int }

main {
  let lead = Lead { name: "Nord", size: 4 }
  say "{lead.sight}"
}
```

```text
main.leash:5:14: Lead has no field `sight` (it has: name, size)
       5 |   say "{lead.sight}"
```

The compiler says: `Lead has no field sight (it has: name, size)`.

### A method from another language

`.length`, `.size` and `.count` are `.len` in Leash.

```leash,fails
main(names: List<Text> = ["a"]) {
  say "{names.length}"
}
```

```text
main.leash:2:14: a List<Text> has no `.length` (did you mean `len`?)
       2 |   say "{names.length}"
```

The compiler says: `a List<Text> has no .length (did you mean len?)`.

### An optional value read as if it were there

```leash,fails
main(note: Text? = none) {
  let n = note.len
  say "{n}"
}
```

```text
main.leash:2:15: `.len` is read of a Text?, which may be none: read it with `?.len`, say what stands for none with `??`, or `match` it and name what is there (`none => ..., it => it.len`)
       2 |   let n = note.len
```

Fix: `note?.len ?? 0`, or read it inside `if note != none { ... }`.

### A word that is not one of the choices

```leash,fails
type Kind = "billing" | "bug"

main(kind: Kind = "bug") {
  if kind == "bugg" { say "bug" }
}
```

```text
main.leash:4:6: "bugg" is not a Kind: it is one of "billing", "bug"
       4 |   if kind == "bugg" { say "bug" }
```

The compiler says: `"bugg" is not a Kind: it is one of "billing", "bug"`.

### A match that leaves a value out

```leash,fails
type Kind = "billing" | "bug" | "question"

main(kind: Kind = "bug") {
  let cost = match kind {
    "billing" => 10
    "bug" => 5
  }
  say "{cost}"
}
```

```text
main.leash:4:14: this `match` on a Kind leaves out "question": give each an arm, or end with `_ => ...` for the rest
       4 |   let cost = match kind {
```

Fix: add `"question" => 5`, or end with `_ => 5`.

### An if that gives a value with no else

```leash,fails
main(n: Int = 3) {
  let size = if n > 2 { "big" }
  say size
}
```

```text
main.leash:2:14: an `if` that gives a value has an `else`: there is a value either way
       2 |   let size = if n > 2 { "big" }
```

Fix: `if n > 2 { "big" } else { "small" }`.

### A Number where an Int is expected

A `Number` need not be whole, and what is lost when it is made so is for the
program to say.

```leash,fails
main(names: List<Text> = ["Ana", "Bo", "Cy", "Di"], share: Number = 0.5) {
  let middle = names.len * share
  say names.at(middle)
}
```

```text
main.leash:3:12: the number given to `.at` is a Number, where an Int is expected
       3 |   say names.at(middle)
```

Fix: `names.at(middle.round)`, or `.floor`, or `.ceil`.

### A while loop

There is no `while`.

```leash,fails
main {
  let n = 0
  while n < 3 { say "{n}" }
}
```

```text
main.leash:3:3: there is no `while`: `repeat until <condition> { ... }` goes round until it holds, `for x in xs { ... }` goes over a list
       3 |   while n < 3 { say "{n}" }
```

Fix: `for i in range(1, 3) { ... }`, or `repeat until …` over a value carried
with `previous(...)`.

### A name read before it is made

The order of the text is the order of the run.

```leash,fails
main {
  say "{total}"
  let total = 3
}
```

```text
main.leash:2:9: `total` is read before anything produces it (did you mean `today`?)
       2 |   say "{total}"
```

Fix: move the `let` above the `say`.

### A name given twice

A name is given once in a workflow.

```leash,fails
main {
  let x = 1
  let x = 2
  say "{x}"
}
```

```text
main.leash:3:7: `x` is already defined in this workflow
       3 |   let x = 2
```

Fix: give the second value another name.

### A step after return

```leash,fails
main {
  return "done"
  say "too late"
}
```

```text
main.leash:2:3: `return` ends the workflow: the steps after it would never be played
       2 |   return "done"
```

Fix: put the `say` before the `return`.

### A break outside a loop

```leash,fails
main {
  if true { break }
  return "done"
}
```

```text
main.leash:2:13: `break` stands outside any loop: it leaves the innermost `for` or `repeat` around it, in its own workflow
       2 |   if true { break }
```

Fix: `break` and `continue` leave a `for` or a `repeat`; a workflow that must
stop early says `fail "..."`.

### A start that is never awaited

```leash,fails
workflow helper(x: Text) -> Text { return x }

main {
  start helper("a") -> job
  return "never awaited"
}
```

```text
main.leash:4:3: `start helper(...) -> job` is never awaited before the block hands something out: write `await job -> name` first
       4 |   start helper("a") -> job
```

Fix: `await job -> out` before the `return`, in the same block.

### A workflow with no result type

```leash,fails
workflow greet(name: Text) {
  return name
}
```

```text
main.leash:1:10: workflow `greet` says what it returns, between its inputs and its `{`: `workflow greet(...) -> Text { ... }` (a `Text`, an `Int`, a type of the program). `main { ... }` needs no type: it returns what it returns
       1 | workflow greet(name: Text) {
```

Fix: `workflow greet(name: Text) -> Text { ... }`. Only `main` may leave
the type out.

### Values in a label

A `label` is fixed text.

```leash,fails
use roles { owner }

main(name: Text = "Ana") {
  ask owner -> ok: Approval { label: "Send to {name}?" }
}
```

```text
main.leash:4:3: a label is plain text, the same in every run: it cannot hold `{...}`. What differs goes in `show:` (or in the `goal` of a task)
       4 |   ask owner -> ok: Approval { label: "Send to {name}?" }
```

Fix: `ask owner -> ok: Approval { label: "Send this note?"  show: name }`.

### A key written in the file

`key:` takes the NAME of a variable, never the key itself.

```leash,fails
agent writer { provider: anthropic  model: "a-model"  key: "sk-123" }

main { return "x" }
```

```text
main.leash:1:55: `key:` names the environment variable that holds the key, written without quotes (`key: MY_API_KEY`); the key itself is never written in a program
       1 | agent writer { provider: anthropic  model: "a-model"  key: "sk-123" }
```

Fix: `key: ANTHROPIC_API_KEY`, and put the key in the environment or in a
`.env` file beside the program.

### A tool that is not declared

```leash,fails
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  agent: writer
  task draft -> note: Text {
    goal: "A note for {name}, looked up with search"
    tools: [search]
    ensure note.exists
  }
  return note
}
```

```text
main.leash:7:13: tool `search` is not declared (`tools name { use: [search] }`)
       7 |     tools: [search]
         |             ^^^^^^
```

Fix: declare it, for example `tools web { url: "https://…/mcp"  use: [search] }`.

### Untrusted text given to a tool that acts

```leash,fails
agent reader { provider: local  model: hub::text::qwen_0_5b }

type Mail { from: Text, body: Text untrusted }

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool reply(to: Text, text: Text) -> Text once post "/replies" "Send a reply."
}

main(mail: Mail = Mail { from: "a@b.c", body: "hi" }) {
  agent: reader
  let text = task "A reply to: {mail.body}"
  call reply(to: mail.from, text: text) -> sent: Text
  return sent
}
```

```text
main.leash:14:3: `call reply` acts, and its input `text` is untrusted text: the result `text` of task `text`, which read the field `body` of `Mail`, marked untrusted. Text someone outside the program wrote must not choose what a tool that acts is given: narrow it to a choice type, pick it among the program's own values, say why it is safe with `.vouch("...")`, or have a person approve each call (`approve tool_call shop.reply by <role>` in the `policy`)
      14 |   call reply(to: mail.from, text: text) -> sent: Text
```

Fix: narrow the text to a choice type, pick the reply among the program's
own texts, `.vouch("why it is safe")`, or have a person approve each call in
the policy (see [untrusted, acts and reads](#untrusted-acts-and-reads)).

### An fn with a capital letter

```leash,fails
fn Double(n: Int) -> Int = n * 2

main { say "{Double(2)}" }
```

```text
main.leash:1:4: fn `Double`: an `fn` begins with a small letter; a capital begins a type or the shape of an enum
       1 | fn Double(n: Int) -> Int = n * 2
```

Fix: `fn double(n: Int) -> Int = n * 2`. Capitals begin types and enum
shapes.

## CLI at a glance

`<program>` is a directory holding a `main.leash`, or a `.leash` file. With
no program, `leash run` uses the current directory.

| Command | What it does |
|---|---|
| `leash new <dir> [--agent anthropic\|local]` | a program to start from; with `--agent`, one that asks a model, with a test that needs none |
| `leash new --list` | the examples that are inside `leash`, each with a line on what it is |
| `leash new <dir> --from <example>` | that example, written into `<dir>` (new, or empty) with the next steps; refused with `--agent` |
| `leash new --workspace <dir>` | an organization to start from: two members that talk by a signal, with their tests |
| `leash check <program-or-workspace>` | what the compiler refuses; for a workspace, each member and how they fit (signals heard and never said, declared twice, rings between members) |
| `leash org <workspace> [--format text\|mermaid\|json]` | how the whole organization works: members, agents, roles, signals between them, schedules, questions, adjustable rules |
| `leash analyze <program> [--json yes] [--deny warnings]` | every error at once, and what is legal but probably not meant |
| `leash fmt <file-or-dir> [--check yes]` | one layout for every program |
| `leash doc [program] [--out DIR] [--format md\|html] [--all yes] [--check]` | a page for each module and an index: each declaration's signature, `///` text, place and whether it is `public`; `--check` exits 1 on a `public` declaration with no `///` |
| `leash lsp` | a language server, for an editor |
| `leash webhook <program> <path> --body FILE [--event NAME] [--id ID] [--to URL]` | what a `webhook` makes of a call, with no service and nothing begun; with `--to`, signs it and sends it |
| `leash mcp <program> [--runs DIR] [--model MODEL]` | the workflows that say `mcp: yes`, as the tools of an assistant on this machine that starts the command ([On your own machine](ch15-02-serving.md#on-your-own-machine-leash-mcp)) |
| `leash dap` | a step debugger, for an editor: a test or a run, step by step ([Debugging](ch14-03-debugging.md)) |
| `leash repl [program]` | Leash a line at a time: an expression's value and type; `let`, `fn`, `type`, `enum` kept; the program's declarations there; no model, tool or person reached |
| `leash test <program-or-workspace> [--holes fail\|off\|ask]` | plays the `test` blocks (every member's, for a workspace), then says which wrong results the checks would let through |
| `leash test <program> --from RUN.jsonl [--name NAME] [--into FILE]` | writes the run of that journal as a `test`: what each agent, tool, judge and person answered, and what came of it. It is played before it is given, and one that does not pass is not kept (exit 1). `--into`: added at the end of that file of the program ([A run that happened, as a test](ch14-01-tests.md#a-run-that-happened-as-a-test)) |
| `leash test <program-or-workspace> [--filter TEXT] [--coverage yes\|json] [--coverage-out FILE] [--coverage-min N]` | `--filter`: only the tests whose name holds the text, and how many were left out; `--coverage`: what of the plan the tests played, each workflow's steps never played and branches never taken (`if`, `else`, `match` arm, loop, `break`, `continue`, `on fail`, `on error`, an approval never answered no) at file:line, and a total percentage; `json` alone on stdout, `--coverage-out` to a file; `--coverage-min N` exits 1 under N percent |
| `leash eval <program> [--eval NAME] [--times N] [--case ID] [--parallel N] [--model MODEL] [--against A,B] [--out FILE]` | plays the `eval` blocks on real models; exits 1 when a score is under its `at least` |
| `leash run [program] [workflow] [name=value ...]` | runs a workflow (`main` by default); flags below |
| `leash plan <program> [--workflow NAME] [--format text\|json]` | the plan, before anything runs; `json`: each workflow as a tree of steps (`addr`, `name`, `kind`, `file`, `line`, a task's `agent` and `ensure` count, an ask's `role`, an `if`'s two `branch`es, `children`) |
| `leash explain <program> [--test NAME] [--task NAME] [--unsaid yes]` | what the program leaves to the engine, and what each agent is sent, word for word |
| `leash status <RUN.jsonl> [program] [--watch yes] [--format text\|json] [--values yes]` | the state of a run; `--values yes`, with `json`: what it was given and what each step gave, whole; `json`: each step's `state`, `attempts`, model, tokens, `ensures`, `output` and `asks`, and with the program, `graph`: the plan with each step's state, `skipped` and `not played` included |
| `leash answer <RUN.jsonl> <ask-id> <approve\|reject\|retry\|provide\|abort> --as ROLE [--who NAME] [--value JSON]` | answers a run's question; `--who` names the person (`run` takes it too: who started the run) |
| `leash policy show <program>` | what each agent may do with each tool: the program's policy and each `policy for` |
| `leash answer <RUN.jsonl> <ask-id> approve\|reject --always [run] [--when COND] --as ROLE [--program DIR]` | answers a rule's question, and sets the rule for calls like it from now on; `run`: for the rest of this run only |
| `leash rules <program> [--runs DIR]` | the rules the owner can adjust: the code, what is set now, every scope it can be set for, the history |
| `leash rules <program> set <rule> <level> [for <scope>] [when <cond>] --as ROLE [--reason TEXT]` | changes a rule while the program runs, for every call or one tool, set, agent or workflow, within the bounds in the code |
| `leash rules <program> reset <rule> [for <scope>] --as ROLE` | gives a rule (or one scope of it) back to the code |
| `leash cancel <program> <RUN.jsonl> --as ROLE [--reason TEXT] [--spawned yes]` | tells a run to stop |
| `leash cancel <program> --workflow NAME --as ROLE [--runs DIR]` | every run of that workflow that has not ended |
| `leash pause <program> [RUN.jsonl] --as ROLE [--reason TEXT] [--workflow NAME] [--runs DIR]` | a run, a workflow's or the program's do nothing new until resumed; with no `--as`, says what is paused |
| `leash resume <program> [RUN.jsonl] --as ROLE [--workflow NAME] [--runs DIR]` | lets it go on, each run from where it was |
| `leash tell <program> <RUN.jsonl> TEXT --as ROLE [--step NAME] [--by PERSON]` | says something to the agents at work in a run, read before their next turn |
| `leash runs [DIR] [--state STATE] [--workflow NAME] [--since 7d] [--last 50] [--json yes]` | the runs of a folder: where each stands, what it waits for or why it ended, what it cost |
| `leash audit <program> <RUN.jsonl> [--verify] [--pubkey HEX] [--head HASH] [--format json]` | was the whole plan played? and is the journal as the run wrote it (a chain of hashes, signatures where the policy signs, and the head kept beside it in `.heads/`, or the one given with `--head`); exits 1 on the first line edited, removed or added, or on a journal cut back behind its head (`--verify`: also on a journal not chained, or signed and not checked), 2 for a run not ended |
| `leash policy check <program> --against RUNS [--format json] [--settings code\|board]` | what the policy would have done to the calls of real past runs (refused, asked, notified, let through) against what happened; nothing is called |
| `leash trial <program> [name] [--runs DIR] [--since DATE] [--format json]` | what each agent of a `trial` gave on the runs that drew it, and whether more than chance tells them apart |
| `leash tune <program> <task\|agent> --limit "2.00 USD"\|--plays N [--by AGENT] [--eval TITLE] [--tries 8] [--times N] [--parallel N] [--runs DIR] [--format json]` | other words for a task's `goal` or an agent's `system`, tried on half the cases of an eval and judged on the other half; one that does better is a proposal of `leash learn` |
| `leash score <program> [--runs DIR] [--eval NAME]` | scores the share of finished runs an `eval live` names, with its judge |
| `leash costs <program> [--runs DIR] [--by workflow\|step\|agent\|model\|version\|tenant\|day] [--since DATE] [--until DATE] [--format text\|json\|csv]` | what runs spent across every run in DIR: per group the runs, model turns, input, output and cache-read tokens, money (each currency apart) and tool calls, most money first, with a total (read-only; no model) |
| `leash costs <RUN.jsonl> [--turns yes] [--format text\|json\|csv]` | what one run spent, step by step, the dearest first: turns, tokens read afresh, written to and read back from the provider's cache, tokens written, money; `--turns`: every turn in order |
| `leash scores <program> [--runs DIR] [--format json]` | what the live scoring found; exits 1 when a score is under its `at least` |
| `leash steps <program> [--runs DIR] [--since 7d] [--workflow NAME] [--all-versions yes] [--json yes]` | per task across finished runs: attempts, first-try pass rate, refusing `ensure`s, judge refusals, escalations, tokens and money per agent, and whether the small model holds it (read-only; thresholds `--holds-first-try`, `--holds-escalation`, `--hand-over-escalation`, `--hand-over-first-try`, `--min-runs`) |
| `leash adopt <program> <RUN.jsonl> [--workflow NAME] [--as NAME]` | keeps a workflow an agent wrote in that run as `workflows/NAME.leash`, for a person to read; never writes over a file |
| `leash history <RUN.jsonl>` | the points of a run one can go back to |
| `leash fork <program> <RUN.jsonl> --to NEW.jsonl [--failed \| --before STEP \| --at EVENT] [--set STEP=JSON ...] [--as ROLE] [--instead yes [--reason WHY]]` | a new run from a point of an old one, with an input, a step's result or a `let` changed; `--failed`: from what failed in it, all that ended kept; `--instead yes`: in the place of the old run, which ends and puts right what it did after that point |
| `leash trace <RUN.jsonl> [--to URL] [--out FILE] [--service NAME] [--trace-words yes] [--trace-events yes\|pieces]` | the run as OpenTelemetry spans; `--trace-words yes`: with what the models and the tools were given and said, and what each step gave; `--trace-events yes`: with each beginning, event and end as a log record; `--trace-events pieces`: and the pieces of the models' answers, where they were kept |
| `leash serve <program> --trace URL [--trace-words yes] [--trace-events yes\|pieces] [--service NAME]` | what the runs do, sent to an OTLP collector while they do it; `--trace-events yes`: [what begins and happens as it does](ch15-02-serving.md#what-begins-and-happens-as-it-does), and with `pieces` each piece of a model's answer |
| `leash migrate <program> <RUN.jsonl> [--as ROLE] [--dry-run yes]` | carries a waiting run to the program as it is now |
| `leash versions [prune] <program> [--runs DIR]` | the versions runs are on; prune those no run needs |
| `leash versions plan <program> [--runs DIR] [--json yes] [--check yes]` | before deploying: which waiting runs would move and why others would not; `--check yes` exits 1 if any would stay on an earlier version |
| `leash versions migrate <program> [--runs DIR] [--dry-run yes] [--approve yes] [--run ID] [--as WHO]` | moves the waiting runs the compiler proves safe, as the policy's `migrate waiting runs` says; `--approve yes` is the owner approving |
| `leash serve <program-or-workspace> [--port 7700] [--host H] [--runs DIR] [--stream yes] [--open yes] [--max-runs N] [--max-connections 1024] [--drain-timeout 25] [--log text\|json] [--metrics token\|open\|off] [--keep-alive 5] [--keep-alive-requests 1000] [--rate-limit N/s] [--rate-burst N]` | the HTTP server: runs, schedules, signals, exposed workflows; a workspace serves every member in one process, each at `/members/<name>/` with its own folder `<runs>/<name>/`. SIGTERM drains it; `GET /metrics` for Prometheus; `--log json` one JSON object a line; connections are kept open between requests (`--keep-alive` seconds idle); `--rate-limit` caps each caller of the owner's routes (429 + `Retry-After`) |
| `leash schedule <program>` | when each scheduled workflow begins next |
| `leash team <program> [--runs DIR]` | the team's goal, figures, targets and runs |
| `leash emit <program-or-workspace> <signal> --as ROLE [--value JSON] [--id ID] [--type T] [--subject S] [--source S] [--time MOMENT] [--expires 30m]` | says from outside that something happened (to every member that hears it, for a workspace) |
| `leash signals <program> [NAME \| drop NAME [ID]] [--where CONDITION]` | the signals kept for runs under way that wait for one, or have not come to their wait; `drop`: taken back, and not sent on where it had not gone yet |
| `leash tick <program> [--runs DIR]` | begins the runs of gathered signals |
| `leash notes <program> [workflow] [set NAME JSON \| clear [NAME]]` | what workflows keep between runs |
| `leash carried <program> [queue [state]] [--figures]` | work carried to later runs; `add`, `release`, `ready`, `drop`, `close`; `drop --where …`: each item that is so; `--figures`: work figures |
| `leash locks <program> [release NAME [KEY]]` | the locks runs hold and wait for; `release`: lets go of one whose run is gone |
| `leash doctor <program>` | the keys and addresses this machine must hold, and the model servers |
| `leash models` | the catalogue of models a program can name |
| `leash models lock\|check <program>` | writes `models.lock`; says whether a locked model changed |
| `leash tools lock\|check <program>` | writes `tools.lock`; says whether a locked tool changed |
| `leash fetch [program] [--update yes] [--key HOST[:PORT]=VARIABLE ...]` | fetches the program's packages from git into `.leash/packages`, and the [documents it names by an address](ch13-04-documents.md) into `.leash/documents`, and writes `packages.lock` (each package at its commit, each with a sha256); the only command that fetches them. `--update yes`: each tag, branch, range and document looked up again. `--key`: the variable that holds the key of a host, sent to that host alone |
| `leash tools add <program> <package> --from npm\|pypi\|crates` | adds a packaged MCP server as a set of tools, its version pinned and its tools listed |
| `leash tools add <program> <document> --from openapi [--as NAME] [--only WHAT,WHAT]` | writes an `api` with its tools and types from a service's OpenAPI document, a file or an address, into a file of the program |
| `leash tools add <program> <file>.proto [--from proto] [--as NAME] [--only WHAT,WHAT]` | the same from the `.proto` of a service that speaks gRPC, a file in the program's folder |
| `leash prepare <program> [--rebuild yes]` | fetches models and builds their servers now |
| `leash clean [--keep <program>] [--servers yes] [--dry-run yes]` | removes the downloaded models (all, or all but those `--keep`'s program names), half-done downloads, and with `--servers yes` the built model servers; prints what it frees |
| `leash prune <program> [--runs DIR] [--dry-run yes]` | carries out `keep` and `redact` on finished runs |
| `leash docker <program> [--name NAME] [--port 7700]` | writes a Dockerfile, a .dockerignore and a compose.yaml |
| `leash --version`, `leash help` | the version; every command |

Flags of `leash run`:

| Flag | Meaning |
|---|---|
| `name=value`, `name=@file` | an input; `@file` gives a file's text |
| `--as ROLE` | the role the run is started as |
| `--input JSON`, `--context JSON` | inputs or context as JSON |
| `--journal RUN.jsonl` | keep the run, to resume, answer or play it again |
| `--quiet yes` | print only what the program says and its result |
| `--stream yes\|thinking` | the models' answers as they come, on the error output |
| `--view tree\|lines` | the plan as a live tree, or one line an event |
| `--unchecked fail` | end in failure (4) when the run took a text no check read |
| `--background yes` | start the run and return at once |
| `--trace URL` | send the run's trace to an OTLP collector when it ends; said several times, to each; the variable `LEASH_TRACE` says it for every `run` and `serve`, and `--trace no` sends none; `--trace-events yes` beside it tells what begins and happens as it does, `--trace-events pieces` the pieces of the models' answers too |
| `--env-file FILE` | where keys come from, before the environment and `.env` |

Exit codes: `0` done, `2` waiting for a person, `3` cancelled, `1` failed or
refused, `4` with `--unchecked fail` when a text went unchecked.

```sh
leash new hello && cd hello
leash check
leash test
leash run name=Ana --quiet yes
leash run --journal runs/r1.jsonl        # keep the run
leash status runs/r1.jsonl
```

[SPEC §13](https://github.com/nooticr/leash/blob/main/SPEC.md#13-the-tools-around-the-language)
