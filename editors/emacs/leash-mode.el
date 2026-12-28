;;; leash-mode.el --- Major mode for Leash, the workflow language for agents  -*- lexical-binding: t; -*-

;; Copyright (C) 2026 The Leash authors

;; Author: The Leash authors
;; Maintainer: The Leash authors
;; URL: https://github.com/Nooticr/leash
;; Version: 1.0.0
;; Package-Requires: ((emacs "27.1"))
;; Keywords: languages
;; SPDX-License-Identifier: MIT OR Apache-2.0

;; This file is not part of GNU Emacs.

;;; Commentary:

;; A major mode for Leash (https://nooticr.github.io/leash/), a language
;; for workflows that LLM agents carry out.
;;
;; It gives `.leash' files colours (keywords, declarations and the names
;; they declare, types, strings and texts of several lines with the
;; `{value}' inside them coloured, comments and doc comments, numbers,
;; durations), indentation as `leash fmt' lays a program out, comments,
;; an index of the agents, workflows, tasks, types and tests for Imenu,
;; `leash check' through `compile' (\\[leash-check]), `leash fmt' on the
;; buffer (\\[leash-format-buffer]) and `leash test' (\\[leash-test]).
;;
;; The analyzer, `leash lsp', is registered with Eglot: \\[eglot] in a
;; Leash buffer starts it, for diagnostics as you type (Flymake), hover,
;; go to definition, references, rename, the outline, formatting,
;; completion and a quick fix.  For lsp-mode, see README.md.
;;
;; The `leash' command is found in `leash-command', then on the PATH, then
;; in $LEASH_HOME/bin or ~/.leash/bin, where the installer puts it.

;;; Code:

(require 'compile)
(require 'imenu)
(require 'subr-x)

(defgroup leash nil
  "Leash, the workflow language for agents."
  :group 'languages
  :prefix "leash-"
  :link '(url-link "https://nooticr.github.io/leash/"))

(defcustom leash-command nil
  "The `leash' command: a full path, or a name on the PATH.
Nil: `leash' on the PATH, then $LEASH_HOME/bin, then ~/.leash/bin."
  :type '(choice (const :tag "Find it" nil) string)
  :safe (lambda (v) (or (null v) (stringp v))))

(defcustom leash-indent-offset 2
  "How far a level of brackets is indented.  `leash fmt' uses 2."
  :type 'integer
  :safe #'integerp)

(defcustom leash-check-command "check"
  "What \\[leash-check] runs: \"check\" or \"analyze\".
`leash check' gives every error with its line and column; `leash
analyze' gives the warnings and hints too."
  :type '(choice (const "check") (const "analyze")))

(defcustom leash-format-on-save nil
  "When non-nil, lay the buffer out with `leash fmt' before saving."
  :type 'boolean)

(defface leash-interpolation-face
  '((t :inherit font-lock-variable-name-face))
  "Face for the `{value}' inside a Leash string.")

;;;; The command

(defun leash--find-command ()
  "The `leash' command, or nil when it cannot be found."
  (let ((exe (if (eq system-type 'windows-nt) "leash.exe" "leash")))
    (cond
     (leash-command
      (let ((set (expand-file-name leash-command)))
        (cond ((string-match-p "[/\\\\]" leash-command)
               (and (file-executable-p set) set))
              (t (executable-find leash-command)))))
     ((executable-find exe))
     (t (let* ((home (or (getenv "LEASH_HOME") (expand-file-name "~/.leash")))
               (installed (expand-file-name (concat "bin/" exe) home)))
          (and (file-executable-p installed) installed))))))

(defun leash--command ()
  "Return the `leash' command; signal an error with the way to get it if missing."
  (or (leash--find-command)
      (user-error "The `leash' command was not found: set `leash-command', or install it (https://nooticr.github.io/leash/book/ch01-01-installation.html)")))

;;;; Programs

(defun leash-root (&optional file)
  "The folder of the program FILE belongs to.
The nearest folder upward that holds a main.leash or a workspace.leash, or
else FILE's own folder.  FILE defaults to the current buffer's file."
  (let* ((file (or file buffer-file-name default-directory))
         (start (file-name-directory (expand-file-name file))))
    (or (locate-dominating-file
         start (lambda (dir)
                 (or (file-exists-p (expand-file-name "main.leash" dir))
                     (file-exists-p (expand-file-name "workspace.leash" dir)))))
        start)))

(defun leash-program (&optional file)
  "What `leash check' is given for FILE: the folder of its program.
The file alone when no folder above it holds a main.leash or a workspace.leash."
  (let* ((file (expand-file-name (or file buffer-file-name)))
         (found (locate-dominating-file
                 (file-name-directory file)
                 (lambda (dir)
                   (or (file-exists-p (expand-file-name "main.leash" dir))
                       (file-exists-p (expand-file-name "workspace.leash" dir)))))))
    (if found (directory-file-name (expand-file-name found)) file)))

(defun leash-project-find (dir)
  "A project for project.el: the Leash program DIR belongs to.
It comes after version control, so it only names the project of a program
that is not in a repository (Eglot then needs not ask for one)."
  (let ((root (locate-dominating-file
               dir (lambda (d)
                     (or (file-exists-p (expand-file-name "main.leash" d))
                         (file-exists-p (expand-file-name "workspace.leash" d)))))))
    (and root (cons 'transient (expand-file-name root)))))

;;;; Syntax

(defvar leash-mode-syntax-table
  (let ((table (make-syntax-table)))
    ;; `//' starts a comment that ends with the line.
    (modify-syntax-entry ?/ ". 12" table)
    (modify-syntax-entry ?\n ">" table)
    (modify-syntax-entry ?\" "\"" table)
    (modify-syntax-entry ?\\ "\\" table)
    (modify-syntax-entry ?_ "_" table)
    (modify-syntax-entry ?{ "(}" table)
    (modify-syntax-entry ?} "){" table)
    (modify-syntax-entry ?\[ "(]" table)
    (modify-syntax-entry ?\] ")[" table)
    (modify-syntax-entry ?\( "()" table)
    (modify-syntax-entry ?\) ")(" table)
    (dolist (c '(?+ ?- ?* ?% ?< ?> ?= ?! ?& ?| ?? ?: ?. ?,))
      (modify-syntax-entry c "." table))
    (modify-syntax-entry ?' "." table)
    table)
  "Syntax table of `leash-mode'.")

(defun leash--syntax-propertize (start end)
  "Mark the texts of several lines, opened and closed by three quotes.
Between START and END, the first quote of an opening `\"\"\"' and the
last of a closing one are string fences; the quotes beside them are
punctuation."
  (goto-char start)
  (while (re-search-forward "\"\"\"" end t)
    (let* ((at (match-beginning 0))
           (ppss (save-excursion (syntax-ppss at))))
      (cond
       ;; Inside a comment: nothing.
       ((nth 4 ppss))
       ;; Inside a text of several lines: this closes it.
       ((eq (nth 3 ppss) t)
        (put-text-property at (+ at 2) 'syntax-table (string-to-syntax "."))
        (put-text-property (+ at 2) (+ at 3) 'syntax-table (string-to-syntax "|")))
       ;; Inside an ordinary string: its closing quote, and maybe more.
       ((nth 3 ppss) (goto-char (1+ at)))
       (t
        (put-text-property at (1+ at) 'syntax-table (string-to-syntax "|"))
        (put-text-property (1+ at) (+ at 3) 'syntax-table (string-to-syntax ".")))))))

;;;; Colours

(defconst leash--name "\\(?:\\sw\\|\\s_\\)+"
  "A name.")

(defconst leash--declare-words
  '("workflow" "task" "fn" "rule" "tool" "test" "rubric" "lessons" "tenant" "eval")
  "Words that declare something run: a function name follows.")

(defconst leash--structure-words
  '("agent" "tools" "api" "handlers" "tls" "skill" "package" "workspace" "lock" "type" "enum" "trait"
    "signal")
  "Words that declare something of a kind: a type name follows.")

(defconst leash--keywords
  '(;; declarations without a name
    "impl" "team" "policy" "let" "use" "import" "public" "private"
    ;; control
    "if" "else" "match" "then" "otherwise" "when" "for" "in" "parallel"
    "and" "race" "or" "repeat" "up" "to" "until" "untold" "return" "yield" "await" "fail" "abort"
    "retry" "wait" "break" "continue" "hold" "undo" "try" "together" "listen" "stages" "go" "stop" "while" "connect" "connected"
    ;; modifiers
    "verified" "only" "once" "idempotent" "retries" "untrusted" "acts" "reads" "require" "total"
    "local" "within" "most" "per" "metric" "target" "shared" "held"
    ;; actions and clauses
    "run" "call" "start" "spawn" "ask" "expose" "ensure" "forbid" "disclose"
    "persona" "check" "judge" "learns" "reuse" "teaches" "told" "must" "should" "by"
    "emit" "post" "notify" "escalate" "backoff" "replacing" "fails" "schedule" "cron"
    "every" "zone" "shift" "choices" "overlap" "on" "before" "after" "around" "proceed" "gate" "approve"
    "approves" "limit" "log" "expect" "cancel" "given" "returns" "takes" "costs" "calls"
    "called" "as" "allow" "deny" "quorum" "starter" "queued" "asked" "edits" "who" "clock" "mask"
    "egress" "spotlight" "quarantined" "pii" "secret" "datamark" "delimit"
    "cascade" "trial" "webhook" "events" "send" "sample" "best" "picks" "trusted" "snapshot" "unsure" "with" "quota"
    "goal" "prompt" "mark" "hand" "refuse" "helped" "seen" "suspend" "priority" "due" "assign" "stage"
    "evidence" "comment" "received" "guards" "holds" "kept" "show" "shows" "tell" "recall" "remember" "forget"
    "release" "pass" "restart" "away" "anyway"
    "moderation" "injection_scan" "web_search" "sandbox" "delegates" "makes")
  "The other keywords.  Leash keywords are keywords by their place.")

(defconst leash--constants
  '("true" "false" "none" "auto" "done" "failed" "waiting" "refused" "reject"
    "anthropic" "openai" "http" "remote" "off" "low" "medium" "high" "xhigh"
    "max" "speech_to_text" "text_to_speech" "text_to_image")
  "Constants of the language.")

(defun leash--interpolation (limit)
  "Find the next `{value}' inside a string, before LIMIT."
  (let (found)
    (while (and (not found) (re-search-forward "{" limit t))
      (let ((start (match-beginning 0)))
        (when (and (nth 3 (save-excursion (syntax-ppss start)))
                   (not (eq (char-before start) ?\\)))
          (let ((depth 1) (pos (point)))
            (while (and (> depth 0) (< pos limit)
                        (not (memq (char-after pos) '(?\n))))
              (pcase (char-after pos)
                (?{ (setq depth (1+ depth)))
                (?} (setq depth (1- depth))))
              (setq pos (1+ pos)))
            (when (= depth 0)
              (set-match-data (list start pos))
              (goto-char pos)
              (setq found t))))))
    found))

(defconst leash-font-lock-keywords
  `(;; `workflow welcome', `task draft', `fn brief'
    (,(concat "\\_<" (regexp-opt leash--declare-words t) "\\s-+\\("
              leash--name "\\(?:::" leash--name "\\)*\\)")
     (1 font-lock-keyword-face)
     (2 font-lock-function-name-face))
    ;; `agent writer', `type Spike'
    (,(concat "\\_<" (regexp-opt leash--structure-words t) "\\s-+\\(" leash--name "\\)")
     (1 font-lock-keyword-face)
     (2 font-lock-type-face))
    ;; `let total'
    (,(concat "\\_<\\(let\\)\\s-+\\(" leash--name "\\)")
     (1 font-lock-keyword-face)
     (2 font-lock-variable-name-face))
    ;; `main(...)' at the margin
    ("^\\s-*\\(main\\)\\_>" 1 font-lock-function-name-face)
    (,(regexp-opt (append leash--declare-words leash--structure-words) 'symbols)
     . font-lock-keyword-face)
    (,(regexp-opt leash--keywords 'symbols) . font-lock-keyword-face)
    (,(regexp-opt leash--constants 'symbols) . font-lock-constant-face)
    ("\\_<\\(self\\|Self\\)\\_>" . font-lock-builtin-face)
    ("\\_<\\(say\\|huggingface\\)\\_>" . font-lock-builtin-face)
    ;; A name all in capitals is a setting from the environment.
    ("\\_<[A-Z][A-Z0-9_]\\{2,\\}\\_>" . font-lock-constant-face)
    ;; Types start with a capital.
    ("\\_<[[:upper:]]\\(?:\\sw\\|\\s_\\)*" . font-lock-type-face)
    ;; `name(': a call.
    (,(concat "\\(" leash--name "\\)(") 1 font-lock-function-name-face)
    ;; Durations (`30m'), amounts (`2.00'), numbers.
    ("\\_<[0-9]+\\(?:\\(?:\\.[0-9]+\\)?[eE][+-]?[0-9]+\\|\\.[0-9]+\\|[[:alpha:]]+\\(?:[0-9]+[[:alpha:]]+\\)*\\)?\\_>" . font-lock-constant-face)
    ;; `{value}' inside a string: code.
    (leash--interpolation 0 'leash-interpolation-face t))
  "What `leash-mode' colours.")

(defun leash--syntactic-face (state)
  "The face of the string or comment STATE is in: `///' is documentation."
  (cond
   ((nth 3 state) font-lock-string-face)
   ((save-excursion
      (goto-char (nth 8 state))
      (looking-at-p "///"))
    font-lock-doc-face)
   (t font-lock-comment-face)))

;;;; Indentation

(defun leash--code-line-end-p (regexp)
  "Whether the code of the line at point, comment aside, ends with REGEXP."
  (save-excursion
    (end-of-line)
    (let ((ppss (syntax-ppss)))
      (when (nth 4 ppss) (goto-char (nth 8 ppss))))
    (skip-chars-backward " \t")
    (looking-back regexp (line-beginning-position))))

(defun leash--previous-code-line ()
  "Move to the code line above: not blank, and not inside a string.
Return nil when there is none."
  (let (found)
    (while (and (not found) (zerop (forward-line -1)))
      (unless (or (looking-at-p "^\\s-*$")
                  (nth 3 (syntax-ppss (line-beginning-position))))
        (setq found t)))
    found))

(defun leash-calculate-indentation ()
  "The column the line at point is indented to, as `leash fmt' does it.
One level a bracket left open; a line that starts with closing brackets
goes back one level each; in a test's script, `calls', `returns' and
`then' stand one level under the step they continue, and the line after
one that ends on `returns' two.  Nil inside a string."
  (save-excursion
    (beginning-of-line)
    (let ((ppss (syntax-ppss)))
      (unless (nth 3 ppss)
        (let* ((depth (car ppss))
               (closers (save-excursion
                          (skip-chars-forward " \t")
                          (let ((n 0))
                            (while (memq (char-after) '(?\} ?\] ?\)))
                              (setq n (1+ n))
                              (forward-char))
                            n)))
               (extra (cond
                       ((looking-at-p "^\\s-*\\(?:calls\\|returns\\|fails\\|then\\)\\_>") 1)
                       ((and (leash--previous-code-line)
                             (leash--code-line-end-p "returns"))
                        2)
                       (t 0))))
          (* leash-indent-offset (+ (max 0 (- depth closers)) extra)))))))

(defun leash-indent-line ()
  "Indent the line at point as `leash fmt' does."
  (interactive)
  (let ((column (leash-calculate-indentation)))
    (when column
      (if (<= (current-column) (current-indentation))
          (indent-line-to column)
        (save-excursion (indent-line-to column))))))

;;;; Imenu

(defconst leash-imenu-generic-expression
  `(("Tests" "^\\s-*test\\s-+\"\\([^\"\n]+\\)\"" 1)
    ("Tasks" ,(concat "\\_<task\\s-+\\(" leash--name "\\)\\s-*\\(?:(\\|->\\|{\\)") 1)
    ("Types" ,(concat "^\\s-*\\(?:public\\s-+\\)?\\(?:type\\|enum\\|trait\\|signal\\)\\s-+\\("
                      leash--name "\\)")
     1)
    ("Functions" ,(concat "^\\s-*\\(?:public\\s-+\\)?\\(?:fn\\|rule\\)\\s-+\\(" leash--name "\\)") 1)
    ("Tools" ,(concat "^\\s-*\\(?:tools\\|api\\|handlers\\|skill\\)\\s-+\\(" leash--name "\\)") 1)
    ("Agents" ,(concat "^\\s-*agent\\s-+\\(" leash--name "\\)") 1)
    ("Workflows" ,(concat "^\\s-*\\(?:public\\s-+\\)?workflow\\s-+\\("
                          leash--name "\\(?:::" leash--name "\\)*\\)")
     1))
  "What Imenu lists in a Leash file.")

;;;; Commands

(defun leash--compilation-command (word)
  "The command line of `leash WORD' on the current buffer's program."
  (format "%s %s %s"
          (shell-quote-argument (leash--command))
          word
          (shell-quote-argument (leash-program))))

(defun leash-check ()
  "Check the program of the current buffer, with `compile'.
Runs `leash check' (or what `leash-check-command' says); \\[next-error]
goes from one error to the next."
  (interactive)
  (unless buffer-file-name
    (user-error "This buffer has no file"))
  (let ((default-directory (leash-root)))
    (compile (leash--compilation-command leash-check-command))))

(defun leash-test ()
  "Run `leash test' on the program of the current buffer, with `compile'."
  (interactive)
  (unless buffer-file-name
    (user-error "This buffer has no file"))
  (let ((default-directory (leash-root)))
    (compile (leash--compilation-command "test"))))

(defun leash-format-buffer ()
  "Lay the buffer out as `leash fmt' does.
The buffer goes through `leash fmt -'.  A buffer that cannot be read is
left as it is, with the reason."
  (interactive)
  (let ((command (leash--command))
        (out (generate-new-buffer " *leash fmt*"))
        (err (make-temp-file "leash-fmt")))
    (unwind-protect
        (let ((coding-system-for-write 'utf-8-unix)
              (coding-system-for-read 'utf-8-unix))
          (if (zerop (call-process-region (point-min) (point-max) command
                                          nil (list out err) nil "fmt" "-"))
              (unless (zerop (compare-buffer-substrings nil nil nil out nil nil))
                (replace-buffer-contents out))
            (message "leash fmt: %s"
                     (string-trim (with-temp-buffer
                                    (insert-file-contents err)
                                    (buffer-string))))))
      (kill-buffer out)
      (delete-file err))))

(defun leash--format-before-save ()
  "Format the buffer before it is saved, if `leash-format-on-save' is non-nil."
  (when leash-format-on-save
    (leash-format-buffer)))

;;;; Compilation

(defconst leash-compilation-error-regexp-alist-alist
  '(;; leash analyze:
    ;;   error[types]: a Text has no `.wrds' (did you mean `words'?)
    ;;     --> /path/main.leash:24:16
    (leash-analyze
     "^\\(?:error\\|\\(warning\\)\\|\\(hint\\)\\)\\[[^]\n]*\\]: [^\n]*\n *--> \\([^\n]+?\\):\\([0-9]+\\):\\([0-9]+\\)$"
     3 4 5 (1 . 2))
    ;; leash check (`path:LINE: message' too, as earlier versions say it):
    ;;   /path/main.leash:24:16: a Text has no `.wrds' (did you mean `words'?)
    (leash-check
     "^\\([^ \t\n:][^\n:]*\\.leash\\):\\([0-9]+\\):\\(?:\\([0-9]+\\):\\)? "
     1 2 3 2))
  "How `compile' reads what `leash check' and `leash analyze' say.")

(dolist (entry leash-compilation-error-regexp-alist-alist)
  (setf (alist-get (car entry) compilation-error-regexp-alist-alist) (cdr entry))
  (add-to-list 'compilation-error-regexp-alist (car entry)))

;;;; The mode

(defvar leash-mode-map
  (let ((map (make-sparse-keymap)))
    (define-key map (kbd "C-c C-c") #'leash-check)
    (define-key map (kbd "C-c C-t") #'leash-test)
    (define-key map (kbd "C-c C-f") #'leash-format-buffer)
    map)
  "Keymap of `leash-mode'.")

;;;###autoload
(define-derived-mode leash-mode prog-mode "Leash"
  "Major mode for Leash, the workflow language for agents.

\\{leash-mode-map}"
  :syntax-table leash-mode-syntax-table
  :group 'leash
  (setq-local comment-start "// ")
  (setq-local comment-end "")
  (setq-local comment-start-skip "//+\\s-*")
  (setq-local comment-use-syntax t)
  (setq-local syntax-propertize-function #'leash--syntax-propertize)
  (setq-local font-lock-defaults
              '(leash-font-lock-keywords
                nil nil nil nil
                (font-lock-syntactic-face-function . leash--syntactic-face)))
  (setq-local indent-line-function #'leash-indent-line)
  (setq-local indent-tabs-mode nil)
  (setq-local tab-width 8)
  (setq-local electric-indent-chars (append '(?\} ?\] ?\)) electric-indent-chars))
  (setq-local imenu-generic-expression leash-imenu-generic-expression)
  (setq-local imenu-case-fold-search nil)
  (setq-local beginning-of-defun-function nil)
  (setq-local defun-prompt-regexp nil)
  (add-hook 'before-save-hook #'leash--format-before-save nil t))

;;;###autoload
(add-to-list 'auto-mode-alist '("\\.leash\\'" . leash-mode))

;;;; Language servers

;;;###autoload
(with-eval-after-load 'eglot
  (defvar eglot-server-programs)
  (add-to-list 'eglot-server-programs
               '(leash-mode . leash-eglot-contact)))

;;;###autoload
(defun leash-eglot-contact (&optional _interactive _project)
  "How Eglot starts the analyzer: `leash lsp'."
  (list (or (leash--find-command) "leash") "lsp"))

;;;###autoload
(with-eval-after-load 'project
  (add-hook 'project-find-functions #'leash-project-find 50))

(provide 'leash-mode)

;;; leash-mode.el ends here
