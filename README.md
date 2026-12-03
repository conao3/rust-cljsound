# cljsound

A Clojure type checker with diagnostics and hover over LSP. **cljsound**
combines **Clojure** and **soundness**: the Lean proof rules out modeled type
errors for expressions that the checker accepts.

## Usage

```sh
cljsound check check-file --path example.clj --mode standalone --output json
cljsound server run-server --mode parallel
```

The default mode is `parallel`. Use it with `clojure-lsp` to focus on
diagnostics based on map lookup, branches, and local bindings. Use
`standalone` to include direct errors such as `(inc "s")`. An LSP client can
override the command-line mode with `initializationOptions.mode`.

`(let [m {:n 7}] (inc (get m :n)))` is accepted. If the map stores `nil`
at `:n`, a default does not replace that value, so `inc` reports a definite
type error. If a branch can yield a Long or a string, `inc` reports a possible
type error. Unresolved code is unchecked. Definite errors produce exit status
1 in the CLI; possible errors are warnings.

### Opt-in Malli input contracts

Place a `; cljsound-input` comment on the line before a single-arity
`defn` or `defn-` with plain named parameters:

```clojure
; cljsound-input [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] :any]
(defn position->row-col [position]
  [(inc (:line position)) (inc (:character position))])
```

cljsound reads this Malli schema as data. It checks the body assuming that
calls meet the input contract, and labels the resulting hovers and diagnostics.
It does not check callers, run Malli, or check return types. The supported
subset is a fixed `[:cat …]` input list with a `:any` result,
`:int` (signed fixed-width integers in this model), `:boolean`, `:string`,
`:keyword`, and closed maps of required keyword fields. Other schemas are
ignored; cljsound does not treat an open map as proof of an absent key.

### Emacs

To register cljsound as an add-on in Emacs with `lsp-mode`:

```elisp
(with-eval-after-load 'lsp-mode
  (lsp-register-client
   (make-lsp-client
    :new-connection (lsp-stdio-connection '("cljsound" "server" "run-server"))
    :activation-fn (lsp-activate-on "clojure")
    :add-on? t
    :server-id 'cljsound)))
```

## Proof scope

The proof models JVM Clojure 1.12.7 literals, local variables,
closed keyword maps with required and absent keys, local `let`, `if`, `some?`,
two- and three-argument `get`, keyword lookup, vectors and sequences,
`first`, `rest`, `next`, `count`, `assoc` on keyword maps, `conj` on
vectors and sequences, and integer `inc`, `+`, `-`, `*` and numeric comparisons.
Unary `+` and `*` also preserve `nil`. For a comparison chain, the checker
does not report errors in later pairs that may be skipped.
The model represents `count` results as `Int64` without modeling JVM boxing.
The resolver lowers `when-let`, `if-let`, `if-some` and `cond` into this core.
For that fragment,
an accepted expression whose free variables match their declared types
terminates without a modeled type error and preserves its inferred type if it
returns a value. Value-dependent
runtime errors such as Long overflow are distinct from type errors.

The proof does not cover the full reader, computed metadata, general calls and
closures, arbitrary macroexpansion, loop results, or forms whose names or
inputs cannot be resolved. Collection forms outside the modeled cases and
non-integer numeric types remain unchecked.

## Trusted computing base

The Lean theorem is about the formal model, not arbitrary Clojure source.
The end-to-end claim also relies on:

- The Lean 4 kernel and the stated semantics and typing definitions. Agreement
  with JVM Clojure is an assumption checked by differential tests, not a theorem
  about the JVM.
- Tree-sitter and `tree-sitter-clojure`, and the Rust source decoding, CST-to-AST
  lowering, name resolution, and source-span mapping.
- leanfran's Rust translation and runtime, the Lean-to-Rust input/output
  conversions, and the Rust and C toolchains and runtime platform.
- Rust orchestration, including document versions, position conversion, and LSP
  serialization and transport. These affect which diagnostics and Hover results
  reach an editor, not the Lean theorem.
- The written Malli input contract, when present. The theorem assumes that
  incoming values match their types; cljsound does not enforce the contract at
  runtime.

The mutation audit and JVM tests are separate checks, not additional proofs.

See the [corpus evaluation](docs/corpus-evaluation.md#m2-corpus-reevaluation)
for real-file diagnostics, hover coverage, and remaining gaps.

## Development

```sh
nix run . -- --version
nix develop --command make check
nix build
nix develop --command make audit
nix develop --command make check-oracle
```

`make check` runs formatting, lint, the Lean proof build, generated-file checks,
and Rust tests, including the same AST in Lean and generated Rust. Set
`git config core.hooksPath .githooks` to run it before local commits.
`make audit` runs the separate Lean mutation audit. `make check-oracle`
compares Lean's evaluator with the pinned JVM Clojure runtime.

Licensed under Apache-2.0.
