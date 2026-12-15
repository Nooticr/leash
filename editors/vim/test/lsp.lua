-- The analyzer in Neovim: `leash lsp` started for a Leash buffer, its
-- diagnostics, hover, go to definition, completion after `.`, the quick
-- fix, rename and formatting, through Neovim's own LSP client.
--
-- Run by run.sh, as
--   nvim --clean --headless --cmd 'set rtp^=editors/vim' -c 'luafile lsp.lua'
-- with $LEASH_TEST_DIR a copy of the fixtures, $LEASH_TEST_OUT the file the
-- results go to, and $LEASH_TEST_LSP the way the server is set up:
--   setup      require("leash").setup()
--   enable     vim.lsp.enable("leash")            (Neovim 0.11+)
--   lspconfig  nvim-lspconfig, with $LEASH_TEST_LSPCONFIG its folder

local dir = os.getenv("LEASH_TEST_DIR")
local mode = os.getenv("LEASH_TEST_LSP") or "setup"
local passed, failed = 0, {}

local function finish()
  local lines = { "passed: " .. passed, "failed: " .. #failed }
  for _, f in ipairs(failed) do
    table.insert(lines, "  FAIL " .. f)
  end
  vim.fn.writefile(lines, os.getenv("LEASH_TEST_OUT"))
  vim.cmd(#failed == 0 and "qall!" or "cquit!")
end

local function check(what, got, want)
  if vim.deep_equal(got, want) then
    passed = passed + 1
  else
    table.insert(failed, what .. ": expected " .. vim.inspect(want) .. ", got " .. vim.inspect(got))
  end
end

local function wait(what, cond, ms)
  local ok = vim.wait(ms or 10000, cond, 50)
  check("waited for " .. what, ok, true)
  return ok
end

local function clients(bufnr)
  local get = vim.lsp.get_clients or vim.lsp.get_active_clients
  return get({ bufnr = bufnr, name = "leash" })
end

-- Where `needle` starts on line `lnum` (1-based): the cursor goes there.
local function cursor_at(lnum, needle)
  local col = vim.fn.getline(lnum):find(needle, 1, true)
  vim.api.nvim_win_set_cursor(0, { lnum, col - 1 })
end

local ok, err = pcall(function()
  -- --- the server is set up -------------------------------------------------
  if mode == "setup" then
    require("leash").setup()
  elseif mode == "enable" then
    vim.lsp.enable("leash")
  elseif mode == "lspconfig" then
    vim.opt.rtp:append(os.getenv("LEASH_TEST_LSPCONFIG"))
    -- As README.md shows it for nvim-lspconfig.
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
  end

  local file = dir .. "/error/main.leash"
  vim.cmd("edit " .. vim.fn.fnameescape(file))
  local buf = vim.api.nvim_get_current_buf()
  check("filetype", vim.bo.filetype, "leash")
  if not wait("the client to attach", function() return #clients(buf) > 0 end) then
    return
  end
  local client = clients(buf)[1]
  check("root of the client", client.config.root_dir, vim.fn.fnamemodify(dir .. "/error", ":p:h"))

  -- --- diagnostics -----------------------------------------------------------
  wait("diagnostics", function() return #vim.diagnostic.get(buf) > 0 end)
  local d = vim.diagnostic.get(buf)
  check("number of diagnostics", #d, 1)
  if d[1] then
    check("diagnostic message", d[1].message, "a Text has no `.wrds` (did you mean `words`?)")
    check("diagnostic place", { d[1].lnum, d[1].col, d[1].end_lnum, d[1].end_col }, { 23, 15, 23, 20 })
    check("diagnostic severity", d[1].severity, vim.diagnostic.severity.ERROR)
    check("diagnostic source", d[1].source, "leash")
  end

  -- --- hover -----------------------------------------------------------------
  local function at(lnum, needle)
    local col = vim.fn.getline(lnum):find(needle, 1, true) - 1
    return {
      textDocument = { uri = vim.uri_from_bufnr(buf) },
      position = { line = lnum - 1, character = col },
    }
  end
  local hover = vim.lsp.buf_request_sync(buf, "textDocument/hover", at(35, "welcome"), 5000)
  local said = hover and hover[client.id] and hover[client.id].result
  check("hover on `welcome`", said and said.contents.value,
    "```leash\nworkflow welcome(name: Text, company: Text) -> Text\n```")
  -- A name the workflow binds: its type, and what gives it.
  hover = vim.lsp.buf_request_sync(buf, "textDocument/hover", at(31, "note"), 5000)
  said = hover and hover[client.id] and hover[client.id].result
  check("hover on `note`", said and said.contents.value,
    "```leash\nnote: Text\n```\nthe result of task `draft`")

  -- --- go to definition (the command a key is mapped to) ---------------------
  cursor_at(35, "welcome")
  vim.lsp.buf.definition()
  wait("the jump to the definition", function() return vim.api.nvim_win_get_cursor(0)[1] == 14 end)
  check("definition of `welcome`", vim.api.nvim_win_get_cursor(0), { 14, 9 })

  -- --- completion after `.` ----------------------------------------------------
  local offers = vim.lsp.buf_request_sync(buf, "textDocument/completion", {
    textDocument = { uri = vim.uri_from_bufnr(buf) },
    position = { line = 29, character = #"  ensure note." },
  }, 5000)
  local labels = {}
  for _, item in ipairs((offers and offers[client.id] and offers[client.id].result or {}).items or {}) do
    labels[item.label] = true
  end
  check("completion after `note.` offers `words`", labels.words, true)
  check("completion after `note.` offers `contains`", labels.contains, true)
  -- And through the omni completion Neovim sets for the buffer.
  check("omnifunc", vim.bo[buf].omnifunc, "v:lua.vim.lsp.omnifunc")

  -- --- the quick fix -----------------------------------------------------------
  cursor_at(24, "wrds")
  vim.lsp.buf.code_action({
    apply = true,
    filter = function(a) return a.isPreferred end,
  })
  wait("the quick fix", function() return vim.fn.getline(24):find("note.words", 1, true) ~= nil end)
  check("line 24 after the quick fix", vim.fn.getline(24), '    ensure note.words >= 8       else "two sentences, not a name"')
  wait("the diagnostics to clear", function() return #vim.diagnostic.get(buf) == 0 end)

  -- --- rename --------------------------------------------------------------------
  cursor_at(21, "note")
  vim.lsp.buf.rename("message")
  wait("the rename", function() return vim.fn.getline(31) == "  return message" end)
  check("line 21 after the rename", vim.fn.getline(21), "  message: Text = task draft {")
  check("line 23 after the rename", vim.fn.getline(23),
    '    ensure message.contains(name)   else "the note names the person"')
  check("line 28 after the rename", vim.fn.getline(28),
    '  ask owner -> ok: Approval { label: "Send this note?" show: message }')
  check("text in strings is left alone", vim.fn.getline(18):find("The note is not getting there", 1, true) ~= nil, true)
  vim.cmd("silent write")
  vim.wait(500)
  check("no diagnostics after the rename", #vim.diagnostic.get(buf), 0)

  -- --- formatting ----------------------------------------------------------------
  local before = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
  local flat = {}
  for i, l in ipairs(before) do
    flat[i] = l:gsub("^%s+", "")
  end
  vim.api.nvim_buf_set_lines(buf, 0, -1, false, flat)
  vim.lsp.buf.format({ bufnr = buf, async = false, timeout_ms = 5000 })
  check("formatting gives back the layout", vim.api.nvim_buf_get_lines(buf, 0, -1, false), before)

  -- --- the outline -------------------------------------------------------------------
  local symbols = vim.lsp.buf_request_sync(buf, "textDocument/documentSymbol",
    { textDocument = { uri = vim.uri_from_bufnr(buf) } }, 5000)
  local names = {}
  for _, s in ipairs(symbols and symbols[client.id] and symbols[client.id].result or {}) do
    names[s.name] = true
  end
  check("document symbols include the agent and the workflow", { names.writer, names.welcome }, { true, true })

  -- --- a second file of the program shares the server --------------------------------
  vim.fn.mkdir(dir .. "/error/tasks", "p")
  vim.fn.writefile({ "// more of the program" }, dir .. "/error/tasks/more.leash")
  vim.cmd("edit " .. vim.fn.fnameescape(dir .. "/error/tasks/more.leash"))
  local other = vim.api.nvim_get_current_buf()
  wait("the client to attach to tasks/more.leash", function() return #clients(other) > 0 end)
  check("tasks/more.leash shares the server", clients(other)[1] and clients(other)[1].id, client.id)
end)

if not ok then
  table.insert(failed, "error: " .. tostring(err))
end
finish()
