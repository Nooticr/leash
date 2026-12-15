# Changelog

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
