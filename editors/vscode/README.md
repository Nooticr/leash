# Leash for VS Code

Support for [Leash](https://nooticr.github.io/leash/), the workflow
language for agents: colours, snippets, the analyzer as you type, and a
step debugger for tests and runs.

![A mistake in an ensure, shown where it is written, with its quick fix](https://raw.githubusercontent.com/Nooticr/leash/main/editors/vscode/images/editor.png)

## What it does

- **Errors as you type.** What `leash check` and `leash analyze` say appears
  under the characters it is about, before the file is saved: type errors,
  unknown names, checks that would let a wrong result through, unused
  inputs, and the rest of the analyzer's remarks.
- **Quick fixes.** A remark that says `did you mean ...` puts the name right
  in one click (Ctrl+. or Cmd+.).
- **Hover** says what a name is: an agent, a task, a type, a value.
- **Go to definition**, **find references** and **rename** (F2), across the
  files of a program.
- **Completion by the place:** after `note.`, what a `Text` has; after
  `hub::`, what a model can do, then the models of the catalogue that do it.
- **The outline** of a file (agents, workflows, tests) and **formatting**.
- **Snippets:** `workflow`, `agent`, `task`, `ensure`, `ask`, `onfail`,
  `test`, `if`, `for`.
- **The workflow, drawn.** *Leash: Show Workflow* (the icon in the title bar
  of a `.leash` file) opens the program's workflows beside the code as a
  flow of steps: tasks with their agent and their number of checks, asks
  with the role that decides, the sides of an `if` and the arms of a `match`
  side by side. A click on a step goes to its line; saving draws it again.
- **A run, followed.** *Leash: Show Run* picks a journal (the runs under the
  program's `runs/`, or any `.jsonl`) and colours the same flow with it:
  done, under way, waiting on a person (with the question), failed (with the
  reason), not played; the output of each task under it. The view follows
  the journal as it grows, so a live run is seen as it goes.
- **A step debugger.** *Debug this test*, above each `test "..." {` line,
  plays the test in VS Code's debugger with its script and no model:
  breakpoints in the margin of any step (a condition too), *Step Over* to
  the next step, *Step Into* a block or a workflow a step runs, *Step Out*;
  the inputs, `let`s and task outputs so far under *Variables*, records and
  lists opened; the workflows and blocks the step is in under *Call Stack*;
  any expression read in the *Debug Console*; the run's events printed
  there as they are written. *ensure failed* and *task failed* under
  *Breakpoints* stop where a check refuses an attempt. A run for real
  (`launch.json`, *Leash: Debug a run*) reaches its models; where it asks a
  person, it stops and says who is asked what, and `answer approve`,
  `answer reject` or `answer <value>` in the Debug Console answers.
- **Commands** (Ctrl+Shift+P, then "Leash"): check this program, run its
  tests, debug a test, show the workflow, show a run, restart the language
  server, install the `leash` command.

![The triage example's workflow beside its code](https://raw.githubusercontent.com/Nooticr/leash/main/editors/vscode/images/workflow.png)

![A run of the welcome example: the task done on its second attempt, the question waiting](https://raw.githubusercontent.com/Nooticr/leash/main/editors/vscode/images/run.png)

![A test of the welcome example stopped at its question: the values, the stack, and the run's events](https://raw.githubusercontent.com/Nooticr/leash/main/editors/vscode/images/debug.png)

The views read what `leash plan --format json` and `leash status --format
json` give; they load nothing from the network.

## Debugging

*Debug this test* needs no configuration. For a run, or to keep a test at
hand, add a configuration (*Run > Add Configuration...*, then *Leash: Debug
a test* or *Leash: Debug a run*):

```json
{
  "version": "0.2.0",
  "configurations": [
    {
      "type": "leash",
      "request": "launch",
      "name": "Leash: Debug a test",
      "program": "${workspaceFolder}/welcome",
      "test": "a note that is too long is refused, then accepted"
    },
    {
      "type": "leash",
      "request": "launch",
      "name": "Leash: Debug a run",
      "program": "${workspaceFolder}/welcome",
      "workflow": "welcome",
      "inputs": { "name": "Ana", "company": "Atelier Nord" },
      "as": "owner",
      "stopOnEntry": true
    }
  ]
}
```

| Field | What it is |
|---|---|
| `program` | the program: its folder, or its `main.leash` |
| `test` | a test to play with its script, no model and no key |
| `workflow`, `inputs`, `as` | without `test`: the workflow run for real, its inputs, the role that starts it |
| `journal` | without `test`: where the run is written; a new file under the program's `runs/` when left out. An existing journal goes on where it stood, and *Leash: Show Run* draws it |
| `stopOnEntry` | stop at the first step |

The debugger is `leash dap` (the Debug Adapter Protocol, on standard input
and output), so any editor that speaks it can use it. Steps played side by
side (`parallel`, `for ... parallel`) are shown in one thread: one that
reaches a stop while another is stopped waits its turn.

## Requirements

The analyzer is the `leash` command itself (`leash lsp`). Install it with:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh
```

The extension looks for `leash` in the setting `leash.path`, then on the
`PATH`, then in `~/.leash/bin`, where the installer puts it. When it finds
none, it says so and offers to run the installer in a terminal; the colours
and the snippets work without it.

## Settings

| Setting | Default | What it does |
|---|---|---|
| `leash.path` | empty | The `leash` command: a full path, or a name on the `PATH`. |
| `leash.server.enable` | `true` | Start the analyzer. Off, only colours and snippets. |
| `leash.trace.server` | `off` | Write the messages to and from the analyzer to the Leash output. |

The status bar shows **✓ Leash** while the analyzer runs; click it to see
its output.

## Other editors

The grammar (`syntaxes/leash.tmLanguage.json`) loads in any editor that
reads TextMate grammars, and the analyzer in any editor that speaks the
Language Server Protocol: start `leash lsp`.

**Neovim** (0.10 or later), in `init.lua`:

```lua
vim.filetype.add({ extension = { leash = "leash" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "leash",
  callback = function(ev)
    vim.lsp.start({ name = "leash", cmd = { "leash", "lsp" }, root_dir = vim.fs.dirname(ev.file) })
  end,
})
```

**Helix**, in `languages.toml`:

```toml
[language-server.leash]
command = "leash"
args = ["lsp"]

[[language]]
name = "leash"
scope = "source.leash"
file-types = ["leash"]
comment-token = "//"
language-servers = ["leash"]
```

## Links

- [The Leash book](https://nooticr.github.io/leash/)
- [Source and issues](https://github.com/Nooticr/leash)

Leash for VS Code is licensed under either of Apache License 2.0 or MIT, at
your option.
