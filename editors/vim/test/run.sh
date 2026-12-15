#!/usr/bin/env bash
# The Vim and Neovim plugin, tested in the real editors, headless.
#
#   editors/vim/test/run.sh
#
# Needs `leash` (on the PATH, or LEASH=/path/to/leash), and the editors:
#   VIM=vim            Vim 8.2+ or 9
#   NVIM=nvim          Neovim 0.9+; NVIM_MORE="/path/to/nvim-0.11 ..." for more
# Third-party plugins (vim-plug, lazy.nvim, ALE, vim-lsp, coc.nvim,
# nvim-lspconfig) are cloned from GitHub into LEASH_TEST_PLUGINS (default
# ~/.cache/leash-editor-tests); their tests are skipped when that fails, or
# with LEASH_TEST_OFFLINE=1. An editor that is not installed is skipped.
set -u

here="$(cd "$(dirname "$0")" && pwd)"
plugin="$(cd "$here/.." && pwd)"
repo="$(cd "$plugin/../.." && pwd)"

if [ -n "${LEASH:-}" ]; then
  PATH="$(cd "$(dirname "$LEASH")" && pwd):$PATH"
fi
if ! command -v leash >/dev/null 2>&1; then
  echo "leash is not on the PATH (build it: cargo build --release, then LEASH=target/release/leash)" >&2
  exit 2
fi
export PATH

VIM="${VIM:-vim}"
NVIM="${NVIM:-nvim}"
plugins="${LEASH_TEST_PLUGINS:-$HOME/.cache/leash-editor-tests}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

passed=0
failed=0
skipped=0
failures=()

# A fresh copy of the fixtures for each test: some of them change files.
fresh() {
  rm -rf "$work/t"
  cp -R "$here/fixtures" "$work/t"
  export LEASH_TEST_DIR="$work/t" LEASH_TEST_OUT="$work/out"
  rm -f "$work/out"
}

# run NAME COMMAND...: the command writes its results to $LEASH_TEST_OUT.
run() {
  local name="$1"
  shift
  fresh
  if timeout 180 "$@" >"$work/log" 2>&1 </dev/null && [ -f "$work/out" ] && grep -q '^failed: 0$' "$work/out"; then
    passed=$((passed + 1))
    printf 'ok    %-50s %s\n' "$name" "$(head -n 1 "$work/out")"
  else
    failed=$((failed + 1))
    failures+=("$name")
    printf 'FAIL  %s\n' "$name"
    if [ -f "$work/out" ]; then sed 's/^/      /' "$work/out"; else sed 's/^/      /' "$work/log" | tail -n 20; fi
  fi
}

skip() {
  skipped=$((skipped + 1))
  printf 'skip  %-50s %s\n' "$1" "$2"
}

# clone NAME URL [BRANCH]: a plugin in $plugins/NAME, or nothing.
clone() {
  local dir="$plugins/$1"
  if [ -d "$dir" ]; then
    echo "$dir"
    return
  fi
  if [ "${LEASH_TEST_OFFLINE:-0}" = 1 ]; then
    return
  fi
  mkdir -p "$plugins"
  if git clone -q --depth 1 ${3:+--branch "$3"} "$2" "$dir" >/dev/null 2>&1; then
    echo "$dir"
  fi
}

version_of() {
  "$1" --version 2>/dev/null | head -n 1
}

plug="$(clone vim-plug https://github.com/junegunn/vim-plug)"
lazy="$(clone lazy.nvim https://github.com/folke/lazy.nvim stable)"
ale="$(clone ale https://github.com/dense-analysis/ale)"
vimlsp="$(clone vim-lsp https://github.com/prabirshrestha/vim-lsp)"
coc="$(clone coc.nvim https://github.com/neoclide/coc.nvim release)"
lspconfig="$(clone nvim-lspconfig https://github.com/neovim/nvim-lspconfig)"
# The last nvim-lspconfig for Neovim 0.9 and 0.10.
lspconfig_old="$(clone nvim-lspconfig-0.1.8 https://github.com/neovim/nvim-lspconfig v0.1.8)"

echo "leash: $(leash --version 2>/dev/null)"

# --- Vim ---------------------------------------------------------------------
if command -v "$VIM" >/dev/null 2>&1; then
  v="$(version_of "$VIM")"
  echo "== $v"
  vim_es=("$VIM" -Nu NONE -i NONE -es --cmd "set rtp^=$plugin")
  run "vim: filetype, colours, indent, :make" "${vim_es[@]}" -S "$here/basics.vim"
  if [ -n "$plug" ]; then
    run "vim: installed with vim-plug" env LEASH_TEST_REPO="$repo" LEASH_TEST_PLUG="$plug/plug.vim" \
      "$VIM" -Nu "$here/plug.vimrc" -i NONE -es -S "$here/installed.vim"
  else skip "vim: installed with vim-plug" "vim-plug could not be cloned"; fi
  if [ -n "$ale" ]; then
    run "vim: ALE" env LEASH_TEST_ALE="$ale" "${vim_es[@]}" -S "$here/ale.vim"
  else skip "vim: ALE" "ALE could not be cloned"; fi
  if [ -n "$vimlsp" ]; then
    run "vim: vim-lsp" env LEASH_TEST_VIM_LSP="$vimlsp" "${vim_es[@]}" -S "$here/vim-lsp.vim"
  else skip "vim: vim-lsp" "vim-lsp could not be cloned"; fi
  if [ -n "$coc" ] && command -v node >/dev/null 2>&1; then
    run "vim: coc.nvim" env LEASH_TEST_COC="$coc" "${vim_es[@]}" -S "$here/coc.vim"
  else skip "vim: coc.nvim" "coc.nvim could not be cloned, or no node"; fi
else
  skip "vim" "$VIM is not installed"
fi

# --- Neovim ------------------------------------------------------------------
nvims=()
command -v "$NVIM" >/dev/null 2>&1 && nvims+=("$NVIM")
for n in ${NVIM_MORE:-}; do
  command -v "$n" >/dev/null 2>&1 && nvims+=("$n")
done
[ ${#nvims[@]} -eq 0 ] && skip "neovim" "$NVIM is not installed"

for n in "${nvims[@]}"; do
  v="$(version_of "$n")"
  short="${v#NVIM }"
  echo "== $v"
  nv=("$n" --clean --headless --cmd "set rtp^=$plugin")
  modern="$("$n" --clean --headless -c 'lua io.stdout:write(vim.fn.has("nvim-0.11"))' -c 'qa!' 2>/dev/null)"
  run "nvim $short: filetype, colours, indent, :make" "${nv[@]}" -S "$here/basics.vim"
  run "nvim $short: LSP via require('leash').setup()" env LEASH_TEST_LSP=setup "${nv[@]}" -c "luafile $here/lsp.lua"
  if [ "$modern" = 1 ]; then
    run "nvim $short: LSP via vim.lsp.enable('leash')" env LEASH_TEST_LSP=enable "${nv[@]}" -c "luafile $here/lsp.lua"
    config="$lspconfig"
  else
    skip "nvim $short: LSP via vim.lsp.enable('leash')" "needs Neovim 0.11"
    config="$lspconfig_old"
  fi
  if [ -n "$config" ]; then
    run "nvim $short: LSP via nvim-lspconfig" env LEASH_TEST_LSP=lspconfig LEASH_TEST_LSPCONFIG="$config" "${nv[@]}" -c "luafile $here/lsp.lua"
  else skip "nvim $short: LSP via nvim-lspconfig" "nvim-lspconfig could not be cloned"; fi
  if [ -n "$lazy" ]; then
    run "nvim $short: installed with lazy.nvim" env LEASH_TEST_REPO="$repo" LEASH_TEST_LAZY="$lazy" \
      XDG_CONFIG_HOME="$work/xdg" XDG_DATA_HOME="$work/xdg" XDG_STATE_HOME="$work/xdg" XDG_CACHE_HOME="$work/xdg" \
      "$n" --headless -u "$here/lazy.lua" -i NONE -S "$here/installed.vim"
  else skip "nvim $short: installed with lazy.nvim" "lazy.nvim could not be cloned"; fi
  if [ -n "$ale" ]; then
    run "nvim $short: ALE" env LEASH_TEST_ALE="$ale" "${nv[@]}" -S "$here/ale.vim"
  else skip "nvim $short: ALE" "ALE could not be cloned"; fi
  if [ -n "$coc" ] && command -v node >/dev/null 2>&1; then
    run "nvim $short: coc.nvim" env LEASH_TEST_COC="$coc" "${nv[@]}" -S "$here/coc.vim"
  else skip "nvim $short: coc.nvim" "coc.nvim could not be cloned, or no node"; fi
done

echo
echo "$passed passed, $failed failed, $skipped skipped"
if [ "$failed" -gt 0 ]; then
  printf '  failed: %s\n' "${failures[@]}"
  exit 1
fi
