-- Leash for Neovim: starts the analyzer, `leash lsp`, for Leash buffers.
--
--   require("leash").setup()                       -- the defaults
--   require("leash").setup({ cmd = { "/opt/leash/bin/leash", "lsp" } })
--
-- On Neovim 0.11 and later it registers the server with vim.lsp.config and
-- turns it on with vim.lsp.enable; on 0.9 and 0.10 it starts it with
-- vim.lsp.start when a Leash buffer opens. Either way every Leash file of
-- one program shares one server, rooted at the program's folder: the
-- nearest folder upward with a main.leash or a workspace.leash.
local M = {}

local uv = vim.uv or vim.loop
local is_windows = uv.os_uname().sysname:find("Windows") ~= nil

M.defaults = {
  -- The command line of the server. Left nil: `leash lsp`, with `leash`
  -- found in g:leash_command, then on the PATH, then in $LEASH_HOME/bin or
  -- ~/.leash/bin, where the installer puts it.
  cmd = nil,
  filetypes = { "leash" },
  -- Format the buffer with the analyzer before it is written.
  format_on_save = false,
  -- Passed through to the client.
  on_attach = nil,
  capabilities = nil,
  settings = nil,
}

M.options = vim.deepcopy(M.defaults)

local function executable(path)
  return path ~= nil and path ~= "" and vim.fn.executable(path) == 1
end

--- The `leash` command, or nil when it is nowhere.
function M.command()
  local set = vim.g.leash_command
  if set ~= nil and set ~= "" then
    set = vim.fn.expand(set)
    if executable(set) then
      return vim.fn.exepath(set) ~= "" and vim.fn.exepath(set) or set
    end
    return nil
  end
  if executable("leash") then
    return vim.fn.exepath("leash")
  end
  local home = os.getenv("LEASH_HOME")
  if home == nil or home == "" then
    home = vim.fn.expand("~/.leash")
  end
  local exe = home .. "/bin/leash" .. (is_windows and ".exe" or "")
  if executable(exe) then
    return exe
  end
  return nil
end

--- The server's command line.
function M.cmd()
  if M.options.cmd then
    return M.options.cmd
  end
  return { M.command() or "leash", "lsp" }
end

--- The folder of the program a file belongs to: the nearest folder upward
--- that holds a main.leash or a workspace.leash, or else the file's own folder.
function M.root(fname)
  if fname == nil or fname == "" then
    return uv.cwd()
  end
  fname = vim.fn.fnamemodify(fname, ":p")
  local dir = vim.fn.fnamemodify(fname, ":h")
  local found = vim.fs.find({ "main.leash", "workspace.leash" }, { upward = true, path = dir })[1]
  if found then
    return vim.fs.dirname(found)
  end
  return dir
end

--- The configuration of the client, as vim.lsp.config and vim.lsp.start
--- take it (root_dir aside: each one names it its own way).
function M.config()
  local o = M.options
  local config = {
    name = "leash",
    cmd = M.cmd(),
    filetypes = o.filetypes,
    on_attach = function(client, bufnr)
      if o.format_on_save then
        vim.api.nvim_create_autocmd("BufWritePre", {
          group = vim.api.nvim_create_augroup("leash_format_" .. bufnr, { clear = true }),
          buffer = bufnr,
          callback = function()
            vim.lsp.buf.format({ bufnr = bufnr, name = "leash", timeout_ms = 3000 })
          end,
        })
      end
      if o.on_attach then
        o.on_attach(client, bufnr)
      end
    end,
  }
  if o.capabilities then
    config.capabilities = o.capabilities
  end
  if o.settings then
    config.settings = o.settings
  end
  return config
end

local function warn_missing()
  if M.options.cmd or M.command() then
    return false
  end
  vim.notify_once(
    "leash: the `leash` command was not found, so the analyzer cannot start. "
      .. "Set g:leash_command, or install it: https://nooticr.github.io/leash/book/ch01-01-installation.html",
    vim.log.levels.WARN
  )
  return true
end

--- Starts (or joins) the server for a buffer, with vim.lsp.start.
function M.start(bufnr)
  bufnr = (bufnr == nil or bufnr == 0) and vim.api.nvim_get_current_buf() or bufnr
  if vim.bo[bufnr].buftype ~= "" or warn_missing() then
    return nil
  end
  local config = M.config()
  config.root_dir = M.root(vim.api.nvim_buf_get_name(bufnr))
  return vim.lsp.start(config, { bufnr = bufnr })
end

--- Whether this Neovim has vim.lsp.config and vim.lsp.enable (0.11+).
function M.has_lsp_config()
  return vim.lsp.config ~= nil and vim.lsp.enable ~= nil and vim.fn.has("nvim-0.11") == 1
end

function M.setup(opts)
  M.options = vim.tbl_deep_extend("force", vim.deepcopy(M.defaults), opts or {})
  -- ftdetect/leash.vim does the same, but a plugin manager may add this
  -- folder to the runtimepath after the filetypes were set up.
  if vim.filetype and vim.filetype.add then
    vim.filetype.add({ extension = { leash = "leash" } })
  end
  if M.has_lsp_config() then
    local config = M.config()
    config.name = nil
    config.root_dir = function(bufnr, on_dir)
      on_dir(M.root(vim.api.nvim_buf_get_name(bufnr)))
    end
    warn_missing()
    vim.lsp.config("leash", config)
    vim.lsp.enable("leash")
    return
  end
  local group = vim.api.nvim_create_augroup("leash_lsp", { clear = true })
  vim.api.nvim_create_autocmd("FileType", {
    group = group,
    pattern = M.options.filetypes,
    callback = function(args)
      M.start(args.buf)
    end,
  })
  -- Buffers opened before setup() was called.
  for _, buf in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_loaded(buf) and vim.tbl_contains(M.options.filetypes, vim.bo[buf].filetype) then
      M.start(buf)
    end
  end
end

return M
