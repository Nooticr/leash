" After an install by a plugin manager (plug.vimrc, lazy.lua): the
" filetype, the colours, the filetype plugin, the indentation, the
" compiler, and in Neovim the language server.

set nomore
let s:passed = 0
let s:failed = []

function! s:Check(what, got, want) abort
  if a:got ==# a:want
    let s:passed += 1
  else
    call add(s:failed, a:what . ': expected ' . string(a:want) . ', got ' . string(a:got))
  endif
endfunction

function! s:Wait(what, cond) abort
  let waited = 0
  while !eval(a:cond) && waited < 10000
    sleep 50m
    let waited += 50
  endwhile
  call s:Check('waited for ' . a:what, eval(a:cond) ? 1 : 0, 1)
endfunction

try
  execute 'edit ' . fnameescape($LEASH_TEST_DIR . '/error/main.leash')
  call s:Check('filetype', &filetype, 'leash')
  call s:Check('syntax', get(b:, 'current_syntax', ''), 'leash')
  call s:Check('colour of `workflow`', synIDattr(synID(14, 1, 1), 'name'), 'leashDeclare')
  call s:Check('commentstring', &commentstring, '// %s')
  call s:Check('indentexpr', &indentexpr, 'LeashIndent(v:lnum)')
  call s:Check('makeprg', &makeprg =~# ' check ' ? 1 : 0, 1)
  if has('nvim')
    call s:Wait('the language server', 'luaeval("#(vim.lsp.get_clients or vim.lsp.get_active_clients)({ bufnr = 0, name = \"leash\" })") > 0')
    call s:Wait('its diagnostics', 'luaeval("#vim.diagnostic.get(0)") == 1')
  endif
catch
  call add(s:failed, 'error: ' . v:exception . ' at ' . v:throwpoint)
endtry

call writefile(['passed: ' . s:passed, 'failed: ' . len(s:failed)] + map(copy(s:failed), '"  FAIL " . v:val'), $LEASH_TEST_OUT)
if empty(s:failed)
  qall!
else
  cquit!
endif
