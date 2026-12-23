//! Static type checking, LSP diagnostics, and TypeScript 7.1 content mapping for Clojure.
//!
//! `cljsound` lowers Clojure (`.clj` / `.cljc`) syntax trees into a core expression calculus
//! whose type checker is proven sound in Lean 4 and compiled to Rust via `leanfran`. It also
//! projects ClojureScript (`.cljs` / `.cljc`) interop forms to virtual TypeScript for
//! `tsc --runExternalCode`.
//!
//! ## Main Entry Points
//!
//! - [`check::check_paths`] and [`check::check_file`]: batch file and directory checking with
//!   workspace-wide Malli contract indexing and SARIF / JSON / text formatting helpers.
//! - [`document::Document`]: in-memory buffer analysis, incremental UTF-16 change application,
//!   diagnostics, and type hover queries.
//! - [`lsp::serve`]: Language Server Protocol server over stdio JSON-RPC.
//! - [`content_mapper::serve`]: TypeScript 7.1 Content Mapper server over stdio JSON-RPC.
//!
//! Low-level lowering and Lean-generated modules ([`checker`], [`parse`], [`position`], and
//! [`resolve`]) are exposed for integration tests and tooling inspection rather than as a stable
//! semver library surface.

/// Batch path discovery, workspace checking, and text / SARIF diagnostic formatting.
pub mod check;
/// Internal `leanfran`-generated Rust bindings for the verified Lean 4 checker (`Cljsound.Api`).
///
/// Types and generated identifiers in this module reflect the internal Lean representation and
/// may change across minor or patch releases without notice.
pub mod checker;
/// TypeScript 7.1 Content Mapper protocol server and ClojureScript-to-TS/TSX projection.
pub mod content_mapper;
/// Single-document diagnostics, hover queries, and diagnostic mode configuration.
pub mod document;
mod framing;
/// Language Server Protocol server over stdio JSON-RPC.
pub mod lsp;
/// Tree-sitter Clojure parser construction and UTF-8 source wrapper.
pub mod parse;
/// UTF-8 byte offset to 0-based UTF-16 line/character conversion utilities.
pub mod position;
/// Clojure CST lowering, namespace resolution, and Malli / Clantic contract extraction.
pub mod resolve;
