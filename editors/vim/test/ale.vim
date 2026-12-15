" The analyzer in Vim through ALE (ale_linters/leash/leash.vim): its
" diagnostics in the location list, go to definition, and the fixer that
" runs `leash fmt`. Run by run.sh, with ALE's folder in $LEASH_TEST_ALE.

set nocompatible nomore
execute 'set rtp+=' . fnameescape($LEASH_TEST_ALE)
filetype plugin indent on
syntax on
let g:ale_linters = {'leash': ['leash']}
let g:ale_fixers = {'leash': ['leash#ale_fix']}
let g:ale_lint_on_enter = 1
let g:ale_set_loclist = 1
let g:ale_set_quickfix = 0
runtime plugin/ale.vim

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
  let ms = a:0 ? a:1 : 10000
  let waited = 0
  while !eval(a:cond) && waited < ms
    sleep 50m
    let waited += 50
  endwhile
  call s:Check('waited for ' . a:what, eval(a:cond) ? 1 : 0, 1)
endfunction

try
  execute 'edit ' . fnameescape(s:dir . '/error/main.leash')
  call s:Check('filetype', &filetype, 'leash')
  call s:Check('ALE linters for leash', map(copy(ale#linter#Get('leash')), 'v:val.name'), ['leash'])
  ALELint
  call s:Wait('diagnostics in the location list', '!empty(getloclist(0))')
  let l = getloclist(0)
  call s:Check('number of diagnostics', len(l), 1)
  if len(l) == 1
    call s:Check('diagnostic line', l[0].lnum, 24)
    call s:Check('diagnostic column', l[0].col, 16)
    call s:Check('diagnostic type', l[0].type, 'E')
    call s:Check('diagnostic message', l[0].text =~# 'a Text has no `.wrds` (did you mean `words`?)' ? 1 : 0, 1)
  endif

  " Go to definition: `welcome` in the test, to the workflow.
  call cursor(35, stridx(getline(35), 'welcome') + 1)
  ALEGoToDefinition
  call s:Wait('the jump to the definition', 'line(".") == 14')
  call s:Check('definition of `welcome`', [line('.'), col('.')], [14, 10])

  " The fixer: a line taken to the margin goes back where `leash fmt` puts it.
  call setline(31, 'return note')
  ALEFix
  call s:Wait('the fixer', 'getline(31) ==# "  return note"', 5000)
catch
  call add(s:failed, 'error: ' . v:exception . ' at ' . v:throwpoint)
endtry

call writefile(['passed: ' . s:passed, 'failed: ' . len(s:failed)] + map(copy(s:failed), '"  FAIL " . v:val'), $LEASH_TEST_OUT)
if empty(s:failed)
  qall!
else
  cquit!
endif
