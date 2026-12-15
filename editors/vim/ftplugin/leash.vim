" Vim filetype plugin
" Language:    Leash
" Maintainer:  The Leash authors
" URL:         https://github.com/Nooticr/leash/tree/main/editors/vim

if exists('b:did_ftplugin')
  finish
endif
let b:did_ftplugin = 1

let s:cpo_save = &cpo
set cpo&vim

" `//` comments, `///` documentation; continued by `o` and on Enter.
setlocal commentstring=//\ %s
setlocal comments=:///,://
setlocal formatoptions-=t formatoptions+=croql

" As `leash fmt` writes a program: two spaces a level.
if get(g:, 'leash_recommended_style', 1)
  setlocal expandtab shiftwidth=2 softtabstop=2 tabstop=8
endif

setlocal suffixesadd=.leash
setlocal iskeyword+=192-255

let b:undo_ftplugin = 'setlocal commentstring< comments< formatoptions< expandtab< shiftwidth< softtabstop< tabstop< suffixesadd< iskeyword<'

" `:make` checks the program this file belongs to (compiler/leash.vim).
if !get(g:, 'leash_no_compiler', 0)
  compiler leash
  let b:undo_ftplugin .= ' | setlocal makeprg< errorformat<'
endif

" `gq` lays the text out with `leash fmt -` (`gggqG` for the buffer).
if get(g:, 'leash_formatprg', 1) && !empty(leash#formatprg())
  let &l:formatprg = leash#formatprg()
  let b:undo_ftplugin .= ' | setlocal formatprg<'
endif

command! -buffer -bar LeashFormat call leash#format()
command! -buffer -bar LeashCheck  call leash#run('check')
command! -buffer -bar -nargs=* LeashTest call leash#run('test', <q-args>)
let b:undo_ftplugin .= ' | silent! delcommand -buffer LeashFormat | silent! delcommand -buffer LeashCheck | silent! delcommand -buffer LeashTest'

if get(g:, 'leash_format_on_save', 0)
  augroup leash_format_on_save
    autocmd! * <buffer>
    autocmd BufWritePre <buffer> call leash#format()
  augroup END
  let b:undo_ftplugin .= ' | execute "autocmd! leash_format_on_save * <buffer>"'
endif

let &cpo = s:cpo_save
unlet s:cpo_save
