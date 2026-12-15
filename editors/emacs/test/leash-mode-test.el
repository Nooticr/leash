;;; leash-mode-test.el --- Tests of leash-mode, in a real Emacs  -*- lexical-binding: t; no-byte-compile: t; -*-

;;; Commentary:

;; Run by run.sh:
;;   emacs -Q --batch -L editors/emacs -l leash-mode-test.el -f ert-run-tests-batch-and-exit
;; with $LEASH_TEST_DIR a copy of the fixtures, and `leash' on the PATH.

;;; Code:

(require 'ert)
(require 'cl-lib)
(require 'leash-mode)

(defvar leash-test-dir (file-name-as-directory (getenv "LEASH_TEST_DIR")))

(defun leash-test-file (name)
  "The fixture NAME."
  (expand-file-name name leash-test-dir))

(defmacro leash-test-visiting (name &rest body)
  "Visit the fixture NAME, run BODY, and kill the buffer."
  (declare (indent 1))
  `(let ((buf (find-file-noselect (leash-test-file ,name) t)))
     (unwind-protect
         (with-current-buffer buf ,@body)
       (with-current-buffer buf (set-buffer-modified-p nil))
       (kill-buffer buf))))

(defun leash-test-wait (pred &optional seconds)
  "Wait until PRED is true, for SECONDS at most (10).  Return its value."
  (let ((end (+ (float-time) (or seconds 10)))
        value)
    (while (and (not (setq value (funcall pred))) (< (float-time) end))
      (accept-process-output nil 0.05))
    value))

(defun leash-test-goto (line needle &optional nth)
  "Move to the NTH (1) NEEDLE on LINE."
  (goto-char (point-min))
  (forward-line (1- line))
  (let ((bound (line-end-position)))
    (dotimes (_ (or nth 1))
      (unless (search-forward needle bound t)
        (error "No %s on line %d" needle line)))
    (goto-char (match-beginning 0))))

(defun leash-test-faces (line needle &optional nth)
  "The faces at the start of the NTH NEEDLE on LINE, as a list."
  (save-excursion
    (leash-test-goto line needle nth)
    (let ((face (get-text-property (point) 'face)))
      (if (listp face) face (list face)))))

;;;; Mode, options, colours

(ert-deftest leash-mode-activates ()
  (leash-test-visiting "syntax/sample.leash"
    (should (eq major-mode 'leash-mode))
    (should (equal comment-start "// "))
    (should (eq indent-line-function #'leash-indent-line))
    (should-not indent-tabs-mode)))

(ert-deftest leash-mode-comments ()
  (with-temp-buffer
    (leash-mode)
    (insert "let x = 1")
    (comment-region (point-min) (point-max))
    (should (equal (buffer-string) "// let x = 1"))))

(ert-deftest leash-mode-faces ()
  (leash-test-visiting "syntax/sample.leash"
    (font-lock-ensure)
    (cl-flet ((is (line needle face &optional nth)
                ;; The place and the faces found are in the report of a failure.
                (let ((faces (leash-test-faces line needle nth)))
                  (should (equal (list line needle face (and (memq face faces) t) faces)
                                 (list line needle face t faces)))))
              (isnt (line needle face)
                (let ((faces (leash-test-faces line needle)))
                  (should (equal (list line needle face (and (memq face faces) t) faces)
                                 (list line needle face nil faces))))))
      (is 1 "///" 'font-lock-doc-face)
      (is 2 "agent" 'font-lock-keyword-face)
      (is 2 "writer" 'font-lock-type-face)
      (is 3 "anthropic" 'font-lock-constant-face)
      (is 4 "ANTHROPIC_API_KEY" 'font-lock-constant-face)
      (is 7 "type" 'font-lock-keyword-face)
      (is 7 "Spike" 'font-lock-type-face)
      (is 7 "Text" 'font-lock-type-face)
      (is 9 "policy" 'font-lock-keyword-face)
      (is 10 "most" 'font-lock-keyword-face)
      (is 10 "2.00" 'font-lock-constant-face)
      (is 13 "workflow" 'font-lock-keyword-face)
      (is 13 "watch" 'font-lock-function-name-face)
      (is 13 "\"today\"" 'font-lock-string-face)
      (is 15 "fail" 'font-lock-keyword-face)
      (is 15 "then" 'font-lock-keyword-face)
      (is 16 "let" 'font-lock-keyword-face)
      (is 16 "total" 'font-lock-variable-name-face)
      (is 17 "30m" 'font-lock-constant-face)
      (is 18 "emit" 'font-lock-keyword-face)
      (is 18 "spike" 'font-lock-function-name-face)
      (is 19 "say" 'font-lock-builtin-face)
      (is 19 "\"seen" 'font-lock-string-face)
      (is 19 "{count" 'leash-interpolation-face)
      (is 19 "??" 'leash-interpolation-face)
      (is 19 " and" 'font-lock-string-face)
      (isnt 19 " and" 'leash-interpolation-face)
      (is 19 "\\{" 'font-lock-string-face)
      (isnt 19 "not this" 'leash-interpolation-face)
      (is 19 "not this" 'font-lock-string-face)
      (is 20 "\"\"\"" 'font-lock-string-face)
      (is 21 "{day}" 'leash-interpolation-face)
      (is 21 "and more" 'font-lock-string-face)
      (is 22 "\"\"\"" 'font-lock-string-face)
      ;; The text of several lines is closed: what follows is code.
      (is 23 "return" 'font-lock-keyword-face)
      (is 23 "{day}" 'leash-interpolation-face)
      (is 23 "sign-ups" 'font-lock-string-face)
      (is 23 "a note" 'font-lock-comment-face))))

;;;; Indentation

(defun leash-test-flatten ()
  "Take every line to the margin, but for those inside a string."
  (goto-char (point-min))
  (while (not (eobp))
    (unless (nth 3 (syntax-ppss (line-beginning-position)))
      (delete-horizontal-space))
    (forward-line 1)))

(ert-deftest leash-mode-indentation ()
  (dolist (name '("indent/welcome.leash" "indent/report.leash" "indent/skills.leash"))
    (leash-test-visiting name
      (let ((want (buffer-string)))
        (leash-test-flatten)
        (should-not (equal (buffer-string) want))
        (indent-region (point-min) (point-max))
        (should (equal (list name (buffer-string)) (list name want)))))))

(ert-deftest leash-mode-indentation-typed ()
  (with-temp-buffer
    (leash-mode)
    (insert "workflow main() -> Text {")
    (newline-and-indent)
    (insert "return \"hi\"")
    (newline-and-indent)
    (insert "}")
    (indent-according-to-mode)
    (should (equal (buffer-string) "workflow main() -> Text {\n  return \"hi\"\n}"))))

;;;; Imenu

(ert-deftest leash-mode-imenu ()
  (leash-test-visiting "error/main.leash"
    (let* ((index (imenu--make-index-alist t))
           (names (lambda (group) (mapcar #'car (cdr (assoc group index))))))
      (should (equal (funcall names "Agents") '("writer")))
      (should (equal (funcall names "Workflows") '("welcome")))
      (should (equal (funcall names "Tasks") '("draft")))
      (should (equal (funcall names "Tests")
                     '("a note that is too long is refused, then accepted"))))))

;;;; compile

(defun leash-test-compile (file)
  "Check the program of FILE with `leash-check'; the errors, as (FILE LINE COLUMN)."
  (let ((buf (find-file-noselect (leash-test-file file) t))
        (compilation-buffer-name-function (lambda (_) "*leash-test-compilation*"))
        errors)
    (unwind-protect
        (with-current-buffer buf
          (leash-check)
          (let ((comp (get-buffer "*leash-test-compilation*")))
            (leash-test-wait (lambda () (not (get-buffer-process comp))))
            (with-current-buffer comp
              (font-lock-ensure)
              (compilation--ensure-parse (point-max))
              (goto-char (point-min))
              (condition-case nil
                  (while t
                    (compilation-next-error 1)
                    (let* ((msg (compilation-next-error 0))
                           (loc (compilation--message->loc msg)))
                      (push (list (caar (compilation--loc->file-struct loc))
                                  (compilation--loc->line loc)
                                  (compilation--loc->col loc)
                                  (compilation--message->type msg))
                            errors)))
                (error nil)))))
      (kill-buffer buf))
    (nreverse errors)))

(ert-deftest leash-mode-compile-check ()
  (let ((errors (leash-test-compile "error/main.leash")))
    (should (equal (length errors) 1))
    (should (equal (expand-file-name (nth 0 (car errors))) (leash-test-file "error/main.leash")))
    ;; `leash check' names the place of the error itself.
    (should (equal (nth 1 (car errors)) 24))
    (should (equal (nth 2 (car errors)) 16))
    (should (equal (nth 3 (car errors)) 2))))

(ert-deftest leash-mode-compile-several ()
  ;; Six errors, of two passes; `compilation-next-error' steps over the
  ;; second of the two on line 10, which has the same place.
  (let ((errors (leash-test-compile "syntax/sample.leash")))
    (should (equal (mapcar #'cadr errors) '(2 10 15 18 19)))
    (should (equal (mapcar #'caddr errors) '(7 3 3 20 20)))
    (with-current-buffer "*leash-test-compilation*"
      (should (equal (how-many "^.*sample\\.leash:[0-9]+:[0-9]+: " (point-min) (point-max)) 6)))))

(ert-deftest leash-mode-compile-line-only ()
  ;; `path:LINE: message', as earlier versions of `leash check' say it.
  (with-temp-buffer
    (insert "/tmp/x/main.leash:21: a Text has no `.wrds'\n")
    (compilation-mode)
    (compilation--ensure-parse (point-max))
    (goto-char (point-min))
    (let* ((msg (compilation-next-error 0))
           (loc (compilation--message->loc msg)))
      (should (equal (compilation--loc->line loc) 21)))))

(ert-deftest leash-mode-compile-analyze ()
  (let* ((leash-check-command "analyze")
         (errors (leash-test-compile "error/main.leash")))
    (should (equal (length errors) 1))
    (should (equal (expand-file-name (nth 0 (car errors))) (leash-test-file "error/main.leash")))
    (should (equal (nth 1 (car errors)) 24))
    (should (equal (nth 2 (car errors)) 16))
    (should (equal (nth 3 (car errors)) 2))))

(ert-deftest leash-mode-next-error-visits ()
  (let ((errors (leash-test-compile "error/main.leash")))
    (should errors)
    (with-current-buffer "*leash-test-compilation*"
      (goto-char (point-min)))
    (let ((next-error-last-buffer (get-buffer "*leash-test-compilation*")))
      (next-error 1 t)
      (let* ((visited (find-buffer-visiting (leash-test-file "error/main.leash")))
             (window (and visited (get-buffer-window visited))))
        (should window)
        (with-selected-window window
          (should (equal (line-number-at-pos) 24))
          (should (equal (current-column) 15)))
        (kill-buffer visited)))))

;;;; leash fmt

(ert-deftest leash-mode-format-buffer ()
  (leash-test-visiting "indent/welcome.leash"
    (let ((want (buffer-string)))
      (leash-test-flatten)
      (goto-char (point-min))
      (insert "\n\n")
      (leash-format-buffer)
      (should (equal (buffer-string) want)))))

(ert-deftest leash-mode-format-broken-buffer ()
  ;; A buffer `leash fmt -' cannot read is left as it is.
  (with-temp-buffer
    (leash-mode)
    (insert "workflow main() -> Text {\nsay \"open\n")
    (let ((before (buffer-string)))
      (leash-format-buffer)
      (should (equal (buffer-string) before)))))

;;;; Eglot

(ert-deftest leash-mode-eglot ()
  (require 'eglot)
  (should (assoc 'leash-mode eglot-server-programs))
  (let ((buf (find-file-noselect (leash-test-file "error/main.leash") t)))
    (unwind-protect
        (with-current-buffer buf
          (should (equal (project-root (project-current))
                         (file-name-as-directory (leash-test-file "error"))))
          (apply #'eglot (eglot--guess-contact))
          (should (leash-test-wait (lambda () (eglot-current-server))))
          ;; Diagnostics, through Flymake. Flymake waits for the buffer to
          ;; be shown, or for a command to end: neither comes in batch.
          (should flymake-mode)
          (should (leash-test-wait (lambda () (flymake-start) (flymake-diagnostics))))
          (let ((d (car (flymake-diagnostics))))
            (should (equal (flymake-diagnostic-text d)
                           "leash [types]: a Text has no `.wrds` (did you mean `words`?)"))
            (should (eq (flymake-diagnostic-type d) 'eglot-error))
            (save-excursion
              (goto-char (flymake-diagnostic-beg d))
              (should (equal (list (line-number-at-pos) (current-column)) '(24 15)))))
          ;; Go to definition.
          (leash-test-goto 35 "welcome")
          (call-interactively #'xref-find-definitions)
          (should (equal (list (line-number-at-pos) (current-column)) '(14 9)))
          ;; Completion after `note.'.
          (leash-test-goto 30 "exists")
          (let* ((capf (eglot-completion-at-point))
                 (all (and capf (all-completions "" (nth 2 capf)))))
            (should (member "words" all)))
          ;; The quick fix of a "did you mean".
          (leash-test-goto 24 "wrds")
          (eglot-code-action-quickfix (point))
          (should (equal (buffer-substring (line-beginning-position) (line-end-position))
                         "    ensure note.words >= 8       else \"two sentences, not a name\""))
          ;; Eglot tells the server of a change when Emacs is idle, which it
          ;; never is in batch: it is told here.
          (eglot--signal-textDocument/didChange)
          (should (leash-test-wait (lambda () (flymake-start) (null (flymake-diagnostics)))))
          ;; Formatting.
          (leash-test-goto 31 "return")
          (delete-horizontal-space)
          (eglot-format-buffer)
          (should (equal (buffer-substring (line-beginning-position 1) (line-end-position 1))
                         "  return note"))
          ;; Rename (the server first told of the formatting, as an idle
          ;; moment would).
          (eglot--signal-textDocument/didChange)
          (leash-test-goto 21 "note")
          (eglot-rename "message")
          (goto-char (point-min))
          (forward-line 30)
          (should (equal (buffer-substring (line-beginning-position) (line-end-position))
                         "  return message"))
          (set-buffer-modified-p nil))
      (when (with-current-buffer buf (eglot-current-server))
        (with-current-buffer buf
          (eglot-shutdown (eglot-current-server))))
      (with-current-buffer buf (set-buffer-modified-p nil))
      (kill-buffer buf))))

(provide 'leash-mode-test)

;;; leash-mode-test.el ends here
