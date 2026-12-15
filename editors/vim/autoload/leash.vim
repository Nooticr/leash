" Leash for Vim and Neovim: what the filetype plugin and the commands share.
" Maintainer:  The Leash authors
" URL:         https://github.com/Nooticr/leash/tree/main/editors/vim

let s:cpo_save = &cpo
set cpo&vim

" The `leash` command: g:leash_command when set, else `leash` on the PATH,
" else where the installer puts it ($LEASH_HOME/bin, ~/.leash/bin). Empty
" when it is nowhere.
function! leash#command() abort
  let set = get(g:, 'leash_command', '')
  if !empty(set)
    let set = expand(set)
    return executable(set) ? (set =~# '[/\\]' ? set : exepath(set)) : ''
  endif
  if executable('leash')
    return exepath('leash')
  endif
  let home = empty($LEASH_HOME) ? expand('~/.leash') : $LEASH_HOME
  let exe = home . '/bin/leash' . (has('win32') ? '.exe' : '')
  return executable(exe) ? exe : ''
endfunction

" The folder of the program a file belongs to: the nearest folder upward
" that holds a main.leash or a leash.toml, or else the file's own folder.
function! leash#root(...) abort
  let file = fnamemodify(a:0 ? a:1 : expand('%'), ':p')
  let dir = fnamemodify(file, ':h')
  let here = dir
  while 1
    if filereadable(dir . '/main.leash') || filereadable(dir . '/leash.toml')
      return dir
    endif
    let up = fnamemodify(dir, ':h')
    if up ==# dir
      return here
    endif
    let dir = up
  endwhile
endfunction

" What `leash check` and `leash test` are given for a file: the folder of
" its program, or the file alone when no folder above it holds a
" main.leash or a leash.toml.
function! leash#program(...) abort
  let file = fnamemodify(a:0 ? a:1 : expand('%'), ':p')
  let dir = file
  while 1
    let up = fnamemodify(dir, ':h')
    if up ==# dir
      return file
    endif
    let dir = up
    if filereadable(dir . '/main.leash') || filereadable(dir . '/leash.toml')
      return dir
    endif
  endwhile
endfunction

" What `:make` runs for the program of the current buffer.
function! leash#makeprg() abort
  let cmd = leash#command()
  if empty(cmd)
    let cmd = 'leash'
  endif
  return shellescape(cmd) . ' check ' . shellescape(leash#program())
endfunction

function! s:NoCommand() abort
  echohl WarningMsg
  echomsg 'leash: the `leash` command was not found (set g:leash_command, or install it: https://nooticr.github.io/leash/book/ch01-01-installation.html)'
  echohl None
endfunction

" Lays the buffer out as `leash fmt` does. `leash fmt` works on files, so
" the buffer goes through a file of its own; the cursor and the undo
" history stay. A buffer that cannot be read is left as it is.
function! leash#format() abort
  let cmd = leash#command()
  if empty(cmd)
    call s:NoCommand()
    return
  endif
  let dir = tempname()
  call mkdir(dir, 'p')
  let tmp = dir . '/buffer.leash'
  call writefile(getline(1, '$'), tmp)
  let out = system(shellescape(cmd) . ' fmt ' . shellescape(tmp))
  let failed = v:shell_error
  let laid = readfile(tmp)
  call delete(dir, 'rf')
  if failed
    echohl ErrorMsg
    echomsg 'leash fmt: ' . substitute(substitute(out, '\n\+$', '', ''), '\n', ' ', 'g')
    echohl None
    return
  endif
  if laid ==# getline(1, '$')
    return
  endif
  let view = winsaveview()
  silent! undojoin
  if len(laid) < line('$')
    silent execute (len(laid) + 1) . ',$delete _'
  endif
  call setline(1, laid)
  call winrestview(view)
endfunction

" `:LeashTest`, `:LeashCheck`: a leash command on the program of the
" current buffer, in a terminal when there is one.
function! leash#run(word, ...) abort
  let cmd = leash#command()
  if empty(cmd)
    call s:NoCommand()
    return
  endif
  let line = shellescape(cmd) . ' ' . a:word . ' ' . shellescape(leash#program()) . (a:0 && !empty(a:1) ? ' ' . a:1 : '')
  let line = escape(line, '%#!')
  if has('nvim')
    execute 'botright split | terminal ' . line
  elseif has('terminal')
    execute 'botright terminal ++shell ' . line
  else
    execute '!' . line
  endif
endfunction

" For ALE: `let g:ale_fixers = {'leash': ['leash#ale_fix']}` lays the
" buffer out with `leash fmt`, on a copy ALE makes.
function! leash#ale_fix(buffer) abort
  let cmd = leash#command()
  if empty(cmd)
    return 0
  endif
  return {
        \ 'command': ale#Escape(cmd) . ' fmt %t',
        \ 'read_temporary_file': 1,
        \ }
endfunction

let &cpo = s:cpo_save
unlet s:cpo_save
