<p align="center">
  <img src="docs/assets/banner.png" alt="cljsound: Fast Lean-verified static type checker and LSP server for Clojure" width="880">
</p>

<p align="center"><strong>Fast Lean-verified static type checker and LSP server for Clojure</strong></p>

<p align="center">
  <a href="https://crates.io/crates/cljsound"><img src="https://img.shields.io/crates/v/cljsound" alt="crates.io"></a>
  <a href="https://github.com/conao3/rust-cljsound/releases"><img src="https://img.shields.io/github/v/release/conao3/rust-cljsound" alt="GitHub Release"></a>
  <a href="https://github.com/conao3/rust-cljsound/actions/workflows/ci.yml"><img src="https://github.com/conao3/rust-cljsound/actions/workflows/ci.yml/badge.svg?branch=master" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/conao3/rust-cljsound" alt="License: Apache-2.0"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-edition%202024-orange" alt="Rust edition 2024"></a>
  <a href="lean/lean-toolchain"><img src="https://img.shields.io/badge/Lean-v4.35.0-blue" alt="Lean v4.35.0"></a>
  <a href="https://github.com/conao3/rust-cljsound/stargazers"><img src="https://img.shields.io/github/stars/conao3/rust-cljsound?style=flat" alt="GitHub stars"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick Start</a> |
  <a href="#benchmarks">Benchmarks</a> |
  <a href="#key-capabilities">Capabilities</a> |
  <a href="#install">Install</a> |
  <a href="#documentation">Docs</a> |
  <a href="#development">Development</a>
</p>

# cljsound

`clj-kondo` catches syntax and arity issues, but it does not track closed-map key typos, `:or` defaults against explicit `nil` values, or Malli schemas through local control flow. `cljsound` compiles a Lean 4 formally proven Clojure type checker to native Rust via [leanfran](https://github.com/conao3/lean-leanfran), catching definite runtime `NullPointerException` bugs in milliseconds with zero JVM startup and zero false positives across 124 unmodified Clojure OSS files.

## Quick Start

Install from crates.io (or run directly with Nix) and check a project:

```sh
cargo install cljsound --locked
cljsound check src
```

Or without installing via Nix flakes:

```sh
nix run github:conao3/rust-cljsound -- check src
```

### Before and After

**Before**: `:lin` is absent from the closed Malli map, and `:or {port 8080}` does not replace an explicit `{:port nil}`. `clj-kondo` reports 0 warnings; `cljsound` flags both definite type errors:

```clojure
(ns app.core)

(defn position->row-col
  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}
  [{:keys [lin character]}]
  [(inc lin) (inc character)])

(defn next-port []
  (let [{:keys [port] :or {port 8080}} {:port nil}]
    (inc port)))
```

```text
$ cljsound check src
src/app/core.clj:6:4: error [definite-type-error]: `inc` expects Int64, got Nil (under the Malli input contract)
src/app/core.clj:10:5: error [definite-type-error]: `inc` expects Int64, got Nil
# exit status: 1
```

**After**: fix `lin` -> `line` and remove the explicit `nil`; `cljsound check src` exits `0`.

## Benchmarks

Measured with the release binary on Linux x86-64 (median of 5 runs after 1 warm-up). All 124 unmodified OSS files report **0 false positives** in both `parallel` and `standalone` modes:

| Repository | Scope | Files | Diagnostics (`parallel` / `standalone`) | Median (`parallel`) | Median (`standalone`) |
|---|---|---:|---|---:|---:|
| [clojure-lsp](https://github.com/clojure-lsp/clojure-lsp/tree/8633c3d8b7795e487c50712d67a1d1110a8fa34f/lib/src) | `lib/src` | 68 | 0 / 0 | 249.1 ms | 251.1 ms |
| [clojure/clojure](https://github.com/clojure/clojure/tree/979233bb1047b8ffa3979024c97d02aa4c289e3a/src/clj) | `src/clj` | 49 | 0 / 0 | 240.3 ms | 242.3 ms |
| [leanfran](https://github.com/conao3/lean-leanfran/tree/e10704ff233cb38bde940fdb4bd0338329e25a4e/langs/Clojure/src/leanfran) | `langs/Clojure/src/leanfran` | 7 | 0 / 0 | 64.1 ms | 64.1 ms |

See [docs/corpus-evaluation.md](docs/corpus-evaluation.md#current-corpus-evaluation) for per-call resolution tables and fault-injection results.

## Key Capabilities

- **Soundness proved in Lean 4**: Core checker (`checkModule_definite_sound`) is proved sound against a reference semantics of JVM Clojure 1.12.8 and cross-checked by 117 differential JVM oracle tests (`make check-oracle`).
- **Malli and Clantic contracts**: Reads `defn` attr-maps, symbol metadata, `m/=>`, `; cljsound-input`, and `conao3.clantic/validate` / `compile-decoder` as data across files with occurrence typing (`some?`, `nil?`, `not`, `and`, `or`, `if`, `when`, `cond`).
- **CLI, SARIF, and GitHub Action**: Supports `text`, `json`, and `sarif` output, `--mode parallel|standalone`, `--deny-warnings`, `--fail-on-empty`, and a composite GitHub Action (`conao3/rust-cljsound@v0.5.0`) for GitHub Code Scanning.
- **Add-on LSP server**: `cljsound server` runs over stdio alongside `clojure-lsp` for live diagnostics and type hover in Emacs and Neovim.
- **TypeScript 7.1 content mapper for ClojureScript**: `cljsound content-mapper` projects `.cljs`/`.cljc` npm imports, Reagent, UIx, Helix, and `^:export` vars so `tsc --runExternalCode --noEmit` checks `.d.ts` props and arities.

![Inline TypeScript and clojure-lsp diagnostics on a ClojureScript file in Emacs](docs/assets/content-mapper-emacs.png)

## Install

`cljsound` is a single native binary requiring no JVM, Clojure, or Lean installation:

```sh
# crates.io
cargo install cljsound --locked

# Nix flakes (x86_64-linux, aarch64-darwin)
nix profile add github:conao3/rust-cljsound
```

Prebuilt Linux (glibc/musl) and macOS archives with `SHA256SUMS` are attached to [GitHub Releases](https://github.com/conao3/rust-cljsound/releases).

## Documentation

- [Reference](docs/reference.md): CLI options, JSON/SARIF output, GitHub Actions YAML, Malli and Clantic contract syntax, Emacs/Neovim LSP setup, content mapper setup, and release workflow.
- [Formal Verification and Development](docs/verification.md): Lean 4 proof scope, trusted computing base, `leanassay` mutation audit, and oracle tests.
- [Content Mapper Guide](docs/content-mapper.md) and [Corpus Evaluation](docs/corpus-evaluation.md).

## Development

```sh
nix develop --command make check
nix develop --command make audit
nix develop --command make check-oracle
```

## License

Apache-2.0. See [LICENSE](LICENSE).
