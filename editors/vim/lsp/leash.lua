-- The Leash analyzer, `leash lsp`, for Neovim 0.11 and later:
--
--   vim.lsp.enable("leash")
--
-- Change any of it with vim.lsp.config("leash", { ... }), for instance
-- vim.lsp.config("leash", { cmd = { "/opt/leash/bin/leash", "lsp" } }).
-- `leash` is found in g:leash_command, then on the PATH, then in
-- $LEASH_HOME/bin or ~/.leash/bin. The root is the program's folder: the
-- nearest folder upward with a main.leash or a workspace.leash.
local leash = require("leash")

return {
  cmd = { leash.command() or "leash", "lsp" },
  filetypes = { "leash" },
  root_dir = function(bufnr, on_dir)
    on_dir(leash.root(vim.api.nvim_buf_get_name(bufnr)))
  end,
}
