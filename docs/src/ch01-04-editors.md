# Setting up an editor

Leash comes with an *analyzer*: the compiler's checks and a few more, run as
you type. It is the `leash` command itself, started as a language server
(`leash lsp`), so every editor gets the same remarks, in the same places, as
`leash check` and `leash analyze` print in a terminal. This page sets it up
in the editors Leash supports, and says what each one has been tested with.

What every editor below gets from the analyzer:

- the compiler's errors and the analyzer's warnings under the characters
  they are about, before the file is saved;
- a quick fix when a remark proposes a name (`did you mean `words`?`);
- hover: what a name is, for a declaration and for a local (`note: Text`,
  the result of task `draft`);
- go to definition, find references, and rename across the files of a
  program;
- the outline of a file, formatting as `leash fmt` lays it out, and
  completion that fits the place (after `note.`, what a `Text` has).

Each editor needs the `leash` command
([Installation](ch01-01-installation.md)). The integrations look for it on
the `PATH`, then in `~/.leash/bin`, where the installer puts it.

The editor support lives in the repository under
[`editors/`](https://github.com/Nooticr/leash/tree/main/editors), one folder
per editor, each with its README and its tests.

## Visual Studio Code and its relatives

Install the extension *Leashlang* (publisher `nooticr`): search for
"Leashlang" in the Extensions view, or run

```bash
code --install-extension nooticr.leashlang
```

VSCodium, Cursor, Windsurf and the other editors built on VS Code find the
same extension on [Open VSX](https://open-vsx.org/extension/nooticr/leashlang).
Besides the analyzer, it brings colours, snippets (`workflow`, `agent`,
`task`, `ensure`, `ask`, `test` …), the commands *Leash: Check this
program* and *Leash: Run this program's tests*, and a status bar item that
says whether the analyzer runs. When it cannot find `leash`, it says so and
offers to run the installer in a terminal.

It also draws a program. *Leash: Show Workflow* (the icon in the editor's
title bar of a `.leash` file) opens the workflows beside the code as a flow
of steps, one card a step: a task with its agent and its number of checks, an
ask with the role that decides, the two sides of an `if` and the arms of a
`match` side by side. A click on a step puts the cursor on its line, and the
flow is drawn again when the file is saved. *Leash: Show Run* asks for a
journal (those under the program's `runs/`, or any file) and colours the same
flow with the run: done in green, under way in blue, waiting in yellow with
its question, failed in red with the reason, not played in grey, and the
output of each task under it. It follows the journal: a run under way is seen
as it goes. Both read what `leash plan --format json` and `leash status
--format json` give ([The plan and a run as data](ch04-02-the-plan.md#the-plan-and-a-run-as-data)).

And it debugs one. *Debug this test*, written above each `test "..." {`
line, plays the test in VS Code's debugger with its script and no model:
breakpoints in the margin, *Step Over*, *Step Into* a block or a workflow a
step runs, *Step Out*, the values in reach under *Variables*, the workflows
and blocks the step is in under *Call Stack*, expressions read in the
*Debug Console* with the run's events printed there. A `launch.json`
configuration (*Leash: Debug a test*, *Leash: Debug a run*) does the same
for a run on its real models, which stops where it asks a person and is
answered from the console ([Debugging](ch14-03-debugging.md)).

## Vim and Neovim

The plugin is the folder
[`editors/vim`](https://github.com/Nooticr/leash/tree/main/editors/vim). It
works in Vim 8.2 and later and in Neovim 0.9 and later.

With **vim-plug** (Vim or Neovim):

```vim
Plug 'Nooticr/leash', { 'rtp': 'editors/vim' }
```

With **lazy.nvim**:

```lua
{
  "Nooticr/leash",
  config = function(plugin)
    vim.opt.rtp:append(plugin.dir .. "/editors/vim")
    require("leash").setup()
  end,
}
```

The plugin gives `.leash` files their colours, their indentation (the same
as `leash fmt`), `//` comments, `gq` through `leash fmt -`, and `:make`,
which runs `leash check` on the file's program and fills the quickfix list
with each error's file, line and column. `:help leash` has the rest.

**The analyzer in Neovim.** `require("leash").setup()` starts `leash lsp`
for every Leash buffer, one server per program. On Neovim 0.11 and later,
`vim.lsp.enable("leash")` does the same without `setup()`. Neovim's own
keys then work: `K` for hover, `vim.lsp.buf.definition()`, `.references()`,
`.rename()`, `.code_action()` for the quick fix, `.format()`.

**The analyzer in Vim.** Vim has no client of its own; the plugin's README
has the lines for [ALE](https://github.com/dense-analysis/ale) (the plugin
brings ALE's linter), [vim-lsp](https://github.com/prabirshrestha/vim-lsp)
and [coc.nvim](https://github.com/neoclide/coc.nvim), and for
nvim-lspconfig.

## Emacs

The major mode is
[`editors/emacs/leash-mode.el`](https://github.com/Nooticr/leash/tree/main/editors/emacs),
for Emacs 27.1 and later. On Emacs 29, from GitHub:

```elisp
(package-vc-install '(leash-mode :url "https://github.com/Nooticr/leash"
                                 :lisp-dir "editors/emacs"))
```

It colours and indents Leash, lists agents, workflows, tasks and tests in
Imenu, and has `C-c C-c` (`leash check` through `compile`, so `next-error`
walks the errors), `C-c C-t` (the program's tests) and `C-c C-f` (format).
For the analyzer, it registers itself with Eglot, built into Emacs 29:

```elisp
(add-hook 'leash-mode-hook #'eglot-ensure)
```

Flymake then shows the remarks; `xref-find-definitions`, `eglot-rename`,
`eglot-code-actions` and `eglot-format-buffer` work. The README has the
lines for lsp-mode.

## Helix, Zed, and tree-sitter

Helix and Zed colour code with a *tree-sitter* grammar, and Neovim can too.
Leash's is
[`editors/tree-sitter-leash`](https://github.com/Nooticr/leash/tree/main/editors/tree-sitter-leash).
Its README has the `languages.toml` lines for **Helix** (grammar, queries,
and `leash lsp` as the language server) and the lines that register it with
**nvim-treesitter**. The **Zed** extension is
[`editors/zed`](https://github.com/Nooticr/leash/tree/main/editors/zed):
install it with *zed: install dev extension*.

## Any other editor

An editor that speaks the Language Server Protocol starts the analyzer with
the command `leash lsp`, on standard input and output. The root of a
program is the nearest folder above a file with a `main.leash`, or with a
`workspace.leash` for a workspace. An editor that reads TextMate grammars
(Sublime Text, JetBrains IDEs through their TextMate bundles) can load
[`editors/vscode/syntaxes/leash.tmLanguage.json`](https://github.com/Nooticr/leash/tree/main/editors/vscode/syntaxes).

## What has been tested

Every integration is tested in the real editor, by scripts that are in its
folder:

| Editor | Versions | What the tests drive |
|---|---|---|
| VS Code | 1.150 | the extension as packaged: remarks, quick fix, hover, definition, outline, completion, formatting, rename, snippets, commands, the workflow and run views, and the extension without `leash` installed |
| Vim | 9.1 | colours, indentation, `:make`; the analyzer through ALE, vim-lsp and coc.nvim |
| Neovim | 0.9.5, 0.11.5 | the same, and the analyzer through `setup()`, `vim.lsp.enable` and nvim-lspconfig |
| Emacs | 29.3 | colours, indentation, Imenu, `compile`, formatting; the analyzer through Eglot and lsp-mode |
| Helix | 25.07.1 | the grammar, its colours, and the analyzer |

The tree-sitter grammar reads every `.leash` file of the repository and
every listing of this book that compiles without one error. Zed's extension
builds, but has not been run in Zed. Windows and macOS have not been
tested.

## Summary

- The analyzer is `leash lsp`; every editor shows what `leash check` and
  `leash analyze` say, as you type.
- VS Code and its relatives: the *Leashlang* extension.
- Vim and Neovim: `editors/vim`; Emacs: `leash-mode`; Helix and Zed: the
  tree-sitter grammar and `editors/zed`.
- Any other editor: `leash lsp`, and the TextMate grammar.
