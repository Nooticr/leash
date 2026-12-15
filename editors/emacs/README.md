# Leash for Emacs

`leash-mode`, a major mode for `.leash` files (Emacs 27.1+): colours,
indentation as `leash fmt` lays a program out, comments, Imenu, `leash
check` through `compile`, `leash fmt` on the buffer, and the analyzer
(`leash lsp`) registered with Eglot.

The analyzer and the commands need the `leash` command: on the PATH, or in
`~/.leash/bin` where [the installer](https://nooticr.github.io/leash/book/ch01-01-installation.html)
puts it, or named in `leash-command`.

## Install

The mode is one file, `editors/emacs/leash-mode.el`, of the Leash
repository.

**From a clone**:

```elisp
(add-to-list 'load-path "/path/to/leash/editors/emacs")
(require 'leash-mode)
```

or with `use-package`:

```elisp
(use-package leash-mode
  :load-path "/path/to/leash/editors/emacs")
```

**Emacs 29+, from GitHub** with `package-vc`:

```elisp
(package-vc-install '(leash-mode :url "https://github.com/Nooticr/leash"
                                 :lisp-dir "editors/emacs"))
```

(Emacs 30: `(use-package leash-mode :vc (:url "https://github.com/Nooticr/leash" :lisp-dir "editors/emacs"))`.)

**straight.el**:

```elisp
(straight-use-package
 '(leash-mode :type git :host github :repo "Nooticr/leash"
              :files ("editors/emacs/leash-mode.el")))
```

The file has the headers MELPA asks for; it is not on MELPA yet.

## What works

| | |
|---|---|
| Mode | `leash-mode` for `*.leash` |
| Colours | keywords, declarations and the names they declare (`workflow welcome`, `agent writer`, `let total`), types, `ENV_NAMES`, constants, calls, strings and `"""` texts of several lines with the `{value}` inside them in `leash-interpolation-face`, `//` comments and `///` doc comments, numbers, amounts and durations (`30m`) |
| Indentation | as `leash fmt`: `leash-indent-offset` (2) a bracket, closing brackets back, `calls`/`returns`/`then` one level under the step they continue, `"""` texts left alone; `}` re-indents as it is typed |
| Comments | `M-;`, `comment-region`, `//` |
| Imenu | Agents, Workflows, Tasks, Types, Functions, Tools, Tests |
| `C-c C-c` | `leash-check`: `leash check` on the program (the nearest folder with a `main.leash` or `workspace.leash`, else the file) in `compile`: every error, at its line and column; `M-g n` goes to each. `(setq leash-check-command "analyze")` runs `leash analyze`, which gives the warnings and hints too |
| `C-c C-t` | `leash-test`: `leash test` on the program, in `compile` |
| `C-c C-f` | `leash-format-buffer`: the buffer through `leash fmt -` (`leash-format-on-save` to do it on save) |
| Projects | a Leash program outside version control is a project of its own for `project.el` (so Eglot need not ask where its root is) |

`compile` reads both `leash check` (`path:LINE: message`) and `leash
analyze` (`error[code]: message` then `--> path:LINE:COL`, with warnings
and hints as such), whoever runs them: the entries are added to
`compilation-error-regexp-alist`.

## The language server

**Eglot** (built in since Emacs 29): `leash-mode` registers the analyzer,
so `M-x eglot` in a Leash buffer starts it, and

```elisp
(add-hook 'leash-mode-hook #'eglot-ensure)
```

starts it for every Leash file. Diagnostics come through Flymake as you
type; `eldoc` shows the hover, `M-.` goes to the definition, `M-?` to the
references, `eglot-rename`, `eglot-format-buffer`, `completion-at-point`
and `eglot-code-actions` (the quick fix of a "did you mean") work.
The registration is the same as

```elisp
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs '(leash-mode "leash" "lsp")))
```

except that `leash` is found where `leash-command` says, or in
`~/.leash/bin`.

**lsp-mode**:

```elisp
(with-eval-after-load 'lsp-mode
  (add-to-list 'lsp-language-id-configuration '(leash-mode . "leash"))
  (lsp-register-client
   (make-lsp-client :new-connection (lsp-stdio-connection '("leash" "lsp"))
                    :activation-fn (lsp-activate-on "leash")
                    :server-id 'leash)))
(add-hook 'leash-mode-hook #'lsp-deferred)
```

## Tested

`test/run.sh` byte-compiles `leash-mode.el` with warnings as errors, then
runs the ERT tests in `test/` in Emacs, in batch, on the fixtures in
`test/fixtures` (`examples/welcome` with `note.words` turned into
`note.wrds`, and samples laid out by `leash fmt`):

```sh
cargo build --release
LEASH=target/release/leash editors/emacs/test/run.sh
```

With Emacs 29.3 on Linux, all pass:

- the mode is chosen for `.leash`; `comment-region` writes `// `;
- the faces at 38 places of a sample (keywords, declared names, types,
  constants, `ENV_NAMES`, numbers and durations, strings, `{value}` inside
  strings and `"""` texts and not after `\{`, the code after a `"""` text,
  comments, doc comments);
- three samples taken to the margin and indented again give back what
  `leash fmt` wrote; typed indentation;
- Imenu lists the agent, the workflow, the task and the test;
- `leash-check` in `compile`: the file, line, column and type of the
  error; six errors at once; with `analyze`, the line and column;
  `next-error` goes to the line;
- `leash-format-buffer`;
- Eglot connects to `leash lsp` and Flymake gets the diagnostic (message,
  line and column); go to definition (`xref-find-definitions`), completion
  after `note.`, the quick fix (`eglot-code-action-quickfix`), formatting,
  rename;
- lsp-mode, registered as above (cloned from GitHub with its
  dependencies): the diagnostic, hover, formatting.

By hand, `package-vc-install` with `:lisp-dir "editors/emacs"` from a local
clone of the repository installed and compiled the mode, and opened
`examples/welcome/main.leash` in it.

Not tested: Emacs 27 and 28 (the mode uses nothing newer than 27.1, but no
27 or 28 was at hand; Eglot there comes from GNU ELPA), `package-vc` and
straight.el from GitHub itself, Windows and macOS.
