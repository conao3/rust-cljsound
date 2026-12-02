# Development

- Use English for code, tests and documentation.
- Keep the semantics, the type checker and theorems in Lean. Generate the
  Rust-callable checker and position helpers with leanfran; do not generate the
  reference evaluator. Keep parsing, name resolution, process I/O and LSP
  transport in Rust. Treat source as data; never evaluate workspace forms.
- Stage the generated `lean/` and `.leanfran/cache/` files with the Lean source
  changes. Run `nix develop --command cargo build --locked` to regenerate them.
- For Rust-called generated functions, add a useful theorem and a leanassay
  mutation audit. The current audit covers `containsByte`, which recognizes
  exactly the offsets inside a half-open range.
- Run `nix develop --command make check` and `nix build` before landing a change.
  Run `nix develop --command make audit` for Lean changes and
  `nix develop --command make check-oracle` for oracle changes.
