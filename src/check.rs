use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::document::{Diagnostic, Document, Mode};
use crate::parse::{ParsedSource, clojure_parser};
use crate::resolve::{self, WorkspaceContracts};

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".cpcache",
    ".clj-kondo",
    ".lsp",
    ".shadow-cljs",
    ".calva",
    ".lake",
    ".leanfran",
    "target",
    "node_modules",
];

#[derive(Debug, Serialize)]
pub struct FileDiagnostic {
    pub path: String,
    #[serde(flatten)]
    pub diagnostic: Diagnostic,
}

fn io_error_with_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

pub fn collect_paths(inputs: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let default = [PathBuf::from(".")];
    let roots = if inputs.is_empty() {
        &default[..]
    } else {
        inputs
    };
    let mut raw_files = Vec::new();
    for root in roots {
        let meta = fs::metadata(root).map_err(|error| io_error_with_path(root, error))?;
        if meta.is_file() {
            raw_files.push(root.clone());
        } else if meta.is_dir() {
            walk_dir(root, &mut raw_files)?;
        } else {
            return Err(io_error_with_path(
                root,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "not a regular file or directory",
                ),
            ));
        }
    }
    let mut candidates: Vec<(String, PathBuf)> = raw_files
        .into_iter()
        .map(|path| (normalize_path(&path), path))
        .collect();
    candidates.sort_by(|(a_norm, _), (b_norm, _)| a_norm.cmp(b_norm));
    let mut seen = HashSet::new();
    let mut files = Vec::with_capacity(candidates.len());
    for (norm, path) in candidates {
        let dedup_key = fs::canonicalize(&path).unwrap_or_else(|_| PathBuf::from(&norm));
        if seen.insert(dedup_key) {
            files.push(PathBuf::from(norm));
        }
    }
    Ok(files)
}

fn walk_dir(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir).map_err(|error| io_error_with_path(dir, error))? {
        let entry = entry.map_err(|error| io_error_with_path(dir, error))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| io_error_with_path(&path, error))?;
        if file_type.is_dir() {
            let skip = entry
                .file_name()
                .to_str()
                .is_some_and(|name| IGNORED_DIRS.contains(&name));
            if !skip {
                walk_dir(&path, files)?;
            }
        } else if file_type.is_file() && is_clojure_source(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn is_clojure_source(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "clj" | "cljc"))
}

pub fn check_file(path: &Path, mode: Mode) -> io::Result<Vec<Diagnostic>> {
    let text = fs::read_to_string(path).map_err(|error| io_error_with_path(path, error))?;
    let mut parser = clojure_parser().map_err(io::Error::other)?;
    if let Some(parsed) = ParsedSource::parse(&mut parser, &text)
        && parsed.root().has_error()
    {
        eprintln!(
            "cljsound: warning: {}: syntax error, some forms were not checked",
            normalize_path(path)
        );
    }
    let doc = Document::check(text, 0)?;
    Ok(doc.diagnostics(mode))
}

pub fn check_paths(inputs: &[PathBuf], mode: Mode) -> io::Result<Vec<FileDiagnostic>> {
    let files = collect_paths(inputs)?;
    if files.is_empty() {
        eprintln!("cljsound: warning: no .clj or .cljc files found");
        return Ok(Vec::new());
    }
    let mut sources = Vec::with_capacity(files.len());
    let mut workspace = WorkspaceContracts::new();
    let mut parser = clojure_parser().map_err(io::Error::other)?;
    for path in files {
        let text = fs::read_to_string(&path).map_err(|error| io_error_with_path(&path, error))?;
        if let Some(parsed) = ParsedSource::parse(&mut parser, &text) {
            if parsed.root().has_error() {
                eprintln!(
                    "cljsound: warning: {}: syntax error, some forms were not checked",
                    normalize_path(&path)
                );
            }
            if let Some((ns, contracts)) = resolve::extract_namespace_contracts(&parsed) {
                workspace.merge_namespace(ns, contracts);
            }
        }
        sources.push((path, text));
    }
    let mut all = Vec::new();
    for (path, text) in sources {
        let doc = Document::check_with_contracts(text, 0, &workspace)?;
        let diagnostics = doc.diagnostics(mode);
        let display = normalize_path(&path);
        for diagnostic in diagnostics {
            all.push(FileDiagnostic {
                path: display.clone(),
                diagnostic,
            });
        }
    }
    Ok(all)
}

pub fn format_text_line(path: &str, diag: &Diagnostic) -> String {
    format!(
        "{}:{}:{}: {} [{}]: {}",
        path,
        diag.range.start.line + 1,
        diag.range.start.character + 1,
        if diag.severity == 1 {
            "error"
        } else {
            "warning"
        },
        diag.code,
        diag.message
    )
}

pub fn to_sarif(diagnostics: &[FileDiagnostic]) -> Value {
    let rules = vec![
        json!({
            "id": "definite-type-error",
            "name": "DefiniteTypeError",
            "shortDescription": {
                "text": "Definite Clojure type error"
            },
            "fullDescription": {
                "text": "Every modeled execution path reaching this call fails with a type or arity error."
            },
            "helpUri": "https://github.com/conao3/rust-cljsound#proof-scope",
            "defaultConfiguration": {
                "level": "error"
            }
        }),
        json!({
            "id": "possible-type-error",
            "name": "PossibleTypeError",
            "shortDescription": {
                "text": "Possible Clojure type error"
            },
            "fullDescription": {
                "text": "At least one modeled branch reaching this call can fail with a type error."
            },
            "helpUri": "https://github.com/conao3/rust-cljsound#proof-scope",
            "defaultConfiguration": {
                "level": "warning"
            }
        }),
    ];
    let results: Vec<Value> = diagnostics
        .iter()
        .map(|item| {
            let diag = &item.diagnostic;
            let level = if diag.severity == 1 {
                "error"
            } else {
                "warning"
            };
            json!({
                "ruleId": diag.code,
                "level": level,
                "message": {
                    "text": diag.message
                },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": {
                            "uri": sarif_uri(&item.path)
                        },
                        "region": {
                            "startLine": diag.range.start.line + 1,
                            "startColumn": diag.range.start.character + 1,
                            "endLine": diag.range.end.line + 1,
                            "endColumn": diag.range.end.character + 1
                        }
                    }
                }]
            })
        })
        .collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "columnKind": "utf16CodeUnits",
            "tool": {
                "driver": {
                    "name": "cljsound",
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": "https://github.com/conao3/rust-cljsound",
                    "rules": rules
                }
            },
            "results": results
        }]
    })
}

pub fn normalize_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    let raw = raw.replace('\\', "/");
    let mut trimmed: &str = &raw;
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    trimmed.to_owned()
}

pub fn sarif_uri(path: &str) -> String {
    let bytes = path.as_bytes();
    let is_win_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\');
    if is_win_drive {
        let mut uri = format!("file:///{}:", char::from(bytes[0]));
        for &byte in &bytes[2..] {
            let byte = if byte == b'\\' { b'/' } else { byte };
            if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') {
                uri.push(char::from(byte));
            } else {
                write!(uri, "%{byte:02X}").expect("writing to a String cannot fail");
            }
        }
        return uri;
    }
    let mut uri = if path.starts_with('/') {
        String::from("file://")
    } else {
        String::new()
    };
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') {
            uri.push(char::from(byte));
        } else {
            write!(uri, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    uri
}
