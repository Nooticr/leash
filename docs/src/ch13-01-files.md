# Files and modules

A program is a folder. Every `.leash` file in it, at any depth, is part of
the program, read as the program is read: there is no list of files to keep
up to date and no import to write for Leash code. What the folder structure
decides is *names*: where a declaration can be seen from, and how it is
written when it is reached from elsewhere.

This section splits a small support desk into files, one step at a time.

## One file

We start with everything in `main.leash`: a type, a task, a workflow that
runs the task, and a test.

*Listing 13-1: the desk in one file (main.leash)*

```leash
use roles { owner }

agent care { provider: local  model: hub::text::qwen_0_5b }

type Ticket {
  customer: Text
  body:     Text untrusted
}

task classify(body: Text untrusted) -> kind: Text {
  goal: "Is this message about a refund, a delivery or something else? Answer refund, delivery or other. The message: {body}"
  ensure kind == "refund" || kind == "delivery" || kind == "other" else "one of refund, delivery, other"
}

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 2  notify owner "{ticket.customer} is waiting"  abort }
  run classify(ticket.body) -> kind
  return "{ticket.customer}: {kind}"
}

test "a refund is recognised" {
  run handle(ticket: Ticket { customer: "Ben", body: "I want my money back" }) as owner
  task classify returns "refund"
  expect done
  expect result == "Ben: refund"
}
```

`task classify(…)` at the top of a file is a task declared on its own, with
inputs, run from a workflow like a workflow is ([Tasks](ch06-01-tasks.md)).

## A file at the top: the same namespace

Move the type to a file of its own, `types.leash`, beside `main.leash`:

*Listing 13-2: types.leash*

```leash,fragment
type Ticket {
  customer: Text
  body:     Text untrusted
}
```

Nothing else changes. A file at the top of the program's folder shares the
program's top namespace: `Ticket` is seen from `main.leash` as if it were
written there. Use this for what every part of the program shares: types,
roles, the agents.

## A file in a folder: a module

Now move the task into a folder of its own, `tasks/classify.leash`:

*Listing 13-3: tasks/classify.leash*

```leash,fragment
// What kind of message is it? One word, from a fixed list.
public task classify(body: Text untrusted) -> kind: Text {
  goal: "Is this message about a refund, a delivery or something else? Answer refund, delivery or other. The message: {body}"
  ensure kind == "refund" || kind == "delivery" || kind == "other" else "one of refund, delivery, other"
}
```

and run it from `main.leash` by its path:

*Listing 13-4: main.leash, running a task of a module*

```leash,fragment
use roles { owner }

agent care { provider: local  model: hub::text::qwen_0_5b }

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 2  notify owner "{ticket.customer} is waiting"  abort }
  run tasks::classify(ticket.body) -> kind
  return "{ticket.customer}: {kind}"
}

test "a refund is recognised" {
  run handle(ticket: Ticket { customer: "Ben", body: "I want my money back" }) as owner
  task tasks::classify returns "refund"
  expect done
  expect result == "Ben: refund"
}
```

The program is now three files:

```text
main.leash
types.leash
tasks/classify.leash
```

```bash
$ leash check .
ok: 2 workflow(s), 1 agent(s), 1 test(s) in 3 file(s)
$ leash test . --holes off
ok    a refund is recognised  (10 events)
1 test(s), 0 failed
```

Three things changed, each for a reason.

**The module's name is its path.** A file in a folder is a module named by
its path, with `::` between the parts: `tasks/classify.leash` is the module
`tasks::classify`, and `workflows/email.leash` would be `workflows::email`.
Anything a module declares is reached from elsewhere by its full path:
`tasks::classify::classify`, the module, then the name.

**The shortcut: one declaration per file.** A file whose declaration has the
file's own name is reached by the path alone. `tasks/classify.leash`
declares `classify`, so `tasks::classify` names it, in a `run`
(`run tasks::classify(ticket.body)`) and in a test
(`task tasks::classify returns "refund"`). The long path still works, and it
is the name the journal shows. The short one is read only where nothing is
declared under that path itself. This is what makes "one task, or one
workflow, per file" pleasant to write.

**`public`.** What a module declares is seen by that module and the modules
below it, and by nobody else, unless it says `public`. Take the word away:

```bash
$ leash check .
./main.leash:8:14: `tasks::classify::classify` is private to `tasks::classify`: write `public` before its declaration to use it from the program's top
       8 |   run tasks::classify(ticket.body) -> kind
         |              ^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

And a module is not searched without its path: `run classify(ticket.body)`
from `main.leash` says `` `run classify`: no such workflow ``.

## How a name is found

From inside a module, a name is looked for in the module itself, then in each
folder above it, up to the top. So `tasks/classify.leash` can read `Ticket`
from `types.leash` without a path, because the top is above every module.
What the top of the program declares is seen everywhere. Anything else is
reached by its path, and only if it is `public`.

The forms:

```leash,fragment
public <declaration>
private <declaration>
<module>::<path>::<name>
```

`public` may stand before a `workflow`, `task`, `agent`, `type`, `enum`,
`rule`, `fn`, `trait`, `tools`, `api`, `signal`, `handlers` or a model's
`let`. `private` says the default aloud. An `impl` is neither: a method goes
wherever its type goes. Both words are accepted in a single-file program too,
where they change nothing:

*Listing 13-5: `public` and `private` in one file (main.leash)*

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

**What the program keeps is all of its files'.** [Notes](ch12-03-notes.md), [queues](ch12-03-notes.md) and
[memories](ch12-01-memory.md) hold what every run shares, whichever file declares them. They take no `public`, two
files cannot declare the same one, and any file names them as they are, `recall loans(id)`, or by the path of their
file, `recall bank::loans(id)`. So it is with `use roles`, the policy, and the names of tools.

From the command line and the server, only a workflow at the top of the
program, or a `public` one of a module, can be started: a private workflow is
an implementation detail of its module.

## Text in files: `import`

Agents are given long texts: their instructions, and goals with blanks to
fill. Written inside a `.leash` file, between triple quotes, they make the
code hard to read, and the people who write them (support leads, lawyers,
editors) should not have to edit code to change a word. So texts live in
their own files, and `import` brings them in.

Two files in a `prompts` folder. `prompts/care.md`:

```text
You answer the customers of a small shop that sells lamps.
Be brief, warm and exact. Never promise a refund: a person decides those.
```

and `prompts/reply.md`, with blanks:

```text
Write a short reply to {customer}, whose message is about a {kind}.
Their message: {body}
```

*Listing 13-6: main.leash, importing the two texts*

```leash,fragment
use roles { owner }

import "prompts/care.md" as care_voice
import "prompts/reply.md" as reply_goal(customer: Text, kind: Text, body: Text)

agent care {
  provider: local
  model:    hub::text::qwen_0_5b
  system:   care_voice
}

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 2  notify owner "{ticket.customer} is waiting"  abort }
  run tasks::classify(ticket.body) -> kind
  reply: Text = task answer {
    goal: reply_goal(ticket.customer, kind, ticket.body)
    ensure reply.contains(ticket.customer) else "the reply names the customer"
  }
  return reply
}

test "a refund is recognised and answered" {
  run handle(ticket: Ticket { customer: "Ben", body: "I want my money back" }) as owner
  task tasks::classify returns "refund"
  task answer returns "Hello Ben, a colleague will look at your refund today."
  expect done
  expect result.contains("Ben")
}
```

```bash
$ leash test . --holes off
ok    a refund is recognised and answered  (14 events)
1 test(s), 0 failed
```

The forms:

```leash,fragment
import "<file>" as <name>
import "<file>" as <name>(<input>: <type>, ...)
import "<file>.leash"
```

- `import "prompts/care.md" as care_voice` brings in the text of the file,
  as it is, under a name. It is a value like any other text: an agent's
  `system: care_voice`, or `{care_voice}` inside a text. Any kind of file
  works; Markdown is common.
- With inputs, the file is a **template**: `reply_goal(customer: Text, kind:
  Text, body: Text)` makes `reply_goal` something you call with three values,
  wherever a text goes. Inside the file, `{customer}` is an input, and `\{`
  writes a brace.
- `import "x.leash"` still works for Leash files, but it is never needed:
  every `.leash` file of the folder is already read.

The text is part of the program: a changed prompt is a changed plan, as a
changed policy file is for [knowledge](ch12-02-knowledge.md#the-files-are-the-program-knowledgelock).

The compiler holds a template and its use to each other. An input the file
never reads is refused, since it is almost always a typo or a forgotten
sentence:

```bash
$ leash check .
./main.leash:4:9: `prompts/reply.md` is given `tone` and never reads it: write `{tone}` where it belongs in the file, or take the input away
       4 | import "prompts/reply.md" as reply_goal(customer: Text, kind: Text, body: Text, tone: Text)
         |         ^^^^^^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

So is a name the file reads that is not an input. Here the import declares
only `customer` and `kind`, but the file reads `{body}`:

```bash
$ leash check .
./main.leash:4:9: `prompts/reply.md` reads `{body}`, and is given only `customer`, `kind`: a text with places for values sees what it is given and nothing else; add `body: Type` to `as reply_goal(...)` and give it where the text is used, or write `\{body\}` for the braces themselves
       4 | import "prompts/reply.md" as reply_goal(customer: Text, kind: Text)
         |         ^^^^^^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

And an import stays inside the program's folder, so that the program is
everything it reads:

```bash
$ leash check .
./main.leash:3:1: import "../secrets.md" is outside the program's directory
       3 | import "../secrets.md" as care_voice
         | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

## A larger program: `examples/modules`

[`examples/modules`](https://github.com/nooticr/leash/tree/main/examples/modules/)
is the same desk, grown:

```text
main.leash                   the agent, the roles, the workflow that leads
types.leash                  the shapes of data every file shares
tests.leash                  the tests, in a file of their own
tasks/classify.leash         public task classify
tasks/summarise.leash        public task summarise
tasks/answer.leash           public task answer
workflows/refund_desk.leash  public workflow refund_desk, with a person in the loop
```

Its `main.leash` reads as a table of contents:

*Listing 13-7: examples/modules/main.leash (the workflow)*

```leash,fragment
workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 2  then notify owner "{ticket.customer} is waiting"  then abort }
  run tasks::classify(ticket.body) -> kind
  reply = if kind == "refund" {
    run workflows::refund_desk(ticket) -> done
    yield done
  } else {
    run tasks::summarise(ticket.body) -> short
    run tasks::answer(ticket, short) -> written
    yield written
  }
  return reply
}
```

`workflows::refund_desk` is a whole workflow in its own file, with its own
steps and its own question to a person, played where `handle` runs it. The
tests sit in `tests.leash` and name the tasks by their short paths:

```bash
$ leash check examples/modules
ok: 5 workflow(s), 1 agent(s), 2 test(s) in 7 file(s)
$ leash test examples/modules --holes off
ok    a delivery question is summarised and answered  (25 events)
ok    a refund goes through the refund desk and a person  (30 events)
2 test(s), 0 failed
```

(`leash check` counts a task declared on its own as a workflow.)

## Summary

- A program is a folder; every `.leash` file in it is read.
- A file at the top shares the program's namespace; a file in a folder is a
  module named by its path.
- What a module declares is private to it and the modules below, unless it
  is `public`; it is reached by its path, or by the path alone when the file
  declares its own name.
- `import "file" as name` brings in a text; with inputs, a template whose
  inputs the compiler checks.

The next section, [Workspaces and the organisation](ch13-02-workspaces.md),
puts several programs together.
