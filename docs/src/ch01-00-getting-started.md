# Getting started

This chapter gets you from nothing to two working programs. The first asks
no model at all: it takes a name and says hello, and it is enough to show
the shape of every Leash program, the commands you will use every day, and
the journal a run leaves behind. The second hands a piece of writing to a
model, holds the result to checks, and plays the whole thing in a test with
no model, no key and no network.

By the end of the chapter you will have used the commands that make up most
of the work with Leash:

| Command | What it does |
|---|---|
| `leash new` | writes a program to start from |
| `leash check` | asks the compiler what it refuses, without running anything |
| `leash plan` | prints the plan the compiler made of the program |
| `leash run` | plays a workflow of the program |
| `leash test` | plays the program's tests, with scripted answers in place of models and people |
| `leash repl` | works out a line of Leash at a time, with the program's declarations at hand |
| `leash explain` | shows, word for word, what each model would be sent |
| `leash audit` | reads a run's journal against the plan, and says whether every step was played |
| `leash doctor` | says what this machine must hold for a real run: keys, addresses, model servers |

The full list is in [Appendix D](appendix-04-cli.md).

This chapter has three sections:

- [Installation](ch01-01-installation.md): the installer, building from
  source, keys, and what the first run of a local model fetches.
- [Hello, world!](ch01-02-hello-world.md): a program with no model, from
  `leash new` to `leash audit`.
- [Hello, agent!](ch01-03-hello-agent.md): a program with one agent, one
  task and its checks, and a test that plays it.
