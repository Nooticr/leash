" Vim compiler file
" Compiler:    leash check (or leash analyze), for the Leash workflow language
" Maintainer:  The Leash authors
" URL:         https://github.com/Nooticr/leash/tree/main/editors/vim
"
" `:make` checks the program the current file belongs to: the nearest
" folder upward that holds a main.leash or a workspace.leash. With
" `let g:leash_make = 'analyze'` it runs `leash analyze` instead, which
" reports every error at once, with its column, and the warnings and hints.

if exists('current_compiler')
  finish
endif
let current_compiler = 'leash'

if exists(':CompilerSet') != 2
  command -nargs=* CompilerSet setlocal <args>
endif

let s:cpo_save = &cpo
set cpo&vim

let s:word = get(g:, 'leash_make', 'check') ==# 'analyze' ? 'analyze' : 'check'
execute 'CompilerSet makeprg=' . escape(substitute(leash#makeprg(), ' check ', ' ' . s:word . ' ', ''), ' \|"')

" leash analyze:
"   error[types]: a Text has no `.wrds` (did you mean `words`?)
"     --> path/main.leash:24:16
" leash check (`path:line: message` too, as earlier versions say it):
"   path/main.leash:24:16: a Text has no `.wrds` (did you mean `words`?)
"         24 |     ensure note.wrds >= 8 else "two sentences, not a name"
"            |                ^^^^^
"   1 error(s): nothing was run
CompilerSet errorformat=
      \%Eerror[%.%#]:\ %m,
      \%Wwarning[%.%#]:\ %m,
      \%Ihint[%.%#]:\ %m,
      \%Z%\\s%#-->\ %f:%l:%c,
      \%Z%\\s%#-->\ %f,
      \%f:%l:%c:\ %m,
      \%f:%l:\ %m,
      \%-G%.%#

let &cpo = s:cpo_save
unlet s:cpo_save
