# Reference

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
nested maps, vectors (`[T]` or `[:vector T]`), `[:nullable T]`, `:enum`,
and `:or`. Literal maps strip extra keys. Embedded Malli `:map` forms are
open unless marked `{:closed true}`.

Map fields may use `[:optional T]` or `[:default T literal]` with a supported
scalar literal. An optional field may be absent or explicitly nil. A nullable
field is required but accepts nil. The checker assumes Clantic decodes and
validates defaults during compilation, so `[:default :int "0"]` yields an
integer under lax coercion. Direct binding and destructuring, keyword lookup,
and `get` work with these return types.

A same-file `def` initialized with `compile-validator` returns the same shape
when called as a function. The checker accepts literal `{:coercion :strict}`
and `{:coercion :lax}` options on `validate`, `compile-validator`, and
`compile-decoder`. It models successful results only.

Run `make check-clantic-oracle` to compare generated checks with JVM Clantic
at the revision pinned in `deps.edn`.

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

![Inline TypeScript and clojure-lsp diagnostics on a ClojureScript file in Emacs](assets/content-mapper-emacs.png)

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

`; @cljsound-ts-ignore` and `; @cljsound-ts-expect-error` suppress errors in the next form. The mapper only parses source, and its results are outside the Lean proofs. See [docs/content-mapper.md](content-mapper.md) for prerequisites, options, and the projection rules.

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
