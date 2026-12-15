# Leash for Vim and Neovim

Colours, indentation, comments and `:make` for `.leash` files, and the
analyzer (`leash lsp`) in Neovim's own LSP client, in ALE, vim-lsp and
coc.nvim. For Vim 8.2+ and 9, and Neovim 0.9+.

The analyzer needs the `leash` command: on the PATH, or in `~/.leash/bin`
where [the installer](https://nooticr.github.io/leash/book/ch01-01-installation.html)
puts it, or named in `g:leash_command`.

## Install

The plugin is this folder, `editors/vim`, of the Leash repository.

**vim-plug** (Vim or Neovim):

```vim
Plug 'Nooticr/leash', { 'rtp': 'editors/vim' }
```

**lazy.nvim**:

```lua
{
  "Nooticr/leash",
  config = function(plugin)
    vim.opt.rtp:append(plugin.dir .. "/editors/vim")
    require("leash").setup()   -- the language server; leave it out if you use another client
  end,
}
```

Keep it loaded at start (no `ft = "leash"`: the filetype is the plugin's to
detect).

**Vim's own packages**, from a clone of the repository:

```sh
mkdir -p ~/.vim/pack/leash/start
ln -s "$PWD/editors/vim" ~/.vim/pack/leash/start/leash
# Neovim: ~/.local/share/nvim/site/pack/leash/start
```

**By hand**: copy the folders of `editors/vim` (`autoload`, `compiler`,
`doc`, `ftdetect`, `ftplugin`, `indent`, `syntax`, and for Neovim `lua` and
`lsp`, for ALE `ale_linters`) into `~/.vim` or `~/.config/nvim`.

Then `:helptags ALL` and `:help leash`.

## What works

| | |
|---|---|
| Filetype | `*.leash` → `leash` |
| Colours | keywords, declarations and their names, types, `ENV_NAMES`, strings and `"""` texts with `{value}` coloured as code, escapes, `//` and `///` comments, numbers, amounts, durations (`30m`), operators |
| Comments | `commentstring` `// %s`, `comments` for `//` and `///` (so `gcc` in Neovim 0.10+, vim-commentary, `o` continuing a comment) |
| Indentation | as `leash fmt`: two spaces a bracket, `calls`/`returns`/`then` one step under the step they continue, `"""` texts left alone |
| `:make` | `leash check` on the program (nearest folder with a `main.leash` or `workspace.leash`, else the file) into the quickfix list: every error, at its line and column; `let g:leash_make = 'analyze'` for `leash analyze` (the warnings and hints too) |
| Commands | `:LeashFormat` (the buffer through `leash fmt -`), `:LeashCheck`, `:LeashTest` (in a terminal) |
| Formatting | `formatprg` is `leash fmt -`: `gggqG` lays the buffer out |
| Options | `g:leash_command`, `g:leash_recommended_style` (0 keeps your indent settings), `g:leash_make`, `g:leash_no_compiler`, `g:leash_format_on_save`, `g:leash_formatprg` (0 leaves `formatprg` alone) |

`:LeashFormat` keeps the cursor and the undo history; `gq` with
`formatprg` lays out what it is given as if it were a whole file, so give
it the whole buffer. `=` re-indents as `leash fmt` would.

## The language server

`leash lsp` gives diagnostics as you type, hover, go to definition,
references, rename, document symbols, formatting, completion (after `.`
and `:`) and a quick fix for "did you mean".

**Neovim 0.11+**, with the plugin installed:

```lua
vim.lsp.enable("leash")
-- to change something: vim.lsp.config("leash", { cmd = { "/opt/leash/bin/leash", "lsp" } })
```

**Neovim 0.9+**:

```lua
require("leash").setup({
  cmd = nil,              -- default { "leash", "lsp" }, leash found as above
  format_on_save = false,
  on_attach = nil,        -- function(client, bufnr)
  capabilities = nil,
})
```

On 0.11 `setup()` uses `vim.lsp.config` and `vim.lsp.enable`; on 0.9 and
0.10, `vim.lsp.start` when a Leash buffer opens. Every file of a program
shares one server, rooted at the program's folder. Then Neovim's own
`K` (hover), `vim.lsp.buf.definition()`, `.references()`, `.rename()`,
`.code_action()`, `.format()` and `CTRL-X CTRL-O` work.

**nvim-lspconfig** (it has no `leash` entry; for Neovim 0.9 and 0.10 —
on 0.11+ use `vim.lsp.enable("leash")`):

```lua
local configs = require("lspconfig.configs")
if not configs.leash then
  configs.leash = {
    default_config = {
      cmd = { "leash", "lsp" },
      filetypes = { "leash" },
      root_dir = require("lspconfig.util").root_pattern("main.leash", "workspace.leash"),
      single_file_support = true,
    },
  }
end
require("lspconfig").leash.setup({})
```

**ALE**: the plugin brings the linter (`ale_linters/leash/leash.vim`, which
runs `leash lsp`). With ALE installed it works as is: diagnostics as you
type, `:ALEHover`, `:ALEGoToDefinition`, `:ALEFindReferences`,
`:ALERename`, `:ALECodeAction`. To format with `leash fmt`:

```vim
let g:ale_fixers = {'leash': ['leash#ale_fix']}
```

**vim-lsp**:

```vim
if executable('leash')
  autocmd User lsp_setup call lsp#register_server({
        \ 'name': 'leash',
        \ 'cmd': {server_info -> ['leash', 'lsp']},
        \ 'root_uri': {server_info -> lsp#utils#path_to_uri(leash#root())},
        \ 'allowlist': ['leash'],
        \ })
endif
```

**coc.nvim**, in `coc-settings.json` (`:CocConfig`):

```json
{
  "languageserver": {
    "leash": {
      "command": "leash",
      "args": ["lsp"],
      "filetypes": ["leash"],
      "rootPatterns": ["main.leash", "workspace.leash"]
    }
  }
}
```

## Tested

`test/run.sh` runs the editors headless on the fixtures in `test/fixtures`
(`examples/welcome` with `note.words` turned into `note.wrds`, and samples
laid out by `leash fmt`):

```sh
cargo build --release
LEASH=target/release/leash editors/vim/test/run.sh
# more Neovims: NVIM_MORE="/opt/nvim-0.11/bin/nvim"
```

It clones vim-plug, lazy.nvim, ALE, vim-lsp, coc.nvim and nvim-lspconfig
from GitHub into `~/.cache/leash-editor-tests` (`LEASH_TEST_PLUGINS`), and
skips what it cannot fetch (`LEASH_TEST_OFFLINE=1` skips them all).

Tested with Vim 9.1, Neovim 0.9.5 and Neovim 0.11.5 on Linux:

| Test | Vim 9.1 | Neovim 0.9.5 | Neovim 0.11.5 |
|---|---|---|---|
| filetype, options, colours at given places, indentation of three samples (re-indented from the margin, compared with `leash fmt`), typed indentation, `:make` (file, line, column, message; from a file in `tasks/`; with `analyze`; six errors at once), `:LeashFormat`, `gq` through `formatprg` | ✓ | ✓ | ✓ |
| installed with vim-plug (`'rtp': 'editors/vim'`) | ✓ | | |
| installed with lazy.nvim (`rtp:append(plugin.dir .. "/editors/vim")`), then the server attaches | | ✓ | ✓ |
| `require("leash").setup()`: diagnostic message and range, hover, go to definition, completion after `.`, the quick fix applied, rename, formatting, document symbols, a second file sharing the server | | ✓ | ✓ |
| `vim.lsp.enable("leash")` (`lsp/leash.lua`): the same | | | ✓ |
| nvim-lspconfig (v0.1.8 on 0.9, current on 0.11): the same | | ✓ | ✓ |
| ALE: diagnostic in the location list (line, column, type), `:ALEGoToDefinition`, `:ALEFix` with `leash#ale_fix` | ✓ | ✓ | ✓ |
| vim-lsp: diagnostic, `:LspDefinition`, `:LspDocumentFormatSync` | ✓ | | |
| coc.nvim: diagnostic, `jumpDefinition`, `format` | ✓ | ✓ | ✓ |

Not tested: Vim 8.2 (the plugin uses nothing newer, but no 8.2 was at
hand), Neovim 0.10, Windows and macOS, vim-plug and packages from GitHub
itself (vim-plug was given a local clone of the repository, which takes
the same `rtp` path), and the commands that open a terminal
(`:LeashCheck`, `:LeashTest`).
