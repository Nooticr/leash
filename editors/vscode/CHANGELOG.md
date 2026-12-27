# Changelog

## Unreleased

- *Show Workflow* and *Show Run* draw a `race` with its ways side by side, the
  branches of a `parallel { … } and { … }`, and the steps under a `hold`, which
  were not drawn.
- `race`, `or`, `takes`, `undo`, `begin again` and `refused skip` are coloured as words of
  the language.

## 1.2.0

- **A step debugger** (`leash dap`: needs a Leash after 2.7.0). *Debug this
  test*, a code lens above each `test "..." {` line, plays the test with its
  script and no model. Breakpoints on any step (with a condition), *Step
  Over*, *Step Into* a block or a workflow a step runs, *Step Out*, *Pause*;
  the inputs, `let`s and task outputs under *Variables*; the workflows and
  blocks the step is in under *Call Stack*; expressions in the *Debug
  Console*, with the run's events printed there. The exception filters
  *ensure failed* and *task failed* stop where a check refuses an attempt.
- `launch.json`: the debugger `leash`, with *Leash: Debug a test* and
  *Leash: Debug a run*. A run reaches its models; where it asks a person it
  stops, and `answer approve` (or `reject`, or a value) in the Debug Console
  answers.

## 1.1.0

- **Leash: Show Workflow** draws the program's workflows beside the code as
  a flow of steps, from `leash plan --format json`: an icon a kind, tasks
  with their agent and number of checks, asks with their role, the sides of
  an `if` and the arms of a `match` side by side. A click on a step opens
  its line; the view is drawn again when a file of the program is saved. In
  the title bar of `.leash` files and in the explorer's menu.
- **Leash: Show Run** picks a journal (under the program's `runs/`, or any
  file) and colours the flow by state from `leash status --format json`:
  done, running, waiting (with the question), failed (with the reason), not
  played, skipped; the last output of each task under it. It follows the
  journal as it grows. In the explorer's menu of `.jsonl` files.
- The views follow the theme's colours, load nothing from the network, and
  run one script under a strict Content-Security-Policy. Needs Leash with
  `--format json` on `plan` and `status`.

## 1.0.2

- A workspace is found by its `workspace.leash`, as Leash names it.
- With Leash 2.1.0: errors at their line and column, hover on locals,
  rename in a program that has errors elsewhere, an exact formatting range.

## 1.0.1

- The new Leash logo for the extension and for `.leash` files.
- Named "Leashlang", with the id `nooticr.leashlang`: the name `leash` is
  taken on the Marketplace.

## 1.0.0

The first release on the Marketplace and Open VSX.

- Colours for `.leash` files; comments, brackets and indentation.
- The analyzer as you type (`leash lsp`): errors and warnings under the text,
  hover, go to definition, find references, rename (F2), the outline,
  formatting, completion by the place.
- Finds `leash` on the PATH or in `~/.leash/bin`, where the installer puts
  it; offers to install it when it is not there.
- Commands: check this program, run its tests, restart the language server,
  install the `leash` command.
- Snippets: `workflow`, `agent`, `task`, `ensure`, `ask`, `onfail`, `test`,
  `if`, `for`.
- A status bar item that says whether the analyzer is running.
