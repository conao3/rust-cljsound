.PHONY: check
check:
	nix fmt -- --ci
	cargo clippy --locked --all-targets -- -D warnings
	lake -d lean build --wfail
	cargo metadata --locked --format-version 1 | jq -e --arg version "$$(leanfran --version | awk '{ print $$2 }')" \
	  '[.packages[] | select(.name | startswith("leanfran")) | .version] | unique == [$$version]'
	leanfran --lang rust sync
	leankeel --output text source check-source --config leankeel.toml --paths .leanfran/rust/workspace/LeanRustGen/Embed lean/Cljsound
	git diff --exit-code -- .leanfran leanfran.manifest.json lean
	@test -z "$$(git ls-files --others --exclude-standard -- .leanfran leanfran.manifest.json lean)"
	cargo test --locked
	cargo test --locked --test parity -- --ignored

.PHONY: audit
audit:
	leanfran --lang rust sync
	lake -d audit build --wfail

.PHONY: check-oracle
CLOJURE_ORACLE ?= clojure -Srepro -M:oracle

check-oracle:
	@set -eu; tmp=$$(mktemp -d); trap 'rm -rf "$$tmp"' EXIT; \
	  lake -d lean env lean --run "$(CURDIR)/tests/Oracle.lean" > "$$tmp/model"; \
	  $(CLOJURE_ORACLE) > "$$tmp/jvm"; \
	  diff -u "$$tmp/model" "$$tmp/jvm"; \
	  echo "Clojure 1.12.8 and Lean agree on $$(wc -l < "$$tmp/model") cases"

.PHONY: check-clantic-oracle
check-clantic-oracle:
	cargo build --locked --bin cljsound
	clojure -Srepro -M:clantic-oracle "$${CARGO_TARGET_DIR:-target}/debug/cljsound"
