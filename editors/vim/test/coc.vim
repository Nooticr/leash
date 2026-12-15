" The analyzer through coc.nvim, with the `languageserver` entry README.md
" shows (written to a coc-settings.json of its own). Run by run.sh, with
" coc.nvim's folder (its `release` branch) in $LEASH_TEST_COC.

set nocompatible nomore
execute 'set rtp+=' . fnameescape($LEASH_TEST_COC)
filetype plugin indent on
syntax on

let s:home = $LEASH_TEST_DIR . '/coc'
call mkdir(s:home . '/data', 'p')
call writefile([
      \ '{',
      \ '  "languageserver": {',
      \ '    "leash": {',
      \ '      "command": "leash",',
      \ '      "args": ["lsp"],',
      \ '      "filetypes": ["leash"],',
      \ '      "rootPatterns": ["main.leash", "workspace.leash"]',
      \ '    }',
      \ '  }',
      \ '}'], s:home . '/coc-settings.json')
let g:coc_config_home = s:home
let g:coc_data_home = s:home . '/data'
let g:coc_disable_startup_warning = 1
runtime plugin/coc.vim

let s:dir = $LEASH_TEST_DIR
let s:passed = 0
let s:failed = []

function! s:Check(what, got, want) abort
  if a:got ==# a:want
    let s:passed += 1
  else
    call add(s:failed, a:what . ': expected ' . string(a:want) . ', got ' . string(a:got))
  endif
endfunction

function! s:Wait(what, cond, ...) abort
  let ms = a:0 ? a:1 : 20000
  let waited = 0
  while !eval(a:cond) && waited < ms
    sleep 100m
    let waited += 100
  endwhile
  call s:Check('waited for ' . a:what, eval(a:cond) ? 1 : 0, 1)
endfunction

function! s:Diagnostics() abort
  try
    return CocAction('diagnosticList')
  catch
    return []
  endtry
endfunction

function! s:Run() abort
  try
    execute 'edit ' . fnameescape(s:dir . '/error/main.leash')
    call s:Check('filetype', &filetype, 'leash')
    call s:Wait('coc to start', 'get(g:, "coc_service_initialized", 0)')
    " coc attaches to the buffers it is told about after it started.
    doautocmd BufEnter
    call s:Wait('diagnostics', '!empty(s:Diagnostics())')
    let d = s:Diagnostics()
    call s:Check('number of diagnostics', len(d), 1)
    if len(d) == 1
      call s:Check('diagnostic message', d[0].message, 'a Text has no `.wrds` (did you mean `words`?)')
      call s:Check('diagnostic place', [d[0].lnum, d[0].col], [24, 16])
    endif

    " Go to definition: `welcome` in the test, to the workflow.
    call cursor(35, stridx(getline(35), 'welcome') + 1)
    call CocAction('jumpDefinition')
    call s:Wait('the jump to the definition', 'line(".") == 14')

    " Formatting.
    call setline(31, 'return note')
    call CocAction('format')
    call s:Wait('formatting', 'getline(31) ==# "  return note"', 5000)
  catch
    call add(s:failed, 'error: ' . v:exception . ' at ' . v:throwpoint)
  endtry
  call s:Finish()
endfunction

function! s:Finish() abort
  call writefile(['passed: ' . s:passed, 'failed: ' . len(s:failed)] + map(copy(s:failed), '"  FAIL " . v:val'), $LEASH_TEST_OUT)
  if empty(s:failed)
    qall!
  else
    cquit!
  endif
endfunction

" coc starts on VimEnter, which comes after this script. Neovim: the test
" runs once it has started. Vim in Ex mode reads its standard input once the
" script is done, and stops there: VimEnter is sent from here.
if has('nvim')
  autocmd VimEnter * call timer_start(100, {-> s:Run()})
else
  doautocmd <nomodeline> VimEnter
  call s:Run()
endif
