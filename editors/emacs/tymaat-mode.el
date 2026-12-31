;;; tymaat-mode.el --- Major mode for the .ty files of tymaat -*- lexical-binding: t; -*-

;; URL: https://github.com/x71c9/tymaat
;; Version: 0.1.0
;; Package-Requires: ((emacs "29.1"))
;; Keywords: languages
;; SPDX-License-Identifier: MIT

;;; Commentary:

;; Major mode for the .ty files of a tymaat specification.  Colors of
;; titles, references and parts; with eglot, the language server
;; `tym lsp': go to definition of [[...]] (M-.), hover, references (M-?),
;; outline (imenu), completion after [[ and the errors of `tym check'.
;; tym setup copies this file and loads it from the init file.

;;; Code:

(defgroup tymaat nil
  "The .ty files of tymaat."
  :group 'languages
  :prefix "tymaat-")

(defcustom tymaat-program "tym"
  "Program that runs the language server with the argument lsp."
  :type 'string)

(defvar tymaat-mode-font-lock-keywords
  `(("^;.*$" 0 font-lock-comment-face t)
    ("^---\\(?:[ \t].*\\)?$" . font-lock-keyword-face)
    ("^\\[[[:alnum:]._-]+\\][ \t]*$" . font-lock-function-name-face)
    ("\\[\\[[[:alnum:]._-]+\\]\\]" . font-lock-function-name-face)
    ("^[ \t]*\\([*+-]\\|[0-9]+[.)]\\)[ \t]" 1 font-lock-builtin-face)
    ("`[^`\n]+`" . font-lock-string-face)
    ("\\_<[A-Z][A-Z0-9_]+\\_>" . font-lock-constant-face)
    ("\\_<[0-9]+\\(?:[.,][0-9]+\\)?\\_>" . font-lock-constant-face))
  "Colors of the .ty files, used when no language server runs.")

;;;###autoload
(define-derived-mode tymaat-mode text-mode "tymaat"
  "Major mode for the .ty files of a tymaat specification."
  (setq-local font-lock-defaults '(tymaat-mode-font-lock-keywords))
  (setq-local comment-start "; ")
  (setq-local comment-start-skip "^;+[ \t]*")
  (setq-local imenu-generic-expression
              '((nil "^\\[\\([[:alnum:]._-]+\\)\\][ \t]*$" 1))))

;;;###autoload
(add-to-list 'auto-mode-alist '("\\.ty\\'" . tymaat-mode))

(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               `(tymaat-mode . (,tymaat-program "lsp"))))

(when (fboundp 'eglot-ensure)
  (add-hook 'tymaat-mode-hook #'eglot-ensure))

(provide 'tymaat-mode)

;;; tymaat-mode.el ends here
