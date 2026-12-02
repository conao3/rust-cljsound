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
