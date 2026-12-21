.PHONY: check
check:
	nix fmt -- --ci
	cargo clippy --locked --all-targets -- -D warnings
	lake -d lean build --wfail
	leankeel --output text source check-source --config leankeel.toml --paths lean/LeanRustGen/Embed lean/Cljsound
	git diff --exit-code -- .leanfran lean
	@test -z "$$(git ls-files --others --exclude-standard -- .leanfran lean)"
	cargo test --locked
	cargo test --locked --test parity -- --ignored

.PHONY: audit
audit:
	lake -d audit build --wfail

.PHONY: check-oracle
CLOJURE_ORACLE ?= clojure -Srepro -M:oracle

check-oracle:
	@set -eu; tmp=$$(mktemp -d); trap 'rm -rf "$$tmp"' EXIT; \
	  lake -d lean env lean --run "$(CURDIR)/tests/Oracle.lean" > "$$tmp/model"; \
	  $(CLOJURE_ORACLE) > "$$tmp/jvm"; \
	  diff -u "$$tmp/model" "$$tmp/jvm"; \
	  echo "Clojure 1.12.8 and Lean agree on $$(wc -l < "$$tmp/model") cases"
