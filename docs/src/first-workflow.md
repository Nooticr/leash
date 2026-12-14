# A first workflow

Everything here runs with no key and no model. The outputs are what
`leash` printed when these commands were run.

## A workflow that asks no agent

```bash
leash new hello && cd hello
```

```
created hello/main.leash
  leash test hello                plays its test: no model, no key, no network
  leash run hello                 runs it
  leash run hello name=Ana        with an input
  leash new <dir> --agent anthropic|local   a program that asks a model
```

`main.leash` is the whole program:

```
workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}

test "it greets whoever it is given" {
  run main(name: "Ana")
  expect done
  expect result == "Hello, Ana!"
}
```

(The file also begins with a comment that says where to go next.) A program
is a directory with a `main.leash`; a workflow is a list of steps read from
top to bottom; `{name}` puts a value into a text. Run it:

```
$ leash run name=Ana
#1    1             main             run.started         main by   plan 2a537691ecf1…
#2    1             main             workflow.started
#3    1.1           say              said                Hello, Ana!
#4    1             main             workflow.done
#5    1             main             run.done            Hello, Ana!
-- done
"Hello, Ana!"
```

Each line is an event of the run, with the address of the step it belongs to
(`1.1` is the first step of workflow `1`). In a terminal, `leash run` draws the
plan as a live tree instead, and `--quiet yes` prints only what the program says.
The program has a test, and a test plays the program with no model and no network:

```
$ leash test hello
ok    it greets whoever it is given  (5 events)
1 test(s), 0 failed
```

A workflow with `if`, `for`, lists and a `wait` is
[`examples/hello`](https://github.com/nooticr/leash/tree/main/examples/hello): `leash run examples/hello times=3`
says what it computes and ends `done`.

## A workflow that asks an agent

[`examples/start`](https://github.com/nooticr/leash/blob/main/examples/start/main.leash) is the program at the
top of the [Introduction](introduction.md): a model, an agent, a tool, a task
with four checks, and a `main`. First, what the compiler makes of it:

```
$ leash check examples/start
ok: 2 workflow(s), 1 agent(s), 1 test(s) in 1 file(s)

$ leash plan examples/start
plan 29b952444a1d
1               main                       workflow
1.1               welcome                  workflow (run)
1.1.1               welcome                task      tools=[word_count] ensure x4
```

The plan is fixed before anything runs. Every step has an address and the
whole has a fingerprint: a run refuses to continue on a program whose plan has
changed. Now its test, which plays the whole loop with scripted answers in
place of the model:

```
test "a note that is too long is refused, then accepted" {
  run main() as owner
  task welcome
    returns "Welcome to the team, we are so very glad to have you with us, and we hope that your first weeks here will be the start of something long and good."
    then returns "Welcome to Atelier Nord, Ana!"
  expect done
  expect result == "Welcome to Atelier Nord, Ana!"
  expect event ensure.failed in welcome
}
```

```
$ leash test examples/start
ok    a note that is too long is refused, then accepted  (21 events)
1 test(s), 0 failed
```

The first scripted answer is thirty-one words long, so the engine refuses it. To
see exactly what the model would be sent and told, `leash explain` plays the test
and prints it word for word:

```
$ leash explain examples/start
...
main/welcome/welcome  (agent here, attempt 1)
  system
    | You write for Atelier Nord: short, warm, and never more than asked.
  sent
    | Write one friendly sentence to Ana, who just joined Atelier Nord, welcoming them
    |
    | What you can read:
    | {
    |   "name": "Ana",
    |   "company": "Atelier Nord"
    | }
    |
    | When `note` is ready, call `submit` with it. Nothing else counts as finishing.
    |
    | `note` is accepted only if every one of these holds:
    | - note.contains(name): the note names the person
    | - note.contains(company): it names the company
    | - note.words <= 30: at most thirty words
    | - note.lower.contains("welcome"): it welcomes them
  ...

main/welcome/welcome  (agent here, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: note.contains(name) (name is "Ana", text is matched exactly, capital letters included): the note names the person; ensure failed: note.contains(company) (company is "Atelier Nord", text is matched exactly, capital letters included): it names the company; ensure failed: note.words <= 30 (note.words is 31): at most thirty words
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"note":"Welcome to Atelier Nord, Ana!"})
```

(Shortened with `...`. `leash explain` also says, first, what the program leaves
to the engine, such as the three attempts a task with no `on fail` gets.)

A wrong test fails, and says why. Change the second scripted answer, and the
`expect` that follows it, to `"Hi!"`, and the task's own checks catch it:

```
$ leash test examples/start
FAIL  a note that is too long is refused, then accepted
        main.leash:53: expected done, the run is failed (main/welcome/welcome: ensure failed: note.contains(name) (name is "Ana", text is matched exactly, capital letters included): the note names the person; ensure failed: note.contains(company) (company is "Atelier Nord", text is matched exactly, capital letters included): it names the company; ensure failed: note.lower.contains("welcome") (text is matched exactly, capital letters included): it welcomes them)
        main.leash:54: expected result == "Hi!": one side of the comparison has no value (a field that does not exist?)
1 test(s), 1 failed
```

The exit status is 1, so a test can hold a program in CI.

## Run it for real

That program is [`examples/start`](https://github.com/nooticr/leash/blob/main/examples/start/main.leash).
Its test plays the whole loop with scripted answers, so it needs no model and
no network. To run it for real there is nothing to install first: the engine
fetches the model, and builds the model's server
([llama.cpp](https://github.com/ggml-org/llama.cpp)'s `llama-server`) if the
machine has none. Both happen once, at the first run, and are kept:

```bash
leash test examples/start       # 1 test, 0 failed
leash run  examples/start       # first time: builds the server (a few minutes), downloads ~0.5 GB; then writes the note
leash prepare examples/start    # or do the waiting ahead of the first run
```

The note the model writes differs from run to run, so no output is shown here.
What does not differ is the shape of the run: the engine starts the model's
server, asks for the note, refuses any that fails a check (telling the model what
it measured), and tries again, as in the test above. After two more refusals the
owner is told. Nothing ends in silence. What the first run downloads and builds is
described under [Install](install.md#what-a-model-needs).

## Start your own

```bash
leash new note --agent anthropic   # or `--agent local`: a first agent, with a test that needs no key
leash test note                    # passes at once: scripted answers, no model, no network
```

`--agent anthropic` writes one task, its checks, and a test that plays them with
no model and no key; `leash run` then says what is missing for a real run (the
variable that holds the key, and the `.env` file to put it in). `--agent local`
needs no key: the engine fetches a small model the first time it runs.

To use a hosted model instead, see [Agents and models](agents.md); to have a person
approve the note before it is sent, see [People and approvals](people.md). Next:
the [language guide](language/programs.md).
