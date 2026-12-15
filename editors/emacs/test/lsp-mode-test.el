;;; lsp-mode-test.el --- The analyzer through lsp-mode  -*- lexical-binding: t; no-byte-compile: t; -*-

;;; Commentary:

;; Run by run.sh, with lsp-mode and what it needs on the load path, and
;; $LEASH_TEST_DIR a copy of the fixtures.  The client is registered as
;; README.md shows it.

;;; Code:

(require 'ert)
(require 'leash-mode)

(setq lsp-session-file (expand-file-name "lsp-session" (getenv "LEASH_TEST_DIR"))
      lsp-auto-guess-root t
      lsp-keep-workspace-alive nil
      lsp-enable-snippet nil
      lsp-headerline-breadcrumb-enable nil
      lsp-modeline-code-actions-enable nil
      lsp-modeline-diagnostics-enable nil
      lsp-diagnostics-provider :flymake
      lsp-log-io nil
      lsp-warn-no-matched-clients t)

(require 'lsp-mode)
;; Loaded by lsp-mode's autoloads when it is installed as a package; here
;; it comes from a clone.
(dolist (feature '(lsp-lens lsp-modeline lsp-headerline lsp-completion lsp-diagnostics lsp-icons))
  (require feature nil t))

;; As README.md shows it.
(with-eval-after-load 'lsp-mode
  (add-to-list 'lsp-language-id-configuration '(leash-mode . "leash"))
  (lsp-register-client
   (make-lsp-client :new-connection (lsp-stdio-connection '("leash" "lsp"))
                    :activation-fn (lsp-activate-on "leash")
                    :server-id 'leash)))

(defun leash-test-wait (pred &optional seconds)
  "Wait until PRED is true, for SECONDS at most (10).  Return its value."
  (let ((end (+ (float-time) (or seconds 10)))
        value)
    (while (and (not (setq value (funcall pred))) (< (float-time) end))
      (accept-process-output nil 0.05))
    value))

(ert-deftest leash-lsp-mode ()
  (let* ((file (expand-file-name "error/main.leash" (getenv "LEASH_TEST_DIR")))
         (buf (find-file-noselect file t)))
    (unwind-protect
        (with-current-buffer buf
          (should (eq major-mode 'leash-mode))
          (lsp)
          (should (leash-test-wait (lambda () (and (bound-and-true-p lsp-mode) (lsp-workspaces)))))
          (should (equal (lsp--workspace-root (car (lsp-workspaces)))
                         (directory-file-name (file-name-directory file))))
          ;; The diagnostics lsp-mode holds for the file.
          (should (leash-test-wait
                   (lambda () (gethash file (lsp-diagnostics t)))))
          (let ((d (car (gethash file (lsp-diagnostics t)))))
            (should (equal (lsp:diagnostic-message d)
                           "a Text has no `.wrds` (did you mean `words`?)"))
            (should (equal (lsp:position-line (lsp:range-start (lsp:diagnostic-range d))) 23))
            (should (equal (lsp:position-character (lsp:range-start (lsp:diagnostic-range d))) 15)))
          ;; Hover.
          (goto-char (point-min))
          (forward-line 34)
          (search-forward "welcome")
          (backward-char 2)
          (let ((hover (lsp-request "textDocument/hover" (lsp--text-document-position-params))))
            (should (string-match-p "workflow welcome(name: Text, company: Text) -> Text"
                                    (lsp:markup-content-value (lsp:hover-contents hover)))))
          ;; Formatting.
          (goto-char (point-min))
          (forward-line 30)
          (delete-horizontal-space)
          (lsp-format-buffer)
          (should (equal (buffer-substring (line-beginning-position) (line-end-position))
                         "  return note"))
          (set-buffer-modified-p nil))
      (with-current-buffer buf
        (set-buffer-modified-p nil)
        (ignore-errors (lsp-workspace-shutdown (car (lsp-workspaces)))))
      (kill-buffer buf))))

(provide 'lsp-mode-test)

;;; lsp-mode-test.el ends here
