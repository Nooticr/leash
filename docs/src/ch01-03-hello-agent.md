# Hello, agent!

The program in the last section computed everything itself. This one hands
a piece of writing to a language model: a sentence welcoming a new member of
a team. It is the smallest program that shows what Leash is for. The model
writes the sentence, but the program says what a good sentence is, the
engine checks every sentence against that, and a sentence that fails is sent
back with the reason. A test plays the whole exchange with scripted answers,
so you can run it now, with no model and no key.

## Creating a program with an agent

`leash new` takes `--agent` to write a program that asks a model. The value
says which kind of model: `local` for a model that runs on your own machine
and needs no account, or `anthropic` for a hosted one that needs a key.
Start with `local`:

```bash
leash new note --agent local
```

```text
created note/main.leash
  leash test note                plays its test: no model, no key, no network
  leash prepare note             fetches the model and builds its server now (a few minutes, once)
  leash run note                 asks the model (the first run does that too)
```

Besides `main.leash`, this writes a `.gitignore` that leaves `.env` (where
keys go) and `.leash/` (where runs are kept) out of version control. Here is
the program:

*Listing 1-2: the program `leash new note --agent local` writes (note/main.leash)*

```leash
// A Leash program with one agent.
//
//   leash test .    plays the whole loop with scripted answers: no model, no key
//   leash run .     asks the real model
//
// The task says what "done" means. The model cannot declare it: only the
// checks can, and a note that fails one is refused and asked for again.

agent writer {
  provider: local
  model:    hub::text::qwen_0_5b   // fetched once, then run on this machine: no account, no key
  on fail {
    retry 2
    notify owner "The note could not be written"
    abort
  }
}

use roles { owner }

task greet(name: Text) -> note: Text {
  goal: "Write one friendly sentence welcoming {name} to the team"
  ensure note.contains(name)   else "the note names the person"
  ensure note.words >= 4       else "a sentence, not a word"
  ensure note.words <= 30      else "at most thirty words"
}

main(name: Text = "Ana") {
  agent: writer

  run greet(name) -> note
  ensure note.exists
  return note
}

test "a note that is too long is refused, then accepted" {
  run main() as owner
  task greet
    returns "Welcome to the team, we are so very glad to have you with us, and we hope that your first weeks here will be the start of something long and good, for everyone."
    then returns "Welcome to the team, Ana!"
  expect done
  expect result == "Welcome to the team, Ana!"
  expect event ensure.failed in greet
}
```

There are four declarations before the test: an agent, the roles, a task,
and `main`. Let's take them in turn.

## The agent

```leash,fragment
agent writer {
  provider: local
  model:    hub::text::qwen_0_5b
  on fail {
    retry 2
    notify owner "The note could not be written"
    abort
  }
}
```

An **agent** is who does the work of a task: a model, and how to reach it.
`agent writer` declares one named `writer`. Between its braces are its
settings:

- `provider: local` says the model runs on this machine. The engine
  downloads it the first time, starts a server for it when a run needs it,
  and stops the server when the run is over. Other providers reach hosted
  models over the network (`anthropic`, `openai`) or hand the task to
  another Leash server (`remote`).
- `model: hub::text::qwen_0_5b` names the model. `hub::text::` is the
  engine's catalogue of models that answer in words, and `qwen_0_5b` is the
  smallest of them that follows an instruction, a 491 MB download.
  `leash models` lists the catalogue.
- `on fail { ... }` says what happens when a task this agent does fails:
  `retry 2` tries twice more (three attempts in all); then `notify owner`
  sends that message to whoever has the role `owner`; then `abort` stops the
  run, failed. A failure in Leash always ends with a person told or asked:
  the compiler refuses an `on fail` that ends the run and tells nobody.

Agents, providers and models are [Chapter 5](ch05-00-agents.md); `on fail`
is [Chapter 10](ch10-00-failures.md).

## Roles

```leash,fragment
use roles { owner }
```

A **role** is a kind of person the program deals with: someone it can tell
things to, ask questions of, or allow to start a run. People are never named
in a program, only roles; who holds a role is decided when the program runs.
`use roles { owner }` declares the one role this program needs, so that
`notify owner` has someone to name. [Chapter 9](ch09-00-people.md) is about
people.

## The task

```leash,fragment
task greet(name: Text) -> note: Text {
  goal: "Write one friendly sentence welcoming {name} to the team"
  ensure note.contains(name)   else "the note names the person"
  ensure note.words >= 4       else "a sentence, not a word"
  ensure note.words <= 30      else "at most thirty words"
}
```

A **task** is a piece of work done by an agent. This is the heart of Leash,
so read it slowly:

- `task greet` declares a task named `greet`.
- `(name: Text)` is what it is given, as a workflow's inputs are.
- `-> note: Text` names its result `note` and gives its type, `Text`. The
  model must hand in a `note`, and it must be a text.
- `goal:` is what the model is asked to do. `{name}` writes the input into
  it, so with the default input the model reads "Write one friendly sentence
  welcoming Ana to the team".
- Each `ensure` is a **check** the result must pass. They are ordinary
  expressions over `note`: it contains the name, it has at least four
  words, it has at most thirty. The text after `else` is the check in plain
  words: the model is shown it, and so is a person reading why a run failed.

The checks are what makes this a task and not a prompt. The model is told
them, but the engine, not the model, runs them. When the model hands in a
note, the engine checks its type, then every `ensure`. If all pass, the task
is done. If one fails, that attempt is refused, the model is told which
check failed and what was measured ("note.words is 33"), and the `on fail`
policy decides what comes next: here, another attempt.

A task written like this must have at least one `ensure`: the compiler
refuses a task that does not say what "done" means. Tasks are
[Chapter 6](ch06-00-tasks.md), and `ensure` is
[`ensure`: what done means](ch06-02-ensure.md).

## The workflow

```leash,fragment
main(name: Text = "Ana") {
  agent: writer

  run greet(name) -> note
  ensure note.exists
  return note
}
```

`main` is the workflow `leash run` plays, written in its short form (with no
`workflow` keyword and no result type, it hands back a `Text`).

- `agent: writer` is a setting of the workflow: the tasks inside it are done
  by `writer`. A task never picks its own agent; the workflow that runs it
  says who.
- `run greet(name) -> note` plays the task with the input `name`, waits for
  it to be done, and binds its result to `note`.
- `ensure note.exists` is a check on the workflow itself: the run does not
  end `done` unless `note` is there and not empty.
- `return note` hands the note back.

## Checking and planning

Check the program, from inside its directory:

```bash
cd note
leash check .
```

```text
ok: 2 workflow(s), 1 agent(s), 1 test(s) in 1 file(s)
```

Two workflows, because a task declared at the top of a file is played as a
small workflow of its own. The plan shows it:

```bash
leash plan .
```

```text
plan 2018a0bfc180
1               main                       workflow  
1.1               greet                    workflow (run)  
1.1.1               greet                  task      tools=[] ensure x3
```

`main` is `1`; the `run` of `greet` is its first step, `1.1`; and the task
itself is `1.1.1`, offered no tools and held to three checks. None of this
has asked a model anything.

## Testing with scripted answers

Now the test:

```leash,fragment
test "a note that is too long is refused, then accepted" {
  run main() as owner
  task greet
    returns "Welcome to the team, we are so very glad to have you with us, and we hope that your first weeks here will be the start of something long and good, for everyone."
    then returns "Welcome to the team, Ana!"
  expect done
  expect result == "Welcome to the team, Ana!"
  expect event ensure.failed in greet
}
```

A test cannot ask a real model: a model's answer differs from run to run,
costs money, and needs a network. So the test says what the model answers.
`task greet returns "..."` is what the agent hands in for the task `greet`,
and `then returns "..."` is what it hands in at the next attempt. Everything
else is real: the engine plays the plan, sends the scripted answer through
the same checks a real answer would meet, refuses it, and asks again.

The lines of this test:

- `run main() as owner` plays `main` with its default input, started by
  someone with the role `owner`.
- The first scripted note is thirty-three words long and never says "Ana",
  so two checks refuse it.
- The second, `"Welcome to the team, Ana!"`, passes all three.
- `expect done` says the run must finish successfully; `expect result ==
  ...` says what it hands back; `expect event ensure.failed in greet` says the
  journal must hold a refused check in the task `greet`, which proves the
  first answer really was refused and not let through.

Run it:

```bash
leash test .
```

```text
ok    a note that is too long is refused, then accepted  (19 events)
1 test(s), 0 failed
```

The whole loop, refusal and second attempt included, played in nineteen
events, with no model, no key and no network.

### What the model is told

You may wonder what exactly the model would have read. `leash explain` plays
the tests and prints, word for word, what each agent is sent at each
attempt. Its output starts with a summary of what the program leaves to the
engine; here is the rest, the part about the test:

```bash
leash explain .
```

```text
test "a note that is too long is refused, then accepted"

main/greet/greet  (agent writer, attempt 1)
  sent
    | What you can read:
    | {
    |   "name": "Ana"
    | }
    | 
    | `note` is accepted only if every one of these holds:
    | - the note names the person
    | - a sentence, not a word
    | - at most thirty words
    | 
    | Your task: Write one friendly sentence welcoming Ana to the team
  to hand in (the shape the model is held to)
    | {"note":{"type":"string","minLength":1}}
  the test has the agent answer
    | submit({"note":"Welcome to the team, we are so very glad to have you with us, and we hope that your first weeks here will be the start of something long and good, for everyone."})

main/greet/greet  (agent writer, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: note.contains(name) (name is "Ana", text is matched exactly, capital letters included): the note names the person; ensure failed: note.words <= 30 (note.words is 33): at most thirty words
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"note":"Welcome to the team, Ana!"})
```

At the first attempt the model is shown the values it may read, the checks
in the words written after each `else`, and the goal. It hands in its result
by calling `submit`, held to the shape shown: a `note` that is a text with
at least one character in it. At the second attempt it is told exactly why
the first was refused, with what was measured: the name it should contain,
and a count of 33 words against a limit of 30.

### When a test fails

A test is only worth having if it can fail. Change the second scripted answer
to `"Hi!"` and run the tests again:

```text
FAIL  a note that is too long is refused, then accepted
        ./main.leash:41: expected done, the run is failed (main/greet/greet: ensure failed: note.contains(name) (name is "Ana", text is matched exactly, capital letters included): the note names the person; ensure failed: note.words >= 4 (note.words is 1): a sentence, not a word)
        ./main.leash:42: expected result == "Welcome to the team, Ana!": one side of the comparison has no value (a field that does not exist? one that is none? `x.f == none` asks for that, and `(x.f ?? "")` says what stands for it)
1 test(s), 1 failed
```

`"Hi!"` fails two checks, and the scripted answers have run out, so every
attempt after it gets `"Hi!"` too: the last answer of a test stands for every
later attempt. After the third attempt the agent's `on fail` gives up, the
owner is told, and the run fails. The test says so at the line of `expect
done`, with the reason the run failed; and since the run handed back
nothing, the `expect result` line after it cannot hold either. Put the
answer back.

## Running it for real

The test proved the loop. To have a real model write the note, run the
program:

```bash
leash run .
```

The first time, this downloads the model (about half a gigabyte) and, if
the machine has no `llama-server`, builds one, which takes a few minutes;
[Installation](ch01-01-installation.md#a-local-model-is-fetched-the-first-time)
says what happens and how `leash prepare` does it ahead of time. After that,
the run starts the model's server, asks for the note, checks it, and either
hands it back or tells the model what was wrong and asks again, exactly as
in the test. What the model writes differs from run to run, so this book
does not print it. What does not differ is the shape of the run, which is
the one `leash test` played above.

### With a hosted model

To use a hosted model instead, write the program with `--agent anthropic`:

```bash
leash new note --agent anthropic
```

```text
created note/main.leash
  leash test note                plays its test: no model, no key, no network
  echo 'ANTHROPIC_API_KEY=...' > note/.env     your key, for the real run (kept out of git)
  leash run note                 asks the model
```

The program is the same, line for line, except for the agent:

```leash,fragment
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY      // the NAME of the variable: the key itself never goes in a program
  on fail {
    retry 2
    notify owner "The note could not be written"
    abort
  }
}
```

`provider: anthropic` reaches Anthropic's API; `model:` names the model in
quotes, as the provider spells it; and `key:` names the variable that holds
the key, never the key itself. Its test passes as it is, with no key, since a
test asks no model. For a real run, put the key in `note/.env`, as the
second line of `leash new`'s output says; `leash doctor note` says whether
it is there.

## Summary

An `agent` says which model does the work and what happens when that work
fails. A `task` gives the agent a goal and holds its result to a type and to
`ensure` checks that the engine runs; a result that fails one is refused and
asked for again with the reason. A workflow says which agent does its tasks,
and a `test` scripts the agent's answers to play the whole loop with no
model. You have now seen every idea of Leash once, in its smallest form.
[Chapter 2](ch02-00-support-desk.md) puts them together into a program with
a decision, a person, and a failure that someone hears about.
