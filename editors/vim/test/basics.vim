" The plugin in Vim and in Neovim, without a language server: the
" filetype, its options, the colours, the indentation, `:make` and
" `:LeashFormat`. Run by run.sh, as
"   vim -Nu NONE -i NONE -es --cmd 'set rtp^=editors/vim' -S basics.vim
" with $LEASH_TEST_DIR a copy of the fixtures and $LEASH_TEST_OUT the
" file the results go to.

filetype plugin indent on
syntax on
set nomore shortmess+=F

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

function! s:True(what, cond) abort
  call s:Check(a:what, a:cond ? 1 : 0, 1)
endfunction

" The syntax group of the innermost item at the start of `needle` (its
" `nth` occurrence) on line `lnum`.
function! s:Syn(lnum, needle, ...) abort
  let nth = a:0 ? a:1 : 1
  let col = -1
  for i in range(nth)
    let col = stridx(getline(a:lnum), a:needle, col + 1)
  endfor
  if col < 0
    return 'no ' . a:needle . ' on line ' . a:lnum
  endif
  let stack = synstack(a:lnum, col + 1)
  return empty(stack) ? '' : synIDattr(stack[-1], 'name')
endfunction

function! s:SynIs(lnum, needle, want, ...) abort
  let nth = a:0 ? a:1 : 1
  call s:Check('syntax of `' . a:needle . '` on line ' . a:lnum, s:Syn(a:lnum, a:needle, nth), a:want)
endfunction

" --- filetype and options -------------------------------------------------
execute 'edit ' . fnameescape(s:dir . '/syntax/sample.leash')
call s:Check('filetype', &filetype, 'leash')
call s:Check('syntax', get(b:, 'current_syntax', ''), 'leash')
call s:Check('commentstring', &commentstring, '// %s')
call s:True('comments has //', &comments =~# '://')
call s:Check('shiftwidth', &shiftwidth, 2)
call s:Check('expandtab', &expandtab, 1)
call s:Check('indentexpr', &indentexpr, 'LeashIndent(v:lnum)')
call s:True('makeprg runs leash check', &makeprg =~# 'leash''\? check ')
call s:True(':LeashFormat exists', exists(':LeashFormat') == 2)

" --- colours --------------------------------------------------------------
call s:SynIs(1, '///', 'leashDocComment')
call s:SynIs(2, 'agent', 'leashStructure')
call s:SynIs(2, 'writer', 'leashTypeName')
call s:SynIs(3, 'anthropic', 'leashConstant')
call s:SynIs(4, 'ANTHROPIC_API_KEY', 'leashEnv')
call s:SynIs(7, 'type', 'leashTypedef')
call s:SynIs(7, 'Spike', 'leashTypeName')
call s:SynIs(7, 'Text', 'leashType')
call s:SynIs(9, 'policy', 'leashStructure')
call s:SynIs(10, 'most', 'leashModifier')
call s:SynIs(10, '2.00', 'leashFloat')
call s:SynIs(13, 'workflow', 'leashDeclare')
call s:SynIs(13, 'watch', 'leashFuncName')
call s:SynIs(13, '"today"', 'leashString')
call s:SynIs(13, '0)', 'leashNumber')
call s:SynIs(13, '->', 'leashOperator')
call s:SynIs(15, 'on', 'leashKeyword')
call s:SynIs(15, 'fail', 'leashStatement')
call s:SynIs(15, 'then', 'leashConditional')
call s:SynIs(16, 'let', 'leashLet')
call s:SynIs(16, 'total', 'leashBinding')
call s:SynIs(17, 'wait', 'leashStatement')
call s:SynIs(17, '30m', 'leashDuration')
call s:SynIs(18, 'if', 'leashConditional')
call s:SynIs(18, 'emit', 'leashKeyword')
call s:SynIs(18, 'spike', 'leashCall')
call s:SynIs(19, 'say', 'leashMacro')
call s:SynIs(19, '"seen', 'leashString')
call s:SynIs(19, '{count', 'leashInterpDelim')
call s:SynIs(19, 'count', 'leashInterp')
call s:SynIs(19, '??', 'leashOperator')
call s:SynIs(19, '"-"', 'leashString')
call s:SynIs(19, ' and', 'leashString')
call s:SynIs(19, '\{', 'leashEscape')
call s:SynIs(19, 'not this', 'leashString')
call s:SynIs(20, '"""', 'leashBlockString')
call s:SynIs(21, 'day', 'leashInterp')
call s:SynIs(21, 'and more', 'leashBlockString')
call s:SynIs(23, 'return', 'leashStatement')
call s:SynIs(23, 'day', 'leashInterp')
call s:SynIs(23, 'sign-ups', 'leashString')
call s:SynIs(23, '// a note', 'leashComment')
" Highlighted at all: the groups are linked to the standard ones.
call s:Check('leashDeclare is linked', synIDattr(synIDtrans(hlID('leashDeclare')), 'name'), 'Statement')
call s:Check('leashInterp is linked', synIDattr(synIDtrans(hlID('leashInterp')), 'name'), 'Identifier')

" --- indentation ------------------------------------------------------------
" Each sample is laid out as `leash fmt` lays it out. Its lines are taken
" to the margin (but for the inside of texts of several lines, which are
" content), then indented again with `=`.
for name in ['welcome', 'report', 'skills']
  execute 'edit! ' . fnameescape(s:dir . '/indent/' . name . '.leash')
  let want = getline(1, '$')
  for l in range(1, line('$'))
    let inside = 0
    for id in synstack(l, 1)
      let inside = inside || synIDattr(id, 'name') ==# 'leashBlockString'
    endfor
    if !inside
      call setline(l, substitute(getline(l), '^\s\+', '', ''))
    endif
  endfor
  normal! gg=G
  let got = getline(1, '$')
  let wrong = filter(range(len(want)), 'got[v:val] !=# want[v:val]')
  call s:Check('indentation of ' . name . '.leash (first wrong line)', empty(wrong) ? 0 : wrong[0] + 1, 0)
endfor

" Typing: after `{` and Enter the next line is one step in, `}` goes back.
enew!
setfiletype leash
execute "normal! iworkflow main() -> Text {\<CR>return \"hi\"\<CR>}"
call s:Check('typed indentation', getline(1, '$'), ['workflow main() -> Text {', '  return "hi"', '}'])
bwipeout!

" --- :make fills the quickfix list -----------------------------------------
let s:error = s:dir . '/error/main.leash'
execute 'edit! ' . fnameescape(s:error)
silent make!
let qf = filter(getqflist(), 'v:val.valid')
call s:Check(':make: entries', len(qf), 1)
if len(qf) == 1
  call s:Check(':make: file', fnamemodify(bufname(qf[0].bufnr), ':p'), fnamemodify(s:error, ':p'))
  call s:Check(':make: line', qf[0].lnum, 24)
  call s:Check(':make: column', qf[0].col, 16)
  call s:Check(':make: message', qf[0].text, 'a Text has no `.wrds` (did you mean `words`?)')
endif

" The same from a file of the program in a sub-folder: :make checks the
" whole program, and the error is in main.leash.
call mkdir(s:dir . '/error/tasks', 'p')
call writefile(['// nothing here'], s:dir . '/error/tasks/more.leash')
execute 'edit! ' . fnameescape(s:dir . '/error/tasks/more.leash')
call s:Check('root of a file in tasks/', leash#root(), fnamemodify(s:dir . '/error', ':p:h'))
silent make!
let qf = filter(getqflist(), 'v:val.valid')
call s:Check(':make from tasks/: entries', len(qf), 1)
if len(qf) == 1
  call s:Check(':make from tasks/: file', fnamemodify(bufname(qf[0].bufnr), ':p'), fnamemodify(s:error, ':p'))
endif

" With `leash analyze`: the line and column of the error itself.
let g:leash_make = 'analyze'
execute 'edit! ' . fnameescape(s:error)
unlet! b:current_compiler current_compiler
compiler leash
call s:True('makeprg runs leash analyze', &makeprg =~# ' analyze ')
silent make!
let qf = filter(getqflist(), 'v:val.valid')
call s:Check(':make (analyze): entries', len(qf), 1)
if len(qf) == 1
  call s:Check(':make (analyze): file', fnamemodify(bufname(qf[0].bufnr), ':p'), fnamemodify(s:error, ':p'))
  call s:Check(':make (analyze): line', qf[0].lnum, 24)
  call s:Check(':make (analyze): column', qf[0].col, 16)
  call s:Check(':make (analyze): type', qf[0].type, 'E')
  call s:Check(':make (analyze): message', qf[0].text, 'a Text has no `.wrds` (did you mean `words`?)')
endif
unlet g:leash_make

" Several errors at once (the syntax sample does not compile).
execute 'edit! ' . fnameescape(s:dir . '/syntax/sample.leash')
unlet! b:current_compiler current_compiler
compiler leash
silent make!
let qf = filter(getqflist(), 'v:val.valid')
call s:Check(':make: entries for sample.leash', len(qf), 6)
call s:Check(':make: lines for sample.leash', map(copy(qf), 'v:val.lnum'), [2, 10, 10, 15, 18, 19])
call s:Check(':make: columns for sample.leash', map(copy(qf), 'v:val.col'), [7, 3, 3, 3, 20, 14])

" `path:LINE: message`, as earlier versions of `leash check` say it.
cexpr ['/tmp/x/main.leash:21: a Text has no `.wrds`']
let qf = filter(getqflist(), 'v:val.valid')
call s:Check('errorformat without a column: line', len(qf) == 1 ? qf[0].lnum : 0, 21)

" --- :LeashFormat ------------------------------------------------------------
execute 'edit! ' . fnameescape(s:dir . '/indent/welcome.leash')
let want = getline(1, '$')
%s/^\s\+//e
call append(0, ['', ''])
LeashFormat
call s:Check(':LeashFormat', getline(1, '$'), want)

" --- gq, through 'formatprg' ---------------------------------------------------
call s:True('formatprg is leash fmt -', &l:formatprg =~# 'leash''\? fmt -$')
%s/^\s\+//e
silent normal! gggqG
call s:Check('gggqG', getline(1, '$'), want)

" A buffer that cannot be read is left as it is.
let broken = ['workflow main() -> Text {', 'say "open']
enew!
setfiletype leash
call setline(1, broken)
silent! LeashFormat
call s:Check(':LeashFormat on a broken buffer', getline(1, '$'), broken)
bwipeout!

" --- the result ---------------------------------------------------------------
let s:lines = ['passed: ' . s:passed, 'failed: ' . len(s:failed)] + map(copy(s:failed), '"  FAIL " . v:val')
call writefile(s:lines, $LEASH_TEST_OUT)
if empty(s:failed)
  qall!
else
  cquit!
endif
