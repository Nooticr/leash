" Vim indent file
" Language:    Leash
" Maintainer:  The Leash authors
" URL:         https://github.com/Nooticr/leash/tree/main/editors/vim
"
" Brace-based, as `leash fmt` lays a program out: a line is indented one
" step more than the line before when that line opens more brackets than it
" closes, and one step less when it starts with a closing bracket. The
" inside of a text of several lines ("""...""") is left as it is.

if exists('b:did_indent')
  finish
endif
let b:did_indent = 1

setlocal indentexpr=LeashIndent(v:lnum)
setlocal indentkeys=0{,0},0),0],!^F,o,O,e,=calls,=returns,=fails,=then
setlocal nolisp
setlocal autoindent

let b:undo_indent = 'setlocal indentexpr< indentkeys< lisp< autoindent<'

if exists('*LeashIndent')
  finish
endif

let s:cpo_save = &cpo
set cpo&vim

" The line as code: its texts emptied and its comment taken away.
function! s:Code(line) abort
  let l = substitute(a:line, '"\%([^"\\]\|\\.\)*"', '""', 'g')
  return substitute(l, '//.*$', '', '')
endfunction

" How many brackets the line leaves open, not counting the closing ones it
" starts with (those already took the line itself back).
function! s:Opened(line) abort
  let code = substitute(s:Code(a:line), '^\s*[)}\]]*', '', '')
  return len(substitute(code, '[^({[]', '', 'g')) - len(substitute(code, '[^)}\]]', '', 'g'))
endfunction

function! s:InBlockText(lnum) abort
  if !exists('g:syntax_on')
    return 0
  endif
  for id in synstack(a:lnum, 1)
    if synIDattr(id, 'name') ==# 'leashBlockString'
      return 1
    endif
  endfor
  return 0
endfunction

" How many brackets a piece of code opens, less those it closes.
function! s:Net(code) abort
  let code = s:Code(a:code)
  return len(substitute(code, '[^({[]', '', 'g')) - len(substitute(code, '[^)}\]]', '', 'g'))
endfunction

" The code line above: past blank lines, and from the line that closes a
" text of several lines to the one that opened it. Returns that line and
" what the closing line opens after its three quotes.
function! s:Above(lnum) abort
  let prev = prevnonblank(a:lnum - 1)
  let tail = 0
  if prev > 1 && s:InBlockText(prev)
    let tail = s:Net(matchstr(getline(prev), '.*"""\zs.*'))
    while prev > 1 && s:InBlockText(prev)
      let prev = prevnonblank(prev - 1)
    endwhile
  endif
  return [prev, tail]
endfunction

" How many steps a line stands further in than its brackets say: in a
" test's script, `calls`, `returns`, `fails` and `then` continue the step above
" them (one step), and what follows a line ending on `returns` hangs under
" it (two steps).
function! s:Extra(lnum, above) abort
  if getline(a:lnum) =~# '^\s*\%(calls\|returns\|fails\|then\)\>'
    return 1
  endif
  if a:above > 0 && s:Code(getline(a:above)) =~# 'returns\s*$'
    return 2
  endif
  return 0
endfunction

function! LeashIndent(lnum) abort
  if s:InBlockText(a:lnum)
    return -1
  endif
  let [prev, tail] = s:Above(a:lnum)
  if prev == 0
    return 0
  endif
  let sw = exists('*shiftwidth') ? shiftwidth() : &shiftwidth
  " The depth of the brackets at the start of this line, as `leash fmt`
  " counts it.
  let depth = max([0, indent(prev) - s:Extra(prev, s:Above(prev)[0]) * sw])
        \ + (s:Opened(getline(prev)) + tail) * sw
  let closers = len(matchstr(getline(a:lnum), '^\s*\zs[)}\]]*'))
  return max([0, depth - closers * sw + s:Extra(a:lnum, prev) * sw])
endfunction

let &cpo = s:cpo_save
unlet s:cpo_save
