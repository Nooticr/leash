" The analyzer in Vim through vim-lsp, registered as README.md shows it:
" diagnostics, hover, go to definition and formatting. Run by run.sh, with
" vim-lsp's folder in $LEASH_TEST_VIM_LSP.

set nocompatible nomore
execute 'set rtp+=' . fnameescape($LEASH_TEST_VIM_LSP)
filetype plugin indent on
syntax on
let g:lsp_diagnostics_enabled = 1
let g:lsp_use_native_client = 0

" As README.md shows it.
if executable('leash')
  augroup leash_lsp
    autocmd!
    autocmd User lsp_setup call lsp#register_server({
          \ 'name': 'leash',
          \ 'cmd': {server_info -> ['leash', 'lsp']},
          \ 'root_uri': {server_info -> lsp#utils#path_to_uri(leash#root())},
          \ 'allowlist': ['leash'],
          \ })
  augroup END
endif

runtime plugin/lsp.vim
call lsp#enable()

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

function! s:Diagnostics() abort
  let all = lsp#internal#diagnostics#state#_get_all_diagnostics_grouped_by_server_for_uri(lsp#utils#get_buffer_uri(bufnr('%')))
  return get(get(get(all, 'leash', {}), 'params', {}), 'diagnostics', [])
endfunction

try
  execute 'edit ' . fnameescape(s:dir . '/error/main.leash')
  call s:Check('filetype', &filetype, 'leash')
  call s:Wait('the server to run', 'lsp#get_server_status("leash") ==# "running"')
  call s:Wait('diagnostics', '!empty(s:Diagnostics())')
  let d = s:Diagnostics()
  call s:Check('number of diagnostics', len(d), 1)
  if len(d) == 1
    call s:Check('diagnostic message', d[0].message, 'a Text has no `.wrds` (did you mean `words`?)')
    call s:Check('diagnostic range', d[0].range, {'start': {'line': 23, 'character': 15}, 'end': {'line': 23, 'character': 20}})
  endif
  call s:Check('counts', lsp#get_buffer_diagnostics_counts().error, 1)

  " Go to definition: `welcome` in the test, to the workflow.
  call cursor(35, stridx(getline(35), 'welcome') + 1)
  LspDefinition
  call s:Wait('the jump to the definition', 'line(".") == 14')
  call s:Check('definition of `welcome`', [line('.'), col('.')], [14, 10])

  " Formatting.
  call setline(31, 'return note')
  LspDocumentFormatSync
  call s:Check('formatting', getline(31), '  return note')
catch
  call add(s:failed, 'error: ' . v:exception . ' at ' . v:throwpoint)
endtry

call writefile(['passed: ' . s:passed, 'failed: ' . len(s:failed)] + map(copy(s:failed), '"  FAIL " . v:val'), $LEASH_TEST_OUT)
if empty(s:failed)
  qall!
else
  cquit!
endif
