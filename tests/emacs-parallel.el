;;; emacs-parallel.el --- Batch smoke test -*- lexical-binding: t -*-

(require 'clojure-mode)
(require 'lsp-mode-autoloads)
(require 'lsp-mode)
(require 'lsp-clojure)

(setq lsp-auto-guess-root t
      lsp-keep-workspace-alive nil
      lsp-lens-enable nil
      lsp-enable-file-watchers nil
      lsp-enable-snippet nil
      lsp-enable-on-type-formatting nil
      lsp-log-io t
      lsp-session-file (make-temp-file "cljsound-lsp-session-"))
(delete-file lsp-session-file)

(lsp-register-client
 (make-lsp-client
  :new-connection (lsp-stdio-connection
                   (list (or (getenv "CLJSOUND") "cljsound") "server" "run-server"))
  :activation-fn (lsp-activate-on "clojure")
  :add-on? t
  :server-id 'cljsound))

(let* ((fixture (make-temp-file "cljsound-parallel-" t))
       (file (expand-file-name "smoke.clj" fixture))
       (wrong "(ns smoke)\n(let [m {:n \"s\"}] (inc (get m :n)))\n")
       (right "(ns smoke)\n(let [m {:n 7}] (inc (get m :n)))\n"))
  (unwind-protect
      (progn
        (with-temp-file (expand-file-name "deps.edn" fixture) (insert "{}"))
        (with-temp-file file (insert wrong))
        (with-current-buffer (find-file-noselect file)
          (lsp)
          (let ((deadline (+ 20 (float-time))))
            (while (and (< (float-time) deadline)
                        (not (= 2 (seq-count
                                   (lambda (w) (eq 'initialized (lsp--workspace-status w)))
                                   (lsp-workspaces)))))
              (accept-process-output nil 0.1)))
          (let ((ids (mapcar (lambda (w) (lsp--client-server-id (lsp--workspace-client w)))
                             (lsp-workspaces))))
            (unless (and (memq 'cljsound ids) (memq 'clojure-lsp ids))
              (error "Expected both workspaces; got %s" ids)))
          (goto-char (point-min))
          (search-forward "(get")
          (backward-char 4)
          (let* ((params (lsp--text-document-position-params))
                 (clients (lsp-workspaces)))
            (dolist (workspace clients)
              (let ((lsp--cur-workspace workspace))
                (unless (eq 'initialized (lsp--workspace-status workspace))
                  (error "Workspace did not initialize"))
                (let ((hover (lsp-request "textDocument/hover" params))
                      (id (lsp--client-server-id (lsp--workspace-client workspace))))
                  (message "%s hover: %s" id hover)
                  (unless hover
                    (error "%s did not return hover" id))))))
          (erase-buffer)
          (insert right)
          (save-buffer)
          (set-buffer-modified-p nil)
          (kill-buffer)
          (message "clojure-lsp and cljsound started in parallel")))
    (delete-directory fixture t)))
