# cljsound

A foundation for a Clojure type checker and standalone diagnostics and Hover
language server. **cljsound** combines **Clojure** and **soundness**: the goal is
to prove that an expression accepted by the checker cannot raise a modeled
type error.

The current build provides a Clojure parser, a Lean-verified byte-span helper,
and the development checks below. It does not yet provide source-level type
checking, diagnostics, or Hover.

## Proof scope

The first planned proof covers JVM Clojure 1.12.7 literals, local variables,
closed keyword maps with required and absent keys, local `let`, `if`, `some?`,
two- and three-argument `get`, keyword lookup, and Long `inc`. For that fragment,
an accepted expression is intended to terminate without a modeled type error
and to preserve its inferred type if it returns a value. Value-dependent
runtime errors such as Long overflow are distinct from type errors. The current
Lean theorem checks only half-open byte-span membership.

The proof will not cover the full reader, general calls and closures, arbitrary
macroexpansion, or forms whose names or inputs cannot be resolved.

## Trusted computing base

The Lean theorem is about the formal model, not arbitrary Clojure source.
The end-to-end claim will additionally rely on:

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

The mutation audit and JVM tests are separate checks, not additional proofs.

## Development

```sh
nix run . -- --version
nix develop --command make check
nix build
nix develop --command make audit
nix develop --command make check-oracle
```

`make check` runs formatting, lint, the Lean proof build, generated-file checks,
and Rust tests. Set `git config core.hooksPath .githooks` to run it before local
commits. `make audit` runs the separate Lean mutation audit. `make check-oracle`
runs the pinned JVM Clojure smoke cases; Lean/JVM differential checks are not
implemented yet.

Licensed under Apache-2.0.
