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
  <a href="#one-command-solution">Quick Start</a> |
  <a href="#real-world-clojure-oss-benchmarks">Benchmarks</a> |
  <a href="#install">Install</a> |
  <a href="#cli-and-ci-sarif--github-code-scanning">CLI & CI</a> |
  <a href="#malli-input-contracts">Malli</a> |
  <a href="#editor-integration-lsp">LSP</a> |
  <a href="#typescript-content-mapper-clojurescript">Content Mapper</a> |
  <a href="#proof-scope">Proof Scope</a> |
  <a href="#development">Development</a>
</p>

# cljsound

**cljsound** combines **Clojure** and **soundness**: its core type checker is formally proven sound in Lean 4 and compiled to native Rust via [leanfran](https://github.com/conao3/lean-leanfran). It runs in milliseconds with zero JVM startup and reports zero false positives across 124 unmodified Clojure OSS files.

## The problem: runtime `NullPointerException`s that `clj-kondo` misses

`clj-kondo` is indispensable for syntax, arity, and lint checks, but it does not track map key presence, `:or` destructuring against explicit `nil` values, or Malli closed-map schemas through local flow:

```clojure
;; src/app/core.clj
(ns app.core)

(defn position->row-col
  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}
  [{:keys [lin character]}]
  [(inc lin) (inc character)])

(defn next-port []
  (let [{:keys [port] :or {port 8080}} {:port nil}]
    (inc port)))
```

Both functions throw `NullPointerException` on JVM Clojure (`:lin` is absent from the closed map, and Clojure's `:or` default does **not** replace a key explicitly mapped to `nil`). Running `clj-kondo` reports zero issues:

```text
$ clj-kondo --lint src
linting took 11ms, errors: 0, warnings: 0
```

## One-command solution

Run `cljsound check` across a file or project directory (`.clj` and `.cljc`):

```sh
cljsound check src
```

### Before (with bugs)

```text
$ cljsound check src
src/app/core.clj:6:4: error [definite-type-error]: `inc` expects Int64, got Nil (under the Malli input contract)
src/app/core.clj:10:5: error [definite-type-error]: `inc` expects Int64, got Nil
# exit status: 1
```

### After (fixing `lin` → `line` and removing the explicit `nil`)

```clojure
(ns app.core)

(defn position->row-col
  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}
  [{:keys [line character]}]
  [(inc line) (inc character)])

(defn next-port []
  (let [{:keys [port] :or {port 8080}} {}]
    (inc port)))
```

```text
$ cljsound check src
# exit status: 0
```

## Real-world Clojure OSS benchmarks

Measured with the release binary (`cljsound check <dir> --mode <mode> --output json`, Linux x86-64, median of 5 runs after 1 warm-up). All 124 unmodified files produce **0 false positives** in both `parallel` and `standalone` modes:

| Repository | Scope | Files | Diagnostics (`parallel` / `standalone`) | Median (`parallel`) | Median (`standalone`) |
| --- | --- | ---: | --- | ---: | ---: |
| [clojure-lsp](https://github.com/clojure-lsp/clojure-lsp/tree/8633c3d8b7795e487c50712d67a1d1110a8fa34f/lib/src) | `lib/src` | 68 | 0 / 0 | 249.1 ms | 251.1 ms |
| [clojure/clojure](https://github.com/clojure/clojure/tree/979233bb1047b8ffa3979024c97d02aa4c289e3a/src/clj) | `src/clj` | 49 | 0 / 0 | 240.3 ms | 242.3 ms |
| [leanfran](https://github.com/conao3/lean-leanfran/tree/e10704ff233cb38bde940fdb4bd0338329e25a4e/langs/Clojure/src/leanfran) | `langs/Clojure/src/leanfran` | 7 | 0 / 0 | 64.1 ms | 64.1 ms |

On the pinned `clojure-lsp` and `leanfran` corpora, `cljsound` resolves **1,166 / 2,348** (49.7%) and **520 / 867** (60.0%) syntactic core-call candidates with zero false positives, and catches the injected `:line` → `:lin` fault in `clojure_lsp.shared/position->row-col` via `{:malli/schema ...}`, `(m/=> ...)`, or destructured `[{:keys [lin character]}]`. See [docs/corpus-evaluation.md](docs/corpus-evaluation.md#current-corpus-evaluation) for full per-call tables, mutation tests, and reproduction steps.

## Install

`cljsound` ships as a single native binary. You don't need a JVM, Clojure, or Lean 4 installation to run it.

### GitHub Releases (prebuilt binaries)

Download the archive for your platform (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin`, or `aarch64-apple-darwin`) from [GitHub Releases](https://github.com/conao3/rust-cljsound/releases). The `musl` binaries are statically linked: use them on Alpine Linux and on distributions whose glibc is older than that of the current Ubuntu LTS.

```sh
mkdir -p ~/.local/bin
tmpdir="$(mktemp -d)"
curl -fsSL -o "$tmpdir/cljsound-x86_64-unknown-linux-gnu.tar.gz" \
  https://github.com/conao3/rust-cljsound/releases/latest/download/cljsound-x86_64-unknown-linux-gnu.tar.gz
curl -fsSL -o "$tmpdir/SHA256SUMS" \
  https://github.com/conao3/rust-cljsound/releases/latest/download/SHA256SUMS
# On macOS, replace the target triple and use: shasum -a 256 -c -
(cd "$tmpdir" && grep "  cljsound-x86_64-unknown-linux-gnu.tar.gz$" SHA256SUMS | sha256sum -c -)
tar -xzf "$tmpdir/cljsound-x86_64-unknown-linux-gnu.tar.gz" -C ~/.local/bin
rm -rf "$tmpdir"
```

### Nix

Run directly or install with flakes (supports `x86_64-linux` and `aarch64-darwin`):

```sh
nix run github:conao3/rust-cljsound -- check src
nix profile add github:conao3/rust-cljsound
```

### Cargo

Install from crates.io or directly from Git. Both build from the checked-in generated Rust sources without requiring Lean 4 or a JVM:

```sh
cargo install cljsound --locked
# or from Git:
cargo install --git https://github.com/conao3/rust-cljsound --locked
```

## CLI and CI (SARIF / GitHub Code Scanning)

```sh
# Check files or directories recursively (.clj and .cljc); defaults to "."
cljsound check src test
cljsound check src --mode standalone --output json
cljsound check src --output sarif > cljsound.sarif

# Fail on possible type errors too, and when no source file is found
cljsound check src --deny-warnings --fail-on-empty

# Language server over stdio
cljsound server --mode parallel
```

- **Modes**: `parallel` (default) focuses on diagnostics derived from map lookups, destructuring, branches, local bindings, and Malli contracts so it pairs cleanly with `clojure-lsp` and `clj-kondo`. `standalone` also reports direct literal errors such as `(inc "s")`.
- **Output formats and JSON schema**: `text` (default) and `sarif` report 1-based line and UTF-16 column numbers (`sarif` sets `"columnKind": "utf16CodeUnits"`). `json` emits an array of `{ path, range: { start: { line, character }, end: { line, character } }, severity, code, source, message }` objects, where `line` and `character` are 0-based UTF-16 offsets, `severity` is `1` (definite type error) or `2` (possible type error warning), `code` is `"definite-type-error"` or `"possible-type-error"`, and `source` is `"cljsound"`.
- **Path discovery and symlinks**: explicit file or directory arguments passed on the command line follow symbolic links and are deduplicated by canonical path. Recursive directory walks inspect regular `.clj` and `.cljc` files, do not follow symbolic links inside directories, and skip `.git`, `.cpcache`, `.clj-kondo`, `.lsp`, `.leanfran`, `.lake`, `target`, and `node_modules`.
- **Exit codes**: `0` when no definite type errors are found (possible type errors are warnings and do not fail the build), `1` when one or more definite type errors are found, `2` on I/O or usage errors. `--deny-warnings` also returns `1` for possible type errors, and `--fail-on-empty` returns `2` when no `.clj` or `.cljc` file is found. A reader that closes standard output early, such as `head`, does not change the exit code.
- **Unreadable files**: a file that cannot be read as UTF-8 text is listed on standard error. The other files are still checked and reported, and the exit code is `2`.

### GitHub Actions (Code Scanning)

Use the composite action directly from this repository:

```yaml
name: cljsound
on: [push, pull_request]
permissions:
  contents: read
  security-events: write
jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7.0.1
      - uses: conao3/rust-cljsound@v0.5.0
        with:
          paths: src
          output: sarif
          sarif-file: cljsound.sarif
      - name: Upload SARIF
        if: always()
        uses: github/codeql-action/upload-sarif@v4
        with:
          sarif_file: cljsound.sarif
```

The action installs the `cljsound` release it belongs to, so pinning the action also pins the binary. Set the `version` input to another release tag, or to `latest`, to override it.

## Malli input contracts

`cljsound` reads existing Malli function schemas directly as data. It doesn't evaluate workspace code or run Malli at runtime. All 4 declaration styles are supported:

1. **`defn` / `defn-` attr-map**:
   ```clojure
   (defn position->row-col
     {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}
     [{:keys [line character]}]
     [(inc line) (inc character)])
   ```
2. **Symbol metadata**:
   ```clojure
   (defn ^{:malli/schema [:=> [:cat [:map [:name :string] [:age :int]]] :any]} describe
     [{:keys [name age]}]
     (inc age))
   ```
3. **`m/=>` / `malli.core/=>` declarations** (before or after `defn`, respecting `ns` `:require` aliases and `:refer [=>]`):
   ```clojure
   (ns app.core (:require [malli.core :as m]))

   (defn handle [db {:keys [name age]}]
     [(inc name) (inc age)])
   (m/=> handle [:=> [:cat :any [:map [:name :string] [:age :int]]] :any])
   ```
4. **Opt-in `; cljsound-input` comment** on the line immediately before `defn` / `defn-`:
   ```clojure
   ; cljsound-input [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] :any]
   (defn position->row-col [position]
     [(inc (:line position)) (inc (:character position))])
   ```

Supported schemas include `:int`, `:boolean`, `:string`, `:keyword`, `:nil`, `:any`, `[:maybe T]`, `[:or ...]`, `[:enum ...]`, `[:vector T]`, `[:sequential T]`, multi-arity `[:function [:=> ...] ...]`, and both **open** (`[:map ...]`) and **closed** (`[:map {:closed true} ...]`) maps with required or `{:optional true}` keyword fields. Open maps type their declared fields while keeping undeclared keys unchecked (never falsely assuming absence). An optional field may be absent: a present value must have the declared type, a lookup includes the fallback (`nil` by default), and `(some? (:k m))` narrows the field to a present one.

For both same-file and cross-file (`ns` `:require` `:as`, `:refer`, `:rename`, `:refer :all`, and fully qualified `ns/var`) public `defn` contracts, `cljsound check` and the LSP server index workspace contracts across `.clj` / `.cljc` files, check call-site arguments against declared parameter schemas, and propagate declared return types through `let`, `when-let`/`if-let`/`if-some`/`when-some`, threading pipelines, and core calls. In LSP mode, editing a schema in one buffer automatically updates diagnostics in dependent open buffers. Resulting hovers and diagnostics are labeled `(under the Malli input contract)`.

## Clantic validation in resolvers

`cljsound check src` can follow fields returned by `conao3.clantic/validate`.
For example, this Grafir-style resolver reports that `inc` receives `Nil` if
validation succeeds.

```clojure
(ns app.resolver
  (:require [conao3.clantic :as c]))

(defn resolve-score [raw]
  (inc (:scroe (c/validate {:name :string :score [:default :int 0]} raw))))
```

Changing `:scroe` to `:score` passes the check. Clantic selects the schema's
keys on a successful return and inserts `0` when `:score` is missing. The
diagnostic is labeled `under the Clantic return contract` in both CLI modes.

The checker recognizes qualified calls and aliases declared with `:require`
and `:as`. A schema can be an inline plain map or an earlier, uniquely defined
same-file `def` with a plain map initializer. Supported fields use explicit
keywords and the types `:int`, `:boolean`, `:string`, `:keyword`, `:nil`,
nested maps, and one-element vector schemas such as `[:int]`. Map fields may
use `[:optional T]` or `[:default T literal]` with a supported scalar
literal. An optional field may be absent or explicitly nil. The type of a
default includes the actual literal because Clantic inserts it after validating
the input. Direct binding and destructuring, keyword lookup, and `get` work
with these return types.

For Clantic versions with compiled decoders, a same-file `def` initialized
with `compile-decoder` can also supply the schema for `decode-result`.

```clojure
(def decoder (c/compile-decoder {:name :string :score [:default :int 0]}))

(defn decode-score [raw]
  (if-let [row (:ok (c/decode-result decoder raw))]
    (inc (:score row))
    0))
```

The result is either `{:ok value}` or `{:error issues}`. A lookup through
`:ok` may return nil until the success branch is selected. The decoder
validates and coerces a default before returning it on success.

Unsupported schemas and unresolved calls remain unchecked. The static
resolution assumes ordinary namespace loading and stable Vars. Lean checks the
modeled operations on the returned value under the schema-derived assumption.
The Rust model of Clantic's return shape and Clantic's runtime validation
behavior are outside the Lean proof.

## Editor integration (LSP)

Run `cljsound server` as an add-on alongside `clojure-lsp` for live diagnostics and type hover. Clients can override the mode with `initializationOptions.mode`. Hovers are Markdown such as `` `Int64` (cljsound) ``, or plain text for clients that do not list `markdown` in `hover.contentFormat`. The server accepts incremental edits using UTF-16 positions and still accepts full-document updates. Workspace contracts are indexed at startup and refreshed as buffers are opened or edited; external edits to closed files (for example via `git checkout`) take effect when those files are opened or the server is restarted.

### Emacs (`lsp-mode`)

```elisp
(with-eval-after-load 'lsp-mode
  (lsp-register-client
   (make-lsp-client
    :new-connection (lsp-stdio-connection '("cljsound" "server"))
    :activation-fn (lsp-activate-on "clojure")
    :add-on? t
    :server-id 'cljsound)))
```

### Neovim

```lua
vim.api.nvim_create_autocmd({ "BufReadPost", "BufNewFile" }, {
  pattern = { "*.clj", "*.cljc" },
  callback = function(event)
    vim.lsp.start({
      name = "cljsound",
      cmd = { "cljsound", "server" },
      root_dir = vim.fs.root(event.buf, { "deps.edn", "project.clj", ".git" })
        or vim.fs.dirname(vim.api.nvim_buf_get_name(event.buf)),
    }, { bufnr = event.buf })
  end,
})
```

## TypeScript content mapper (ClojureScript)

`cljsound content-mapper` implements the TypeScript 7.1 content mapper protocol over stdio. `tsc` and the TypeScript language server can then check npm imports, Reagent `[:> Component props ...]` elements, UIx and Helix `($ Component props ...)` elements, and JavaScript interop in `.cljs` and `.cljc` files against the `.d.ts` files in `node_modules`:

![Inline TypeScript and clojure-lsp diagnostics on a ClojureScript file in Emacs](docs/assets/content-mapper-emacs.png)

```text
$ tsc --runExternalCode --noEmit
src/app/view.cljs(5,14): error TS2322: Type '{ onPres: number; }' is not assignable to type 'IntrinsicAttributes & ButtonProps & RefAttributes<HTMLButtonElement>'.
```

Install `cljsound` on `PATH` (or set `CLJSOUND_CLI`), add `cljsound-content-mapper` with TypeScript 7.1+ and `@types/react` (`pnpm add -D typescript @types/react cljsound-content-mapper`), and list the mapper in `tsconfig.json`:

```json
{
  "compilerOptions": { "jsx": "react-jsx", "strict": true, "skipLibCheck": true, "noEmit": true },
  "contentMappers": [{ "package": "cljsound-content-mapper", "options": { "jsGlobals": true } }],
  "include": ["src/**/*.cljs", "src/**/*.cljc"]
}
```

UIx and Helix elements are found through the `:require` of `uix.core` or `helix.core`, so other uses of `$` are left alone. The `reagent`, `uix`, and `helix` options (default `true`) turn each syntax off.

TypeScript files can also import `^:export` vars. Add the `.ts` files to `include`, and names, arities, and literal constants are checked, with go to definition into the `.cljs` file:

```clojure
(defn ^:export add-items [a b] (+ a b)) ; src/app/util.cljs
```

```ts
import { add_items } from "./app/util.cljs";
add_items(1); // error TS2554: Expected 2 arguments, but got 1.
```

`; @cljsound-ts-ignore` and `; @cljsound-ts-expect-error` suppress errors in the next form. The mapper only parses source, and its results are outside the Lean proofs. See [docs/content-mapper.md](docs/content-mapper.md) for prerequisites, options, and the projection rules.

## Proof scope

In Lean 4 ([Soundness.lean](lean/Cljsound/Soundness.lean)), the soundness theorem links the type checker ([Checker.lean](lean/Cljsound/Checker.lean)) to a reference evaluator for a pure subset of JVM Clojure 1.12.8 ([Semantics.lean](lean/Cljsound/Semantics.lean)): whenever the checker accepts an expression with inferred type `T` (assuming its free variables satisfy their declared types), evaluating it in the model terminates without a modeled type error and produces a value of type `T`.

For example, covering `conj` on vectors and sequences means `conjValue_sound` proves that for `nil`, vectors, and sequences, the inferred type (a sequence for `nil`, or a vector/sequence with a widened union element type) always matches the model's `conj` result, so downstream checks (`first`, `count`, arithmetic) can rely on it. Unmodeled overloads such as `conj` on maps, sets, or custom collections remain unchecked rather than guessing or producing false positives. Value-dependent runtime errors (such as `Long` overflow) are distinct from type errors.

- **Verified core:** literals, local variables, closed and open keyword maps, local `let`, `if`, `some?`, `nil?`, `not`, `and`, `or`, two- and three-argument `get`, keyword lookup, map destructuring guards (`destructMap`), vectors and sequences, `first`, `rest`, `next`, `count`, `assoc` on keyword maps, `conj` on `nil`/vectors/sequences, and integer `inc`, `+`, `-`, `*`, and numeric comparisons (including unary `+`/`*` preserving `nil` and short-circuiting comparison chains).
- **Collection and predicate calls** include `last`, `seq`, and `vec` on nil, vectors, and sequences. The checker models `boolean`, `true?`, `false?`, `boolean?`, `string?`, `keyword?`, `number?`, `integer?`, `int?`, `map?`, `vector?`, `seq?`, `sequential?`, and `coll?` over the modeled values. The only modeled number type is Int64.
- **Derived calls** include `identity`, `dec`, `zero?`, `pos?`, `neg?`, `empty?`, `second`, `ffirst`, `fnext`, `nfirst`, `nnext`, `list`, `vector`, keyword `hash-map`, and `into` with an empty vector target and one source. Numeric diagnostics name the underlying primitive. Literal keyword `contains?` queries support keyword maps, literal keyword sets, nil, and vectors.
- **Higher-order calls** support `(mapv f [items ...])` for modeled unary core functions and `(reduce conj init [items ...])`. [Derived.lean](lean/Cljsound/Derived.lean) proves membership for the keyword set representation and soundness of the folds over eagerly bound inputs. The resolver also checks arguments of known eager functions and single-arity anonymous `fn` bodies with unknown parameters. Unsupported callback results remain unchecked.
- **Occurrence typing:** a test yields refinements of local bindings for its true and false outcomes (`refineEnv`, proved sound by `refineEnv_sound`). `some?`, `nil?`, bare local truthiness, `not`, and `(some? (:k m))` are understood; `and` operands and the true branch see earlier operands' true outcomes, and `or` operands and the false branch see earlier operands' false outcomes. `if`, `when`, `when-not`, `if-not`, and `cond` clauses use these refinements, so `(and (some? x) (f x))` and `(if (nil? x) false (f x))` check `(f x)` with `x` narrowed from `[:maybe :string]` to `:string`. The false branch of a multi-operand `and` and the true branch of a multi-operand `or` are not refined.
- **Definite diagnostics:** every error-level diagnostic is justified by `checkModule_definite_sound` (via `definiteFinding_sound`): each finding with a definite verdict comes from a primitive call (`inc`, numeric operators, unary `+`/`*`, wrong arity, or a Malli-checked argument) at a site whose type environment may be refined by `if`, `when`, `cond`, `and`, `or`, and `not` tests or extended by `let`. Whenever evaluation reaches that site (`Reach`, which follows the test outcome that selects a branch or operand) with the call's operands evaluated, the call fails definitely (`DefiniteFailure`): a primitive call raises a modeled type error, and a Malli-checked argument has a value outside the declared parameter type in the model (`subtyCoverage_none_sound`). Contract positions are entered under their assumptions. Malli arguments and returns match their declared types, and successful Clantic returns match the shape inferred by the resolver.
- **Map types describe key lookups:** a map has a map type when each required key is present with a value of its field type, each optional key is absent or has such a value, and a closed map has no other key. The order of entries is irrelevant (`hasType_hmap_congr`), so a map literal and a contract may list their keys in different orders.
- **Map contracts with an unknown field layout are warnings:** a Malli-checked argument compared against a map type is a definite error only when both map types have a closed or open spine with distinct keys; any other pair of map types (a duplicated key or a union tail) yields a possible type error.
- **Lowered into the core by the Rust resolver:** map destructuring (`{:keys [...]}`, `{:ns/keys [...]}`, `{sym :kw}`, nested patterns, `:or`, `:as`), vector destructuring (`[a b & more :as v]`), `when`, `when-not`, `if-not`, `when-let`, `when-some`, `if-let`, `if-some`, `cond`, `case`, `->`, `->>`, `some->`, `some->>`, `cond->`, `cond->>`, `loop`, `defmethod`, and single-/multi-arity `defn`/`defn-`.

Reader conditional branches are not selected. A form whose child count or layout depends on a reader conditional remains unchecked.

## Trusted computing base

The Lean theorem applies to the formal model, not arbitrary JVM Clojure execution. End-to-end reliability also depends on:

- The Lean 4 kernel and stated semantics/typing definitions. Agreement with JVM Clojure 1.12.8 is checked by 117 differential oracle tests (`make check-oracle`), not a formal proof about the JVM.
- Tree-sitter and `tree-sitter-clojure`, plus Rust source decoding, CST-to-AST lowering, name resolution, and source-span mapping.
- `leanfran`'s Rust translation/runtime and Rust/C toolchains.
- Rust CLI/SARIF/LSP orchestration (file discovery, UTF-16 position conversion, JSON-RPC framing).
- The Clantic return shape inferred by the Rust resolver, when a successful Clantic return is assumed.
- Written Malli contracts, when present (`cljsound` checks same-file and cross-file call sites when argument types are known, assumes declared parameter/return contracts, and does not run Malli at runtime).

## Development

```sh
nix run . -- --version
nix develop --command leanfran --lang rust sync
nix develop --command make check
nix build
nix develop --command make audit
nix develop --command make check-oracle
```

`make check` runs formatting (`nix fmt -- --ci`), Clippy (`-D warnings`), the Lean 4 proof build (`lake -d lean build --wfail`), generated-file drift checks (`leanfran --lang rust sync` with the `leanfran` release that `Cargo.toml` pins), Rust unit/CLI/LSP tests, and the Lean-vs-Rust parity test. It also runs leankeel on `lean/Cljsound` and the embedded Lean blocks using [leankeel.toml](leankeel.toml).

`make audit` runs the pinned [leanassay](https://github.com/conao3/lean-leanassay/tree/da091b2d76c449ecb2894de1e7f9650c5a2edb0f) mutation audit on the Lean checker, generated embedding wrappers, and byte-span definitions. Of 436 mutants, the audit reports 285 killed, 42 equivalent, and 109 stillborn, with zero holes, untested mutants, or timeouts.

`make check-oracle` compares the Lean reference evaluator against JVM Clojure 1.12.8.

### Release

Publishing uses OIDC Trusted Publishing configured for `conao3/rust-cljsound` (`release.yml`) on both [crates.io](https://crates.io/docs/trusted-publishing) and [npm](https://docs.npmjs.com/trusted-publishers) (using the repository's `npm` GitHub Actions environment for `cljsound-content-mapper`).

Dispatch `.github/workflows/release.yml` on `master` to bump `Cargo.toml`, `Cargo.lock`, `npm/cljsound-content-mapper/package.json`, and the default version of `action.yml`, push the version commit and `vX.Y.Z` tag, publish `cljsound` to crates.io and `cljsound-content-mapper` to npm via OIDC, build release tarballs across Linux (`x86_64`/`aarch64`, glibc and musl) and macOS (`x86_64`/`aarch64`), and create a GitHub Release with `SHA256SUMS`:

```sh
gh workflow run release.yml --repo conao3/rust-cljsound --ref master -f version_bump=minor
```

If a job fails after the tag is pushed, resume the release from that tag. `job` selects `crates-io`, `npm`, `github-release`, or `all` (default), and packages and releases that are already published are skipped:

```sh
gh workflow run release.yml --repo conao3/rust-cljsound --ref master -f version_bump=resume -f tag=v0.5.0 -f job=npm
```

Licensed under Apache-2.0.
