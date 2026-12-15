#!/usr/bin/env bash
# leash-mode, tested in a real Emacs, in batch.
#
#   editors/emacs/test/run.sh
#
# Needs `leash` (on the PATH, or LEASH=/path/to/leash) and Emacs 27.1+
# (EMACS=emacs). The test of lsp-mode clones lsp-mode and what it needs
# from GitHub into LEASH_TEST_PLUGINS (default ~/.cache/leash-editor-tests);
# it is skipped when that fails, or with LEASH_TEST_OFFLINE=1.
set -u

here="$(cd "$(dirname "$0")" && pwd)"
mode="$(cd "$here/.." && pwd)"

if [ -n "${LEASH:-}" ]; then
  PATH="$(cd "$(dirname "$LEASH")" && pwd):$PATH"
fi
if ! command -v leash >/dev/null 2>&1; then
  echo "leash is not on the PATH (build it: cargo build --release, then LEASH=target/release/leash)" >&2
  exit 2
fi
export PATH

EMACS="${EMACS:-emacs}"
if ! command -v "$EMACS" >/dev/null 2>&1; then
  echo "skip: $EMACS is not installed"
  exit 0
fi
plugins="${LEASH_TEST_PLUGINS:-$HOME/.cache/leash-editor-tests}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

echo "leash: $(leash --version 2>/dev/null)"
echo "== $("$EMACS" --version | head -n 1)"

passed=0
failed=0
skipped=0

fresh() {
  rm -rf "$work/t"
  cp -R "$here/fixtures" "$work/t"
  export LEASH_TEST_DIR="$work/t"
}

result() {
  if [ "$1" = 0 ]; then
    passed=$((passed + 1))
    printf 'ok    %-40s %s\n' "$2" "$3"
  else
    failed=$((failed + 1))
    printf 'FAIL  %s\n' "$2"
    sed 's/^/      /' "$work/log" | tail -n 60
  fi
}

# Byte-compiled, warnings being errors; the tests load the compiled file.
mkdir -p "$work/lisp"
cp "$mode/leash-mode.el" "$work/lisp/"
"$EMACS" -Q --batch --eval '(setq byte-compile-error-on-warn t)' \
  -f batch-byte-compile "$work/lisp/leash-mode.el" >"$work/log" 2>&1
result $? "byte-compile without warnings" ""

fresh
"$EMACS" -Q --batch -L "$work/lisp" -l "$here/leash-mode-test.el" \
  -f ert-run-tests-batch-and-exit >"$work/log" 2>&1
status=$?
result $status "leash-mode and Eglot (ERT)" "$(grep -E '^Ran [0-9]+ tests' "$work/log")"
if [ $status = 0 ]; then grep -E '^ +passed' "$work/log" | sed 's/^ */      /'; fi

# lsp-mode, from GitHub.
clone() {
  local dir="$plugins/$1"
  [ -d "$dir" ] && return 0
  [ "${LEASH_TEST_OFFLINE:-0}" = 1 ] && return 1
  mkdir -p "$plugins"
  git clone -q --depth 1 "https://github.com/$2" "$dir" >/dev/null 2>&1
}
deps=(lsp-mode:emacs-lsp/lsp-mode dash.el:magnars/dash.el f.el:rejeep/f.el s.el:magnars/s.el
  ht.el:Wilfred/ht.el spinner.el:Malabarba/spinner.el hydra:abo-abo/hydra markdown-mode:jrblevin/markdown-mode)
load=(-L "$work/lisp")
have=1
for d in "${deps[@]}"; do
  if clone "${d%%:*}" "${d#*:}"; then
    load+=(-L "$plugins/${d%%:*}")
  else
    have=0
  fi
done
if [ $have = 1 ]; then
  fresh
  "$EMACS" -Q --batch "${load[@]}" -L "$plugins/lsp-mode/clients" -l "$here/lsp-mode-test.el" \
    -f ert-run-tests-batch-and-exit >"$work/log" 2>&1
  result $? "lsp-mode (ERT)" "$(grep -E '^Ran [0-9]+ tests' "$work/log")"
else
  skipped=$((skipped + 1))
  printf 'skip  %-40s %s\n' "lsp-mode (ERT)" "lsp-mode could not be cloned"
fi

echo
echo "$passed passed, $failed failed, $skipped skipped"
[ "$failed" = 0 ]
