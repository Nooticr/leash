# Leash for VS Code

Support for [Leash](https://nooticr.github.io/leash/), the workflow
language for agents: colours, snippets, and the analyzer as you type.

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
- **Commands** (Ctrl+Shift+P, then "Leash"): check this program, run its
  tests, show the workflow, show a run, restart the language server, install
  the `leash` command.

![The triage example's workflow beside its code](https://raw.githubusercontent.com/Nooticr/leash/main/editors/vscode/images/workflow.png)

![A run of the welcome example: the task done on its second attempt, the question waiting](https://raw.githubusercontent.com/Nooticr/leash/main/editors/vscode/images/run.png)

The views read what `leash plan --format json` and `leash status --format
json` give; they load nothing from the network.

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
