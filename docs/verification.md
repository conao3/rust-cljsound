# Formal Verification and Development

## Proof scope

In Lean 4 ([Soundness.lean](../lean/Cljsound/Soundness.lean)), the soundness theorem links the type checker ([Checker.lean](../lean/Cljsound/Checker.lean)) to a reference evaluator for a pure subset of JVM Clojure 1.12.8 ([Semantics.lean](../lean/Cljsound/Semantics.lean)): whenever the checker accepts an expression with inferred type `T` (assuming its free variables satisfy their declared types), evaluating it in the model terminates without a modeled type error and produces a value of type `T`.

For example, covering `conj` on vectors and sequences means `conjValue_sound` proves that for `nil`, vectors, and sequences, the inferred type (a sequence for `nil`, or a vector/sequence with a widened union element type) always matches the model's `conj` result, so downstream checks (`first`, `count`, arithmetic) can rely on it. Unmodeled overloads such as `conj` on maps, sets, or custom collections remain unchecked rather than guessing or producing false positives. Value-dependent runtime errors (such as `Long` overflow) are distinct from type errors.

- **Verified core:** literals, local variables, closed and open keyword maps, local `let`, `if`, `some?`, `nil?`, `not`, `and`, `or`, two- and three-argument `get`, keyword lookup, map destructuring guards (`destructMap`), vectors and sequences, `first`, `rest`, `next`, `count`, `assoc` on keyword maps, `conj` on `nil`/vectors/sequences, and integer `inc`, `+`, `-`, `*`, and numeric comparisons (including unary `+`/`*` preserving `nil` and short-circuiting comparison chains).
- **Collection and predicate calls** include `last`, `seq`, and `vec` on nil, vectors, and sequences. The checker models `boolean`, `true?`, `false?`, `boolean?`, `string?`, `keyword?`, `number?`, `integer?`, `int?`, `map?`, `vector?`, `seq?`, `sequential?`, and `coll?` over the modeled values. The only modeled number type is Int64.
- **Derived calls** include `identity`, `dec`, `zero?`, `pos?`, `neg?`, `empty?`, `second`, `ffirst`, `fnext`, `nfirst`, `nnext`, `list`, `vector`, keyword `hash-map`, and `into` with an empty vector target and one source. Numeric diagnostics name the underlying primitive. Literal keyword `contains?` queries support keyword maps, literal keyword sets, nil, and vectors.
- **Higher-order calls** support `(mapv f [items ...])` for modeled unary core functions and `(reduce conj init [items ...])`. [Derived.lean](../lean/Cljsound/Derived.lean) proves membership for the keyword set representation and soundness of the folds over eagerly bound inputs. The resolver also checks arguments of known eager functions and single-arity anonymous `fn` bodies with unknown parameters. Unsupported callback results remain unchecked.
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

`make check` runs formatting (`nix fmt -- --ci`), Clippy (`-D warnings`), the Lean 4 proof build (`lake -d lean build --wfail`), generated-file drift checks (`leanfran --lang rust sync` with the `leanfran` release that `Cargo.toml` pins), Rust unit/CLI/LSP tests, and the Lean-vs-Rust parity test. It also runs leankeel on `lean/Cljsound` and the embedded Lean blocks using [leankeel.toml](../leankeel.toml).

`make audit` runs the pinned [leanassay](https://github.com/conao3/lean-leanassay/tree/da091b2d76c449ecb2894de1e7f9650c5a2edb0f) mutation audit on the Lean checker, generated embedding wrappers, and byte-span definitions. Of 436 mutants, the audit reports 285 killed, 42 equivalent, and 109 stillborn, with zero holes, untested mutants, or timeouts.

`make check-oracle` compares the Lean reference evaluator against JVM Clojure 1.12.8.
