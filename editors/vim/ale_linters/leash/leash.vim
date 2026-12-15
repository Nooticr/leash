" ALE linter for Leash: the analyzer, `leash lsp`, as a language server.
" Diagnostics as the text is typed; with ALE's own commands, hover
" (:ALEHover), go to definition (:ALEGoToDefinition), references
" (:ALEFindReferences), rename (:ALERename), completion and code actions
" (:ALECodeAction). Needs ALE: https://github.com/dense-analysis/ale

function! ale_linters#leash#leash#Executable(buffer) abort
  let cmd = leash#command()
  return empty(cmd) ? 'leash' : cmd
endfunction

function! ale_linters#leash#leash#ProjectRoot(buffer) abort
  return leash#root(fnamemodify(bufname(a:buffer), ':p'))
endfunction

call ale#linter#Define('leash', {
\   'name': 'leash',
\   'lsp': 'stdio',
\   'executable': function('ale_linters#leash#leash#Executable'),
\   'command': '%e lsp',
\   'project_root': function('ale_linters#leash#leash#ProjectRoot'),
\})
