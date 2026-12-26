use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;
use crate::document::{Document, Mode};
use crate::framing;
use crate::parse::{ParsedSource, clojure_parser};
use crate::position::{Lines, Position, Range};
use crate::resolve::{self, ContractSpec, WorkspaceContracts};

type FileContracts = (String, HashMap<String, ContractSpec>);

const MAX_INDEXED_FILES: usize = 2_000;
const MAX_INDEXED_FILE_BYTES: u64 = 4 * 1024 * 1024;
const LOG_WARNING: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Starting,
    Running,
    Shutdown,
}

#[derive(Deserialize)]
struct TextDocument {
    uri: String,
}

#[derive(Deserialize)]
struct VersionedDocument {
    uri: String,
    version: i32,
}

#[derive(Deserialize)]
struct OpenDocument {
    #[serde(flatten)]
    document: VersionedDocument,
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocumentEvent<T> {
    text_document: T,
}

#[derive(Deserialize)]
struct ContentChange {
    text: String,
    range: Option<Range>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DidChange {
    text_document: VersionedDocument,
    content_changes: Vec<ContentChange>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HoverParams {
    text_document: TextDocument,
    position: Position,
}

pub fn serve(mut input: impl BufRead, mut output: impl Write, mut mode: Mode) -> io::Result<bool> {
    let mut state = State::Starting;
    let mut plaintext_hover = false;
    let mut documents = HashMap::<String, Document>::new();
    // The version of the refused change that each out-of-sync buffer is missing.
    let mut refused = HashMap::<String, i32>::new();
    let mut file_contracts = HashMap::<String, FileContracts>::new();
    let mut workspace = WorkspaceContracts::new();
    while let Some(frame) = framing::read(&mut input)? {
        let message = match frame {
            Ok(message) => message,
            Err(_) => {
                framing::write(&mut output, &failure(&Value::Null, -32700, "Parse error"))?;
                continue;
            }
        };
        let Some(object) = message.as_object() else {
            framing::write(
                &mut output,
                &failure(&Value::Null, -32600, "Invalid Request"),
            )?;
            continue;
        };
        let id = object.get("id");
        let params = || object.get("params").cloned().unwrap_or(Value::Null);
        let method_opt = object.get("method");
        let method = match method_opt {
            Some(Value::String(m)) => m.as_str(),
            None if id.is_some() => {
                // Ignore client responses to server-originated requests.
                continue;
            }
            _ => {
                let err_id = id.unwrap_or(&Value::Null);
                framing::write(&mut output, &failure(err_id, -32600, "Invalid Request"))?;
                continue;
            }
        };
        if method == "exit" && id.is_none() {
            return Ok(state == State::Shutdown);
        }
        if let Some(id) = id {
            let response = match (state, method) {
                (State::Starting, "initialize") => {
                    if let Some(option) = message.pointer("/params/initializationOptions/mode") {
                        match serde_json::from_value(option.clone()) {
                            Ok(new_mode) => mode = new_mode,
                            Err(_) => {
                                log_message(
                                    &mut output,
                                    LOG_WARNING,
                                    &format!(
                                        "cljsound: invalid initializationOptions.mode {option}; expected \"parallel\" or \"standalone\", keeping default mode"
                                    ),
                                )?;
                            }
                        }
                    }
                    plaintext_hover = lacks_markdown_hover(&message);
                    let roots = workspace_roots(&message);
                    if !roots.is_empty() {
                        let mut remaining_budget = MAX_INDEXED_FILES;
                        for root in &roots {
                            index_workspace_root(
                                root,
                                &mut file_contracts,
                                &mut remaining_budget,
                                &mut output,
                            )?;
                        }
                        workspace = WorkspaceContracts::from_entries(file_contracts.values());
                    }
                    state = State::Running;
                    success(
                        id,
                        json!({
                            "capabilities": {
                                "positionEncoding": "utf-16",
                                "textDocumentSync": {"openClose": true, "change": 2, "save": true},
                                "hoverProvider": true
                            },
                            "serverInfo": {"name": "cljsound", "version": env!("CARGO_PKG_VERSION")}
                        }),
                    )
                }
                (State::Starting, _) => failure(id, -32002, "Server not initialized"),
                (State::Shutdown, _) => failure(id, -32600, "Server is shut down"),
                (State::Running, "initialize") => failure(id, -32600, "Server already initialized"),
                (State::Running, "shutdown") => {
                    state = State::Shutdown;
                    success(id, Value::Null)
                }
                (State::Running, "textDocument/hover") => {
                    match serde_json::from_value::<HoverParams>(params()) {
                        Ok(hover) => success(
                            id,
                            json!(
                                documents
                                    .get(&hover.text_document.uri)
                                    .and_then(|doc| doc.hover(hover.position))
                                    .map(|hover| if plaintext_hover {
                                        hover.into_plaintext()
                                    } else {
                                        hover
                                    })
                            ),
                        ),
                        Err(_) => failure(id, -32602, "Invalid hover parameters"),
                    }
                }
                (State::Running, _) => failure(id, -32601, "Method not found"),
            };
            framing::write(&mut output, &response)?;
        } else if state == State::Running {
            match method {
                "textDocument/didOpen" => {
                    if let Ok(event) =
                        serde_json::from_value::<DocumentEvent<OpenDocument>>(params())
                    {
                        let doc = event.text_document;
                        let uri = doc.document.uri;
                        let changed = update_uri_contracts(&uri, &doc.text, &mut file_contracts);
                        if changed {
                            workspace = WorkspaceContracts::from_entries(file_contracts.values());
                        }
                        match Document::check_with_contracts(
                            doc.text,
                            doc.document.version,
                            &workspace,
                        ) {
                            Ok(checked) => {
                                publish(&mut output, &uri, Some(&checked), mode)?;
                                refused.remove(&uri);
                                documents.insert(uri.clone(), checked);
                            }
                            Err(err) => {
                                log_message(
                                    &mut output,
                                    LOG_WARNING,
                                    &format!("cljsound: failed to check {uri}: {err}"),
                                )?;
                                publish(&mut output, &uri, None, mode)?;
                            }
                        }
                        if changed {
                            republish_others(
                                &mut documents,
                                &refused,
                                &uri,
                                &workspace,
                                &mut output,
                                mode,
                            )?;
                        }
                    }
                }
                "textDocument/didChange" => {
                    if let Ok(event) = serde_json::from_value::<DidChange>(params()) {
                        let VersionedDocument { uri, version } = event.text_document;
                        let mut changes = event.content_changes;
                        if let Some(doc) = documents.get_mut(&uri) {
                            if version <= doc.version {
                                log_message(
                                    &mut output,
                                    LOG_WARNING,
                                    &format!(
                                        "cljsound: ignoring out-of-order didChange for {uri} (version {version} <= {})",
                                        doc.version
                                    ),
                                )?;
                            } else if refused.get(&uri).is_some_and(|missed| version > *missed)
                                && !keep_from_full_text(&mut changes)
                            {
                                // The base text of these edits is unknown. Diagnostics stay
                                // cleared until the client sends the full text.
                            } else if let Some(text) = apply_changes(doc.text(), changes) {
                                let changed =
                                    update_uri_contracts(&uri, &text, &mut file_contracts);
                                if changed {
                                    workspace =
                                        WorkspaceContracts::from_entries(file_contracts.values());
                                }
                                match Document::check_with_contracts(text, version, &workspace) {
                                    Ok(checked) => {
                                        *doc = checked;
                                        refused.remove(&uri);
                                        publish(&mut output, &uri, Some(doc), mode)?;
                                    }
                                    Err(err) => {
                                        log_message(
                                            &mut output,
                                            LOG_WARNING,
                                            &format!("cljsound: failed to check {uri}: {err}"),
                                        )?;
                                        publish(&mut output, &uri, None, mode)?;
                                    }
                                }
                                if changed {
                                    republish_others(
                                        &mut documents,
                                        &refused,
                                        &uri,
                                        &workspace,
                                        &mut output,
                                        mode,
                                    )?;
                                }
                            } else {
                                log_message(
                                    &mut output,
                                    LOG_WARNING,
                                    &format!(
                                        "cljsound: rejected invalid didChange range for {uri} at version {version}; clearing stale diagnostics"
                                    ),
                                )?;
                                refused.entry(uri.clone()).or_insert(version);
                                publish(&mut output, &uri, None, mode)?;
                            }
                        }
                    }
                }
                "textDocument/didSave" => {
                    // The checked version already holds the current full text.
                }
                "textDocument/didClose" => {
                    if let Ok(event) =
                        serde_json::from_value::<DocumentEvent<TextDocument>>(params())
                    {
                        let uri = event.text_document.uri;
                        if documents.remove(&uri).is_some() {
                            refused.remove(&uri);
                            publish(&mut output, &uri, None, mode)?;
                            let changed = refresh_closed_uri_contracts(&uri, &mut file_contracts);
                            if changed {
                                workspace =
                                    WorkspaceContracts::from_entries(file_contracts.values());
                                republish_others(
                                    &mut documents,
                                    &refused,
                                    &uri,
                                    &workspace,
                                    &mut output,
                                    mode,
                                )?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(state == State::Shutdown)
}

/// Drops the edits before the last full-text change, or reports that there is none.
fn keep_from_full_text(changes: &mut Vec<ContentChange>) -> bool {
    let Some(index) = changes.iter().rposition(|change| change.range.is_none()) else {
        return false;
    };
    changes.drain(..index);
    true
}

fn apply_changes(source: &str, changes: Vec<ContentChange>) -> Option<String> {
    if changes.is_empty() {
        return Some(source.to_owned());
    }
    // Every range is relative to the result of the preceding edit. Keep all
    // edits local until the entire notification has been validated.
    let mut updated = None;
    for change in changes {
        if let Some(range) = change.range {
            if (range.start.line, range.start.character) > (range.end.line, range.end.character) {
                return None;
            }
            let text = updated.get_or_insert_with(|| source.to_owned());
            let lines = Lines::new(text);
            let start = lines.offset(text, range.start)?;
            let end = lines.offset(text, range.end)?;
            text.replace_range(start..end, &change.text);
        } else {
            updated = Some(change.text);
        }
    }
    updated
}

fn extract_contracts(text: &str) -> Option<FileContracts> {
    let mut parser = clojure_parser().ok()?;
    let parsed = ParsedSource::parse(&mut parser, text)?;
    resolve::extract_namespace_contracts(&parsed)
}

fn update_uri_contracts(
    uri: &str,
    text: &str,
    file_contracts: &mut HashMap<String, FileContracts>,
) -> bool {
    let key = canonical_uri_key(uri);
    let next = extract_contracts(text);
    let prev = file_contracts.get(&key);
    if prev == next.as_ref() {
        return false;
    }
    match next {
        Some(entry) => {
            file_contracts.insert(key, entry);
        }
        None => {
            file_contracts.remove(&key);
        }
    }
    true
}

fn refresh_closed_uri_contracts(
    uri: &str,
    file_contracts: &mut HashMap<String, FileContracts>,
) -> bool {
    let key = canonical_uri_key(uri);
    let next = uri_to_path(uri)
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| extract_contracts(&text));
    if file_contracts.get(&key) == next.as_ref() {
        return false;
    }
    match next {
        Some(entry) => {
            file_contracts.insert(key, entry);
        }
        None => {
            file_contracts.remove(&key);
        }
    }
    true
}

fn republish_others(
    documents: &mut HashMap<String, Document>,
    refused: &HashMap<String, i32>,
    skip_uri: &str,
    workspace: &WorkspaceContracts,
    output: &mut impl Write,
    mode: Mode,
) -> io::Result<()> {
    let mut uris: Vec<String> = documents
        .keys()
        .filter(|uri| uri.as_str() != skip_uri && !refused.contains_key(*uri))
        .cloned()
        .collect();
    uris.sort();
    for uri in uris {
        if let Some(doc) = documents.get_mut(&uri) {
            let text = doc.text().to_owned();
            let version = doc.version;
            match Document::check_with_contracts(text, version, workspace) {
                Ok(checked) => {
                    *doc = checked;
                    publish(output, &uri, Some(doc), mode)?;
                }
                Err(err) => {
                    log_message(
                        output,
                        LOG_WARNING,
                        &format!("cljsound: failed to recheck {uri}: {err}"),
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Whether the client lists its hover formats and Markdown is not one of them.
fn lacks_markdown_hover(message: &Value) -> bool {
    message
        .pointer("/params/capabilities/textDocument/hover/contentFormat")
        .and_then(Value::as_array)
        .is_some_and(|formats| !formats.iter().any(|format| format == "markdown"))
}

fn workspace_roots(message: &Value) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(folders) = message
        .pointer("/params/workspaceFolders")
        .and_then(Value::as_array)
    {
        for folder in folders {
            if let Some(uri) = folder.get("uri").and_then(Value::as_str)
                && let Some(path) = uri_to_path(uri).filter(|path| path.is_dir())
            {
                roots.push(path);
            }
        }
    }
    if roots.is_empty()
        && let Some(uri) = message.pointer("/params/rootUri").and_then(Value::as_str)
        && let Some(path) = uri_to_path(uri).filter(|path| path.is_dir())
    {
        roots.push(path);
    }
    roots
}

fn index_workspace_root(
    root: &Path,
    file_contracts: &mut HashMap<String, FileContracts>,
    remaining_budget: &mut usize,
    output: &mut impl Write,
) -> io::Result<()> {
    let Ok(files) = check::collect_paths(&[root.to_path_buf()]) else {
        return Ok(());
    };
    let Ok(mut parser) = clojure_parser() else {
        return Ok(());
    };
    for (idx, path) in files.iter().enumerate() {
        if *remaining_budget == 0 {
            let skipped = files.len() - idx;
            log_message(
                output,
                LOG_WARNING,
                &format!(
                    "cljsound: workspace index limit ({MAX_INDEXED_FILES} files) reached in {}; skipped {skipped} file(s)",
                    root.display()
                ),
            )?;
            break;
        }
        if let Ok(meta) = fs::metadata(path)
            && meta.len() > MAX_INDEXED_FILE_BYTES
        {
            log_message(
                output,
                LOG_WARNING,
                &format!(
                    "cljsound: skipping {} during workspace indexing ({} bytes exceeds {} MiB limit)",
                    path.display(),
                    meta.len(),
                    MAX_INDEXED_FILE_BYTES / (1024 * 1024)
                ),
            )?;
            continue;
        }
        *remaining_budget -= 1;
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                log_message(
                    output,
                    LOG_WARNING,
                    &format!(
                        "cljsound: skipping {} during workspace indexing: {error}",
                        path.display()
                    ),
                )?;
                continue;
            }
        };
        if let Some(parsed) = ParsedSource::parse(&mut parser, &text)
            && let Some(entry) = resolve::extract_namespace_contracts(&parsed)
        {
            file_contracts.insert(path_key(path), entry);
        }
    }
    Ok(())
}

fn canonical_uri_key(uri: &str) -> String {
    uri_to_path(uri)
        .map(|path| path_key(&path))
        .unwrap_or_else(|| uri.to_owned())
}

fn path_key(path: &Path) -> String {
    canonicalize_existing_ancestor(path)
        .to_string_lossy()
        .into_owned()
}

fn canonicalize_existing_ancestor(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(comp.as_os_str());
                }
            }
            _ => normalized.push(comp.as_os_str()),
        }
    }
    let mut cur = normalized.as_path();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(canon) = fs::canonicalize(cur) {
            let mut result = canon;
            for part in tail.into_iter().rev() {
                result.push(part);
            }
            return result;
        }
        let Some(name) = cur.file_name() else {
            return normalized;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return normalized;
        };
        cur = parent;
    }
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if let Some(after_localhost) = rest.strip_prefix("localhost/") {
        format!("/{after_localhost}")
    } else if rest.starts_with('/') {
        rest.to_owned()
    } else {
        return None;
    };
    let mut bytes = Vec::with_capacity(path_part.len());
    let raw = path_part.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            let hex_str = std::str::from_utf8(hex).ok()?;
            let byte = u8::from_str_radix(hex_str, 16).ok()?;
            if byte == 0 {
                return None;
            }
            bytes.push(byte);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(bytes).ok()?;
    #[cfg(windows)]
    let decoded = if decoded.len() >= 3
        && decoded.as_bytes()[0] == b'/'
        && decoded.as_bytes()[1].is_ascii_alphabetic()
        && decoded.as_bytes()[2] == b':'
    {
        decoded[1..].to_owned()
    } else {
        decoded
    };
    let path = PathBuf::from(decoded);
    path.is_absolute().then_some(path)
}

fn publish(
    output: &mut impl Write,
    uri: &str,
    doc: Option<&Document>,
    mode: Mode,
) -> io::Result<()> {
    let params = match doc {
        Some(doc) => {
            json!({"uri": uri, "version": doc.version, "diagnostics": doc.diagnostics(mode)})
        }
        None => json!({"uri": uri, "diagnostics": []}),
    };
    framing::write(
        output,
        &json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params}),
    )
}

fn log_message(output: &mut impl Write, level: u8, message: &str) -> io::Result<()> {
    framing::write(
        output,
        &json!({
            "jsonrpc": "2.0",
            "method": "window/logMessage",
            "params": {"type": level, "message": message}
        }),
    )
}

fn success(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
