# M1 Clojure corpus evaluation

**Gate: pass for starting M2, not for detecting bugs in these projects.**
cljsound catches two small reproductions missed by clj-kondo, adds no
diagnostics to the original files, and provides concrete HMap hover types on
unchanged Clojure code. It catches neither real-file mutation and infers no
result type at the measured call sites. The typed hovers are on expressions
outside the target call set, not on lookup or `inc` calls.

## Scope and counts

- cljsound: [M1 at `5a4d7da3`](https://github.com/conao3/rust-cljsound/commit/5a4d7da3dda2d5010be128a65d9cf03d645dfa77).
- clojure-lsp: [`lib/src`](https://github.com/clojure-lsp/clojure-lsp/tree/8633c3d8b7795e487c50712d67a1d1110a8fa34f/lib/src),
  68 `.clj` files (not the EDN resource).
- leanfran: [`langs/Clojure/src/leanfran`](https://github.com/conao3/lean-leanfran/tree/e10704ff233cb38bde940fdb4bd0338329e25a4e/langs/Clojure/src/leanfran),
  7 `.clj` files.
- Comparison: clj-kondo v2026.10.26 and JVM Clojure 1.12.7.

| Corpus | Call candidates | Total | Resolved by M1 | Inferred result type |
| --- | --- | ---: | ---: | ---: |
| clojure-lsp | `get` | 76 | 9 | 0 |
| | `inc` | 46 | 1 | 0 |
| | `some?` | 4 | 0 | 0 |
| | Keyword lookup | 972 | 43 | 0 |
| leanfran | `get` | 11 | 0 | 0 |
| | `inc` | 10 | 0 | 0 |
| | `some?` | 4 | 0 | 0 |
| | Keyword lookup | 96 | 2 | 0 |

Counts are the same before and after each corpus's single edit. There are no
parse-error files in either variant. Neither `parallel` nor `standalone` emits
a diagnostic on the original corpora, so there is no additional warning to
explain.

The denominator is syntactic, not a claim about runtime calls. It counts
literal list heads spelling the three core call names (qualified or
unqualified) or a keyword. It skips namespace declarations, quoted forms, and
reader discards. It does not expand macros or disambiguate data inside
unsupported forms, so the keyword count includes candidates rather than proven
calls. `let` and `if` are control forms, not counted calls. A call resolves
when the resolver emits the corresponding M1 operation (including wrong arity
for a known operation). A result type or hover must match the entire call
span, not the parent or an argument.

| Reason a candidate has no type | clojure-lsp | leanfran |
| --- | ---: | ---: |
| Unsupported call (including an enclosing call) | 676 | 65 |
| Unsupported parameters | 304 | 30 |
| Unsupported `let` destructuring | 26 | 18 |
| Unsupported definition shape | 16 | 6 |
| External input | 30 | 0 |
| Shadowed or unresolved call | 16 | 2 |
| Unsupported form | 13 | 0 |
| Unresolved symbol | 1 | 0 |
| No exact finding or enclosing unsupported span | 16 | 0 |

These are first observed barriers, not predictions of how many calls any one
change would type. For M2, reach expressions under destructured parameters and
common control forms first. For example, `when-let` and `if-let` block 54 and 27
clojure-lsp candidates, respectively. Add one real closed-map input contract
after reaching the vector elements in `position->row-col`; an open map with only
`:line` required cannot establish that `:lin` is absent. Repeat both mutants
before interpreting broader operator support as useful corpus coverage.

## Diagnostics and hover

| Single-site edit | cljsound (either mode) | clj-kondo (default and project config) |
| --- | --- | --- |
| [clojure-lsp `position->row-col`](https://github.com/clojure-lsp/clojure-lsp/blob/8633c3d8b7795e487c50712d67a1d1110a8fa34f/lib/src/clojure_lsp/shared.clj#L471-L473): `:line` → `:lin` | Missed. The enclosing vector is unchecked; the parameter also has no input type. | No new finding |
| [leanfran `ascii?`](https://github.com/conao3/lean-leanfran/blob/e10704ff233cb38bde940fdb4bd0338329e25a4e/langs/Clojure/src/leanfran/runtime.clj#L618-L625): `(inc i)` → `(inc nil)` | Missed. The enclosing `loop` is unchecked. | One new `type-mismatch`: expected number, received nil |

With a sample position `{:line 0 :character 1}`, JVM Clojure returns
`[1 2]` for the original expression and throws `NullPointerException` for the
mutant. The leanfran mutation changes an integer increment to a null increment,
which also throws. These are injected faults, not findings on upstream code.
Only the small expressions were executed, not either project.

The baseline positive control `(let [m {:n 7}] (inc (get m :n)))` returns
`8` on the JVM. Replacing the binding with `{:n "7"}` or using
`(let [m {:n nil}] (inc (get m :n 0)))` gives `ClassCastException` or
`NullPointerException`, respectively. cljsound reports a definite type error on
both in parallel mode; default clj-kondo reports neither. On the comparison
control `(inc (:n {}))`, both tools report the error.

The original clojure-lsp files have 15 exact, typed list-or-map expression
hovers outside the measured calls. For example, hovering the opening brace of
the [severity map in `shared.clj`](https://github.com/clojure-lsp/clojure-lsp/blob/8633c3d8b7795e487c50712d67a1d1110a8fa34f/lib/src/clojure_lsp/shared.clj#L682-L684)
over stdio yields `{:error Int64, :info Int64, :warning Int64}` in both modes.
The [map in the `clean-ns` branch](https://github.com/clojure-lsp/clojure-lsp/blob/8633c3d8b7795e487c50712d67a1d1110a8fa34f/lib/src/clojure_lsp/feature/clean_ns.clj#L664)
yields `{:no-op? Bool}`. No list-or-map expression in leanfran yields a typed
hover in this measurement; literal leaf hovers are outside the count.

### LSP timings

A local stdio client alternated each listed edit and its revert, using full-text
`didChange` and requesting hover at the edited call after each diagnosis.
Two warm-ups and 40 measured changes per row, Nix release build on Linux
x86-64 (Intel Xeon). These are client-observed round trips, not editor timings.

| File (original size) | Mode | Edit → diagnostic p95 | Hover p95 |
| --- | --- | ---: | ---: |
| `shared.clj` (24,267 bytes) | parallel | 5.582 ms | 0.252 ms |
| | standalone | 7.674 ms | 0.217 ms |
| `runtime.clj` (29,090 bytes) | parallel | 9.187 ms | 0.152 ms |
| | standalone | 9.361 ms | 0.452 ms |

The timings are for two files and empty diagnostic lists. They do not establish
editor performance or a corpus-wide latency bound.

## Reproduce

Check out the pinned upstream revisions. From this repository, run the ignored
corpus test once per source directory:

```sh
CLJSOUND_CORPUS_ROOT=/absolute/path/to/source-directory \
CLJSOUND_CORPUS_OUTPUT=/absolute/path/to/result.json \
  nix develop --command cargo test --locked --test corpus measure_corpus -- --ignored --exact
```

Copy each source directory, apply its single edit above, and repeat. Keep the
`leanfran/` namespace directory name in the copy for clj-kondo. The JSON includes
per-file diagnostics in both modes, exact typed hovers, and the distribution of
limitations by call and enclosing form. The corpus test does not fetch or
execute project code.

For the comparison, run `clj-kondo --cache false --config-dir "$config"
--config '{:output {:format :json}}' --lint "$source"` against both variants.
Use an empty directory for the default config, or the pinned clojure-lsp root
`.clj-kondo` and leanfran's `langs/Clojure/.clj-kondo` for the project config.
This uses the config from each checkout; it does not install dependencies or
launch clojure-lsp. Compare findings by relative file path, line, column, and
finding type, not raw paths or total lint counts.

## M2 corpus reevaluation

The same pinned corpora and single-site edits were used. All 75 unmodified
files parse and produce no diagnostics in either mode. The leanfran mutation
now reaches the checker, but parallel mode still suppresses direct errors
such as `(inc nil)`. The clojure-lsp mutation needs an explicit closed-map
input contract; reaching both vector elements is not enough to type the
external parameter.

| Corpus and input | Files | Parallel diagnostics, original → mutant | Standalone diagnostics, original → mutant | Exact typed target hovers, original → mutant |
| --- | ---: | ---: | ---: | ---: |
| clojure-lsp, unchanged inputs | 68 | 0 → 0 | 0 → 0 | 0 → 0 |
| clojure-lsp, opt-in closed map | 68 | 0 → 1 | 0 → 1 | 4 → 3 |
| leanfran | 7 | 0 → 0 | 0 → 1 | 0 → 0 |

With the contract, the original `(:line position)` and `(inc (:line position))`
both hover as `` `Int64` (cljsound) (under the Malli input contract) ``. The mutated lookup
hovers as `Nil` under that same assumption. Its enclosing increment has a
definite type error. The leanfran increment hovers as `Unchecked: external
input` in the original and as a definite type error in the mutant, even
when parallel mode suppresses its published diagnostic. No new upstream bug
is claimed. The clj-kondo results above are the M1 comparison, not a fresh
clj-kondo run.

### Call reach

Each cell shows syntactic candidates / calls resolved by M2 / inferred result
types on the unedited corpus **without** the Malli contract. An exact typed
hover was found for every inferred result type in the contract variant; the
contract adds two typed `inc` calls and two typed keyword lookups before
mutation. The original corpora also have 93 and 13 exact typed expression
hovers outside this call set, respectively; M2 counts vectors there too,
unlike M1.

| Call | clojure-lsp | leanfran |
| --- | ---: | ---: |
| `get` | 76 / 13 / 0 | 11 / 0 / 0 |
| `inc` | 46 / 15 / 0 | 10 / 5 / 0 |
| `some?` | 4 / 2 / 0 | 4 / 0 / 0 |
| Keyword lookup | 972 / 99 / 0 | 96 / 8 / 0 |
| `first` | 74 / 22 / 0 | 94 / 9 / 0 |
| `rest` | 12 / 4 / 0 | 13 / 3 / 0 |
| `next` | 3 / 2 / 0 | 5 / 0 / 0 |
| `count` | 91 / 24 / 0 | 73 / 13 / 0 |
| `assoc` | 141 / 25 / 0 | 16 / 8 / 0 |
| `conj` | 86 / 5 / 0 | 21 / 8 / 0 |
| `+` | 31 / 13 / 0 | 14 / 4 / 0 |
| `-` | 24 / 9 / 0 | 11 / 4 / 0 |
| `*` | 9 / 3 / 0 | 6 / 2 / 0 |
| `<` | 14 / 2 / 0 | 24 / 12 / 0 |
| `<=` | 13 / 1 / 0 | 7 / 0 / 0 |
| `>` | 23 / 6 / 0 | 1 / 1 / 0 |
| `>=` | 8 / 1 / 0 | 6 / 4 / 0 |
| `==` | 0 / 0 / 0 | 4 / 1 / 0 |
| **Total** | **1,627 / 246 / 0** | **416 / 82 / 0** |

The largest remaining limits are unsupported calls (1,202 / 235), unknown
external inputs (152 / 62), and unsupported destructuring (110 / 78). A
resolved call is not necessarily typed: for example, resolving `first` does
not give its input a collection type. Function results, destructured values,
and loop local types cannot yet be inferred in these cases.

### Stdio timings

The same two files were tested with the Nix release binary on Linux x86-64.
A local client alternated the edit and its revert, sent full-text changes,
and requested hover at the increment. Each row has two warm-ups and 40
measured changes. These are client round trips, not editor timings or a
corpus-wide bound.

| File | Input | Mode | Edit → diagnostic p95 | Hover p95 |
| --- | --- | --- | ---: | ---: |
| `shared.clj` | None | parallel | 3.328 ms | 0.369 ms |
| `shared.clj` | None | standalone | 3.343 ms | 0.374 ms |
| `shared.clj` | Malli contract | parallel | 3.691 ms | 0.397 ms |
| `shared.clj` | Malli contract | standalone | 3.566 ms | 0.137 ms |
| `runtime.clj` | None | parallel | 6.316 ms | 0.087 ms |
| `runtime.clj` | None | standalone | 6.654 ms | 0.286 ms |

To reproduce, use the corpus test above. For the opt-in pair, place this
comment directly before `position->row-col` in **both** copies of
`clojure_lsp/shared.clj`:

```clojure
; cljsound-input [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] :any]
```

## M3 corpus reevaluation

M3 adds map and vector destructuring in `let`, `defn`/`defn-`, `when-let`,
`when-some`, `if-let`, `if-some`, and `loop`; lowers `when`, `when-not`,
`if-not`, `when-some`, `and`, `or`, and multi-arity `defn`/`defn-`; and reads
native Malli schemas directly from `{:malli/schema ...}` attr-maps, symbol
metadata, and `(m/=> ...)` declarations (supporting both closed and open maps,
optional fields, and `:any` parameters).

All 75 unmodified files in the pinned `clojure-lsp` and `leanfran` corpora, as
well as all 49 `.clj` files in [`clojure/clojure` `src/clj`](https://github.com/clojure/clojure/tree/979233bb1047b8ffa3979024c97d02aa4c289e3a/src/clj)
(124 files total), produce **0 diagnostics** in both `parallel` and `standalone`
modes.

| Corpus and input | Files | Parallel diagnostics, original → mutant | Standalone diagnostics, original → mutant | Exact typed target hovers, original → mutant |
| --- | ---: | ---: | ---: | ---: |
| clojure-lsp, unchanged inputs | 68 | 0 → 0 | 0 → 0 | 0 → 0 |
| clojure-lsp, `{:malli/schema ...}` attr-map | 68 | 0 → 1 | 0 → 1 | 4 → 3 |
| clojure-lsp, `{:malli/schema ...}` + `[{:keys [line character]}]` | 68 | 0 → 1 | 0 → 1 | 2 → 1 |
| clojure-lsp, `(m/=> position->row-col ...)` | 68 | 0 → 1 | 0 → 1 | 4 → 3 |
| leanfran | 7 | 0 → 0 | 0 → 1 | 0 → 0 |

In the destructured `position->row-col` variant (`[{:keys [lin character]}]`),
there are two syntactic `inc` calls and zero explicit keyword-lookup calls;
`cljsound` reports a definite type error on `(inc lin)` under the Malli input
contract in both `parallel` and `standalone` modes while keeping `(inc character)`
typed as `Int64`.

### Call reach

Each cell shows syntactic candidates / calls resolved by M3 / inferred result
types on the unedited corpus **without** Malli contracts. Compared with M2,
resolved calls increased by **+75.2%** on `clojure-lsp` (246 → 431) and
**+63.4%** on `leanfran` (82 → 134). All `unsupported-destructuring: let`
blockers (108 in `clojure-lsp`, 78 in `leanfran`), `unsupported-defn` blockers
(59 in `clojure-lsp`), and `when`/`when-not`/`if-not`/`and`/`or` blockers were
eliminated. Exact typed expression hovers outside this call set rose from 93 to
111 in `clojure-lsp` and from 13 to 15 in `leanfran`.

| Call | clojure-lsp | leanfran |
| --- | ---: | ---: |
| `get` | 76 / 23 / 0 | 11 / 1 / 0 |
| `inc` | 46 / 21 / 0 | 10 / 8 / 0 |
| `some?` | 4 / 3 / 0 | 4 / 3 / 0 |
| Keyword lookup | 972 / 177 / 0 | 96 / 16 / 0 |
| `first` | 74 / 42 / 0 | 94 / 21 / 0 |
| `rest` | 12 / 5 / 0 | 13 / 4 / 0 |
| `next` | 3 / 3 / 0 | 5 / 4 / 0 |
| `count` | 91 / 37 / 0 | 73 / 20 / 0 |
| `assoc` | 141 / 33 / 0 | 16 / 9 / 0 |
| `conj` | 86 / 11 / 0 | 21 / 12 / 0 |
| `+` | 31 / 17 / 0 | 14 / 4 / 0 |
| `-` | 24 / 14 / 0 | 11 / 4 / 0 |
| `*` | 9 / 3 / 0 | 6 / 2 / 0 |
| `<` | 14 / 8 / 0 | 24 / 19 / 0 |
| `<=` | 13 / 10 / 0 | 7 / 1 / 0 |
| `>` | 23 / 17 / 0 | 1 / 1 / 0 |
| `>=` | 8 / 7 / 0 | 6 / 4 / 0 |
| `==` | 0 / 0 / 0 | 4 / 1 / 0 |
| **Total** | **1,627 / 431 / 0** | **416 / 134 / 0** |

The largest remaining blockers without project-level schemas are unknown
external inputs (297 / 98), threading macros (`->>`: 138, `->`: 41, `cond->`:
79 in `clojure-lsp`), `defmethod` (82 in `clojure-lsp`), and `case` (31 / 49).

### Project-wide CLI timings

Measured with the release binary (`cljsound check <dir> --mode <mode> --output json`,
1 warm-up + median of 5 runs on Linux x86-64):

| Repository | Scope | Files | Diagnostics (parallel / standalone) | Median (parallel) | Median (standalone) |
| --- | --- | ---: | --- | ---: | ---: |
| `clojure-lsp` | `lib/src` (`8633c3d8`) | 68 | 0 / 0 | 115.4 ms | 94.5 ms |
| `clojure/clojure` | `src/clj` (`979233bb`) | 49 | 0 / 0 | 95.5 ms | 100.4 ms |
| `leanfran` | `langs/Clojure/src/leanfran` (`e10704ff`) | 7 | 0 / 0 | 36.6 ms | 41.0 ms |

## Current corpus evaluation

Measured against the pinned `clojure-lsp` (`8633c3d8`), `clojure/clojure` (`979233bb`),
and `leanfran` (`e10704ff`) sources, with the reproduction steps above.

All 124 unmodified files across `clojure-lsp` (68 files), `clojure/clojure`
(49 files), and `leanfran` (7 files) parse and produce **0 diagnostics** in both
`parallel` and `standalone` modes.

The injected `:line` → `:lin` fault in `clojure_lsp.shared/position->row-col`
yields one definite type error on the mutated `inc` under the closed-map input
contract `[:map {:closed true} [:line :int] [:character :int]]`, in both modes,
whether the contract is a `{:malli/schema ...}` attr-map, a `(malli.core/=> ...)`
declaration, or an attr-map with destructured `[{:keys [lin character]}]`. The
unmutated variants produce no diagnostics.

### Call reach

Each cell shows syntactic candidates / resolved calls / inferred result types
without Malli contracts. The resolver reaches **1,686 / 3,215** calls (52.4%),
including **1,166 / 2,348** (49.7%) in `clojure-lsp` and **520 / 867** (60.0%)
in `leanfran`. For `get`, `inc`, `some?`, keyword lookup, `first`, `rest`, `next`,
`count`, `assoc`, `conj`, `+`, `-`, `*`, `<`, `<=`, `>`, `>=`, and `==`, the counts are **903 / 1,627** and **239 / 416**.

A resolved call has a modeled operation at its source span. Its input types can
still be unknown. The two inferred call results are `conj` and `identity` in
`leanfran`. Other expressions have 303 exact typed hovers in `clojure-lsp` and
32 in `leanfran`. Inspecting arguments of an unsupported call can resolve
nested operations without crediting the outer call. For example, the corpus
uses of `mapv` and `reduce` fall outside the supported literal-vector patterns.

| Call | clojure-lsp | leanfran |
| --- | ---: | ---: |
| `*` | 9 / 5 / 0 | 6 / 2 / 0 |
| `+` | 31 / 21 / 0 | 14 / 4 / 0 |
| `-` | 24 / 18 / 0 | 11 / 5 / 0 |
| `<` | 14 / 13 / 0 | 24 / 20 / 0 |
| `<=` | 13 / 13 / 0 | 7 / 4 / 0 |
| `==` | 0 / 0 / 0 | 4 / 1 / 0 |
| `>` | 23 / 21 / 0 | 1 / 1 / 0 |
| `>=` | 8 / 8 / 0 | 6 / 5 / 0 |
| `assoc` | 141 / 90 / 0 | 16 / 11 / 0 |
| `boolean` | 18 / 17 / 0 | 1 / 0 / 0 |
| `boolean?` | 2 / 2 / 0 | 5 / 4 / 0 |
| `coll?` | 18 / 13 / 0 | 0 / 0 / 0 |
| `conj` | 86 / 66 / 0 | 21 / 15 / 1 |
| `contains?` | 91 / 8 / 0 | 19 / 2 / 0 |
| `count` | 91 / 72 / 0 | 73 / 50 / 0 |
| `dec` | 75 / 41 / 0 | 14 / 9 / 0 |
| `empty?` | 14 / 12 / 0 | 14 / 13 / 0 |
| `first` | 74 / 44 / 0 | 94 / 45 / 0 |
| `fnext` | 2 / 2 / 0 | 0 / 0 / 0 |
| `get` | 76 / 47 / 0 | 11 / 4 / 0 |
| `hash-map` | 1 / 1 / 0 | 0 / 0 / 0 |
| `identity` | 0 / 0 / 0 | 1 / 1 / 1 |
| `inc` | 46 / 27 / 0 | 10 / 8 / 0 |
| `int?` | 0 / 0 / 0 | 1 / 1 / 0 |
| `integer?` | 0 / 0 / 0 | 6 / 6 / 0 |
| `into` | 139 / 1 / 0 | 22 / 0 / 0 |
| Keyword lookup | 972 / 443 / 0 | 96 / 48 / 0 |
| `keyword?` | 11 / 11 / 0 | 17 / 15 / 0 |
| `last` | 27 / 16 / 0 | 3 / 2 / 0 |
| `list` | 1 / 0 / 0 | 94 / 81 / 0 |
| `map?` | 14 / 12 / 0 | 8 / 6 / 0 |
| `mapv` | 78 / 0 / 0 | 26 / 0 / 0 |
| `neg?` | 2 / 1 / 0 | 12 / 7 / 0 |
| `next` | 3 / 3 / 0 | 5 / 5 / 0 |
| `nnext` | 1 / 1 / 0 | 2 / 2 / 0 |
| `number?` | 4 / 3 / 0 | 3 / 2 / 0 |
| `pos?` | 2 / 2 / 0 | 6 / 4 / 0 |
| `reduce` | 73 / 0 / 0 | 11 / 0 / 0 |
| `rest` | 12 / 8 / 0 | 13 / 8 / 0 |
| `second` | 7 / 5 / 0 | 43 / 11 / 0 |
| `seq` | 90 / 72 / 0 | 30 / 27 / 0 |
| `seq?` | 4 / 4 / 0 | 29 / 27 / 0 |
| `some?` | 4 / 4 / 0 | 4 / 3 / 0 |
| `string?` | 13 / 10 / 0 | 12 / 8 / 0 |
| `true?` | 0 / 0 / 0 | 1 / 1 / 0 |
| `vec` | 18 / 16 / 0 | 26 / 13 / 0 |
| `vector` | 2 / 2 / 0 | 0 / 0 / 0 |
| `vector?` | 7 / 5 / 0 | 20 / 17 / 0 |
| `zero?` | 7 / 6 / 0 | 25 / 22 / 0 |
| **Total** | **2,348 / 1,166 / 0** | **867 / 520 / 2** |

### Project-wide CLI timings

Measured at `0ef911e` with the release binary (`cljsound check <dir> --mode <mode> --output json`,
1 warm-up + median of 5 runs on Linux x86-64):

| Repository | Scope | Files | Diagnostics (parallel / standalone) | Median (parallel) | Median (standalone) |
| --- | --- | ---: | --- | ---: | ---: |
| `clojure-lsp` | `lib/src` (`8633c3d8`) | 68 | 0 / 0 | 249.1 ms | 251.1 ms |
| `clojure/clojure` | `src/clj` (`979233bb`) | 49 | 0 / 0 | 240.3 ms | 242.3 ms |
| `leanfran` | `langs/Clojure/src/leanfran` (`e10704ff`) | 7 | 0 / 0 | 64.1 ms | 64.1 ms |
