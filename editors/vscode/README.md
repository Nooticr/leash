# Leash for VS Code

Colours `.leash` files, handles comments, brackets and indentation, and
starts the language server (`leash lsp`): what `leash analyze` says appears
under the characters it is about as the text is typed, with hover, go to
definition, find references, rename (F2), the outline, formatting and
completion by the place (after `lead.`, what a `Lead` has; after `hub::`,
what a model can do, then the models of the catalogue that do it).

To try it:

```bash
cp -r editors/vscode ~/.vscode/extensions/leash-language
cd ~/.vscode/extensions/leash-language && npm install
```

then restart VS Code. The `leash` command must be on the `PATH`, or named
in the setting `leash.path`. Without `npm install` the colours still load;
the server does not start.

The grammar (`syntaxes/leash.tmLanguage.json`) loads in any editor that
reads TextMate grammars, and the server in any editor that speaks the
Language Server Protocol.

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

What has been checked: the JSON files and the grammar's expressions, and
the server itself, which `tests/analyze.rs` drives over the protocol as an
editor would. This directory has not yet been loaded in VS Code, nor the
two snippets in their editors.

## The icon

`.leash` files carry the language's mark (`icons/leash.png`, the mark alone
on nothing, so it reads on a light or a dark theme). The same mark on its
dark ground is the extension's own icon. The originals are in `assets/` at
the root of the repository.
