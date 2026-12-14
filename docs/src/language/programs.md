# Programs and workflows

This chapter is about the shape of a program: files, workflows, and the steps that
need no model. The chapters of this guide follow the order of the
[specification](https://github.com/nooticr/leash/blob/main/SPEC.md), and each ends with the specification's own text on its
subject; the sections before that are short tours with examples that the test suite
keeps compiling.

## The language at a glance

Every snippet below comes from [`examples/tour`](https://github.com/nooticr/leash/blob/main/examples/tour/main.leash) or
[`examples/verified`](https://github.com/nooticr/leash/blob/main/examples/verified/main.leash), which the test suite
keeps compiling. [`SPEC.md`](https://github.com/nooticr/leash/blob/main/SPEC.md) is the reference.

### Short when the work is simple

*SPEC [§4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task), [`examples/chain`](https://github.com/nooticr/leash/blob/main/examples/chain/main.leash).* A task written as a call has its goal where its name would be, and is named
after what it makes: `let figures = task "..."`, `let kind: Kind = task
"..."`, `return task "..."`. A program with one agent need not name it, and
one that writes no `on fail` gets three attempts and a failure that is
told. Braces after the goal take what any task takes (`tools`, `ensure`,
`fix`, `on fail`). The cookbook's five workflows written this way are half
the lines of their Python ([`compare/`](https://github.com/nooticr/leash/blob/main/compare/README.md)); played for
real they were as wrong as the Python where nothing checks a result, and
said so no more than it does. Short is for starting; what holds a result is
still an `ensure`. The same page has the other face-off: the checks
written in Python by hand, on Claude Haiku 5.5. It does as well to one run
in twenty-five, in as many lines and a helper of 58; what the language
spares is the helper and what its first version got wrong.

### Nothing the agent is told is hidden

*SPEC [§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs).* `leash explain` plays
the tests and prints each turn as the engine made it: the message word for
word, the shape the model is held to, and what a refusal adds to the next
attempt. It begins with what the program leaves to the engine and no line
of it says: who does a task, what holds its result, what happens when it
fails, what a loop tells its tasks (`--unsaid yes` for that part alone).
What the engine adds after a goal, the goal may say itself: `{checks}` is
the list its result is held to and, in a `repeat`, `{rounds}` what the
loop aims for with what the earlier rounds handed in. Each is put where
the goal names it, and a reader of the file alone then knows what the
model is told.

### Steps that need no model

*SPEC [§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches).* `call` uses a tool directly, with no
model turn spent. `let`, `if`/`else if`, `for`, `repeat up to N until`,
`repeat until` (no ceiling of its own: the policy's `limit rounds` stands
over it), `parallel { }`, `say`, `wait` and `fail` are ordinary control
flow, and workflows nest: `run` plays another workflow as one step. An `fn`
may call itself as deep as the policy allows (a call that comes last costs
no depth): the language is Turing complete, and `examples/universal` runs a
Brainfuck interpreter written in it. What a run may still spend is in the
policy (SPEC [§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), *Computing without a bound*).

```
call find_contact(email: email) -> who: Contact
let first = who.name.split(" ").first

tone = if line.words > 15 { yield "long" } else if line.words > 8 { yield "medium" } else { yield "short" }
```

## A program over folders

Every `.leash` file under a program's directory is part of it; nothing is
imported. A file in a folder is a module, named by its path:

```
main.leash                    the program's top: model, agents, roles, main
workflows/email.leash         workflows::email
tasks/writing.leash           tasks::writing
tools/search/web.leash        tools::search::web
```

A file reads by its plain name what is declared in its own module or in any
folder above it, so everything in `main.leash` is visible everywhere. It
reaches anything else by its path. What a module declares is its own, and so
are the modules below it, unless it says `public`:

```
// tasks/writing.leash
public task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}"
  ensure note.contains(name)
}

task polish(t: Text) -> better: Text { ... }      // only tasks::writing and below

// workflows/email.leash
public workflow welcome_mail(name: Text, company: Text) -> Text {
  agent: here                                     // from main.leash, by its plain name
  on fail { notify owner "The welcome mail failed"  abort }
  run tasks::writing::welcome(name, company) -> note
  ...
}
```

Reaching `tasks::writing::polish` from `workflows::email` is refused, and the
error says to mark it `public`. A folder with a `main.leash` of its own is
another program and is not read. [`examples/project`](https://github.com/nooticr/leash/tree/main/examples/project/) is
laid out this way.

## The specification: a program

<!-- spec:begin "1. A program" level=3 -->

### 1. A program

```
leash new hello        # a program to start from
cd hello
leash run              # plays its workflow `main`
leash run name=Ana     # with an input
```

`leash new hello --agent anthropic` (or `--agent local`) writes a first agent
instead: one task, its checks, and a test that plays them with no model and
no key. `leash test` passes at once; `leash run` says what is missing for a
real run (the variable that holds the key, and the `.env` to put it in) and
the program comes with a `.gitignore` that keeps that file out of version
control. `--agent local` needs no key: the engine fetches a small model the
first time it runs.

```
workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}
```

An agent is asked in one line, and three calls in a row are three lines:

```
agent writer { provider: local  model: hub::text::qwen_3b }

main(report: Text) {
  let figures = task "The figures of this report, one a line:\n{report}"
  let sorted  = task "These lines, the largest figure first:\n{figures}"
  return task "A markdown table of:\n{sorted}"
}
```

Each `task "..."` is a call to the program's agent: tried again twice if it
fails, put on record, and played by a test with no model. What it is held
to, and how to hold it to more, is [§4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task).

`leash run [program] [workflow] [name=value …]` runs a program as any language
does: with no program, the one in this directory; with no workflow, the one
named `main` (or the first); inputs written `name=value`; as the first role
that may run it, unless `--as` says who. `--quiet yes` prints only what the
program says and its result; `--journal file` keeps the run, to follow it,
answer it or play it again.

A workflow that hands nothing to an agent and asks nobody anything is plain
computing: it needs no agent, no role, no `ensure`, no failure policy. The
demands of [§4](https://github.com/nooticr/leash/blob/main/SPEC.md#4-workflow-and-task) and [§10](https://github.com/nooticr/leash/blob/main/SPEC.md#10-what-the-compiler-refuses) begin with the first `task` or `ask`. If such a
workflow fails where nobody is watching (begun by a schedule, a `spawn`, a
signal, the server), the role it was started as is told.

`name=@file` gives the text of a file, for an input too long for a line:
`leash run report=@notes/q3.md`. (A text that begins with `@` is written
`name=@@...`.)

An input given as `name=value` is read as what the workflow declares it to
be: `name=42` is the text "42" for a `Text`, the number for an `Int`, and
`checker=senior` is the agent of that name for an `Agent` ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)).

Five steps need no agent:

| Step | What it does |
|---|---|
| `let name = value` | gives a name to a value |
| `call tool(name: value) -> out: Type` | the engine calls a tool itself, with no model in between; what the tool answers is held to the type |
| `say "text {x}"` | a line for whoever follows the run; on record, said once |
| `wait 30s` | nothing happens for that long; a run killed while it waits waits only what is left. Past an hour (up to 90 days) the run is parked until its moment ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)) |
| `fail "reason"` | the workflow stops there, failed, for that reason |

`notify` is not a step: it is an action of a hook or an `on fail` ([§7](https://github.com/nooticr/leash/blob/main/SPEC.md#7-hooks)). A
step that tells someone is a `say`, or an `ask` that waits for them.

A program is a directory with an entry file, `main.leash`. (Several programs
that work towards one goal live in a *workspace*, a folder with a
`workspace.leash` at its root: [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), "An organization".) Every `.leash` file
under that directory is part of it, imported or not; a folder that has a
`main.leash` of its own is another program and is not read, nor are hidden
folders, `target` or `node_modules`.

**Modules.** A file at the top of the directory shares the program's top
namespace. A file in a folder is a module named by its path:
`workflows/email.leash` is `workflows::email`, `tools/search/web.leash` is
`tools::search::web`. A name written in a module is looked for in that module,
then in each folder above it, up to the top; anything else is reached by its
path, `workflows::email::welcome_mail`, which is also looked for from the
module outwards. So a file deeper down reads by plain name what is declared
higher up, and the top's agents, roles and models are visible everywhere.
Tools are found by their own name, whatever set holds them. What a file binds
itself (a task's result, an input, a `let`, a loop's name, a test's `result`)
is its own, even where its module declares the same name. In a module a name
says one thing: two declarations of one name there are refused.

**One declaration per file.** A file whose task, workflow, type or other
declaration has the file's own name is reached by the file's path alone:
`tasks/classify.leash` declaring `public task classify(...)` is run as
`run tasks::classify(body)`, and a test says `task tasks::classify returns
...`. The long path, `tasks::classify::classify`, still works; it is the name
the journal and `leash explain` show. The short one is read only where
nothing is declared under that path itself.

```
// tasks/classify.leash
public task classify(body: Text untrusted) -> kind: Text { ... }

// workflows/refund_desk.leash
public workflow refund_desk(ticket: Ticket) -> Text { ... }

// main.leash
workflow handle(ticket: Ticket) -> Text {
  run tasks::classify(ticket.body) -> kind
  ...
  run workflows::refund_desk(ticket) -> reply
}
```

[`examples/modules`](https://github.com/nooticr/leash/blob/main/examples/modules/main.leash) is a program written this
way.

**`public` and `private`.** What a module declares (`workflow`, `task`, `agent`,
`type`, `enum`, `rule`, `fn`, `trait`, `tools`, `api`, `signal`, a model's
`let`) is seen by that module and the modules below it. A method is not
declared by a module: it goes wherever its type goes ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)). `public` before the declaration lets any
module reach it by its path; `private` says the default aloud. Reaching a
private name from elsewhere is refused, with the file, the line, the name, its
module and the word to add. A set of tools that is not public keeps its tools:
naming one of them from outside is refused the same way. What is declared at
the top of the program is seen everywhere.

```
public workflow welcome_mail(name: Text) -> Text { ... }
private rule polite(t: Text) = t.words >= 1
```

**The top of a file** holds declarations, and three short forms:

```
let model = await hub::text::qwen_0_5b              // a model of the catalogue

agent here(company: Text) {                        // what it is given
  provider: local
  model:    model                                  // the model named above
  system:   "You write for {company}."
  on fail { retry 2  notify owner "The note for {company} did not get there"  abort }
}

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}"
  ensure note.contains(name)
}

main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: here(company)                             // the workflow hands it over
  run welcome(name, company) -> note
  ensure note.exists
  return note
}
```

- `let name = await hub::text::qwen_0_5b` names a model, for an agent's
  `model:`, once in the whole program: one of the catalogue by its path, or
  any model of the hub written out, `hub::text("owner/name", "q4_k_m")`
  ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), "Models by name"). No other value is named at the top: values live
  inside workflows. There is no `const`: a value the whole program shares is
  an `fn` with no inputs, `fn vat_percent() -> Int = 20` ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)).
- `task name(inputs) -> result: Type { ... }` is a task written once and run by
  name, `run welcome(name, company) -> note`, from any workflow. Its agent is
  the one of the workflow that runs it, unless it says `by:` itself; its
  failure policy is its own `on fail`, else its agent's, else that workflow's.
  The compiler checks each place it is run. Without an agent and a policy of
  its own, it is not the first workflow of a run: not from the command line,
  a test or a `spawn`.
- `main(inputs) -> Type { ... }` is `workflow main`, which `leash run` plays.
  Without `->` it hands back a `Text`; without inputs, `main { ... }`.

An `import` still brings in a file by its path (a text file under a name, as
below); a `.leash` file needs none.

```
// main.leash
import "types.leash"
import "outreach.leash"
import "tests.leash"
import "prompts/writer.md" as writer_voice     // a text file, under a name

agent writer { system: writer_voice … }
tools web { … }
use roles { owner, admin, member }
```

An import stays inside the program's directory, and nothing else may take the
name of an imported text.

`import "x.leash"` brings in declarations. `import "x.md" as name` brings in the
text of a file under a name: a value like any other, read by `system: name` or
inside a text by `{name}`. The file is taken as it is (its braces are not
interpreted) and is part of the program: changing it changes the plan's
fingerprint.

**A text with places for values.** A prompt of twenty lines does not belong
in the flow of a workflow. Kept in a file, it is imported with what it
reads, and is then a text made from those values:

```
import "prompts/brief.md" as brief(ticket: Text, team: Team)

reply: Text = task answer {
  goal: brief(ticket, team)
  ensure reply.starts_with(opening(team))
}
```

```
You answer for the {team} team. Begin with "{team.upper} SUPPORT:".

Ticket:
{ticket}
```

In such a file `{name}` is one of the inputs (`\{` and `\}` write a brace),
and the two are held to each other: an input the file never reads is
refused, with the file and the name, and so is a name the file reads and is
not given. (`str.format` drops what a template does not name without a
word: the cookbook's orchestrator passes its workers two values that no
prompt reads.) `brief(...)` is a value like any other, written wherever a
text goes; said by a task as its `goal`, the file's words are the task's,
and a result that says them again is refused ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)).

Names accept every alphabet (`rédacteur`, `société`). In a string, `{name}`
inserts a value; `\{` and `\}` write a brace.

**A text of several lines** stands between three quotes. The line the
opening quotes end and the one the closing quotes stand on are not part of
it, nor is the margin its lines share: it is indented with the code around
it and says what it would say at the left edge. A quote alone is part of
the text; `{name}` inserts a value as in any string.

```
let plan = task """
  A report with exactly these headings, each written `## Title`:
  Summary, Risks, Next steps.

  Notes:
  {notes.join("\n")}
  """
```

**Words that are the language's.** No name is one of these: `workflow`
`task` `agent` `type` `enum` `fn` `rule` `tools` `api` `handlers` `signal`
`policy` `team` `test` `use` `import` `public` `private` `let` `run` `call`
`ask` `say` `wait` `fail` `ensure` `return` `yield` `if` `else` `match`
`for` `in` `parallel` `repeat` `until` `start` `await` `spawn` `emit`
`post` `expose` `access` `on` `notify` `retry` `abort` `escalate` `goal`
`by` `check` `judge` `none` `true` `false` `Text` `Int` `Bool` `Url`
`Audio` `Image` `List` `Approval` `trait` `impl` `self` `Self` `result`
`main` `not` `and`. Other words say something in one place only (`to`,
`note` `notes` `queue` `add` `defer` `close` `ready` `anyway` `limit`,
`then`, `returns`, `label`, `system`...) and are names anywhere else.

By convention `main.leash` holds what everyone shares (models, agents, roles)
and each workflow, task or set of tools lives in a folder of its own. Starting a program without naming a
workflow starts the one called `main`, otherwise the first that may be started from
outside: one of the program's top, or a module's marked `public`. From the command line
and the server, a module's workflow that is not `public` is refused, named or not; the
program reaches it through a workflow that runs it. (A run already begun goes on as its
journal says; whoever can write a journal can also write the program, so this is no
wall against them.)

<!-- spec:end -->
