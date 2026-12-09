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

pub fn collect_paths(inputs: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let default = [PathBuf::from(".")];
    let roots = if inputs.is_empty() {
        &default[..]
    } else {
        inputs
    };
    let mut files = Vec::new();
    for root in roots {
        let meta = fs::metadata(root)?;
        if meta.is_file() {
            files.push(root.clone());
        } else if meta.is_dir() {
            walk_dir(root, &mut files)?;
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn walk_dir(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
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
    let doc = Document::check(fs::read_to_string(path)?, 0)?;
    Ok(doc.diagnostics(mode))
}

pub fn check_paths(inputs: &[PathBuf], mode: Mode) -> io::Result<Vec<FileDiagnostic>> {
    let files = collect_paths(inputs)?;
    let mut sources = Vec::with_capacity(files.len());
    let mut workspace = WorkspaceContracts::new();
    let mut parser = clojure_parser().map_err(io::Error::other)?;
    for path in files {
        let text = fs::read_to_string(&path)?;
        if let Some(parsed) = ParsedSource::parse(&mut parser, &text)
            && let Some((ns, contracts)) = resolve::extract_namespace_contracts(&parsed)
        {
            workspace.merge_namespace(ns, contracts);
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
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut trimmed = raw.as_str();
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    trimmed.to_owned()
}

fn sarif_uri(path: &str) -> String {
    let encoded = path.replace('%', "%25").replace(' ', "%20");
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        encoded
    }
}
