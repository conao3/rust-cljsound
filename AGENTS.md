# Development

- Use English for code, tests and documentation.
- Keep the semantics, the type checker and theorems in Lean. Generate the
  Rust-callable checker and position helpers with leanfran; do not generate the
  reference evaluator. Keep parsing, name resolution, process I/O and LSP
  transport in Rust. Treat source as data; never evaluate workspace forms.
- Stage the generated `.leanfran/rust/cache/` files and `leanfran.manifest.json`
  with the Lean source changes. Run
  `nix develop --command leanfran --lang rust sync` to regenerate them.
- Pin `leanfran` and `leanfran-build` in `Cargo.toml` to the version of the
  `leanfran` input in `flake.lock`. `make check` compares them.
- For Rust-called generated functions, add a useful theorem and a leanassay
  mutation audit. The audit covers checker definitions, `Span.contains` and
  `containsByte`, which recognize exactly the offsets inside a half-open range.
  The audit uses leanassay revision `da091b2d76c449ecb2894de1e7f9650c5a2edb0f`.
- Run `nix develop --command make check` and `nix build` before landing a change.
  `make check` builds the Lean proofs with `--wfail` and runs leankeel on
  `lean/Cljsound` and the embedded Lean blocks using `leankeel.toml`.
  Run `nix develop --command make audit` for Lean changes and
  `nix develop --command make check-oracle` for oracle changes.
