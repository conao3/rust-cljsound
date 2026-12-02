use std::collections::{HashMap, hash_map::Entry};
use std::io::{self, BufRead, Write};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::document::{Document, Mode};
use crate::framing;
use crate::position::Position;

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
    range: Option<Value>,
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
    let mut documents = HashMap::<String, Document>::new();
    while let Some(message) = framing::read(&mut input)? {
        let id = message.get("id");
        let params = || message.get("params").cloned().unwrap_or(Value::Null);
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if method == "exit" && id.is_none() {
            return Ok(state == State::Shutdown);
        }
        if let Some(id) = id {
            let response = match (state, method) {
                (State::Starting, "initialize") => {
                    if let Some(option) = message.pointer("/params/initializationOptions/mode")
                        && let Ok(new_mode) = serde_json::from_value(option.clone())
                    {
                        mode = new_mode;
                    }
                    state = State::Running;
                    success(
                        id,
                        json!({
                            "capabilities": {
                                "positionEncoding": "utf-16",
                                "textDocumentSync": {"openClose": true, "change": 1, "save": true},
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
                        if let Entry::Vacant(slot) = documents.entry(uri) {
                            let checked = Document::check(doc.text, doc.document.version)?;
                            publish(&mut output, slot.key(), Some(&checked), mode)?;
                            slot.insert(checked);
                        }
                    }
                }
                "textDocument/didChange" => {
                    if let Ok(event) = serde_json::from_value::<DidChange>(params()) {
                        let VersionedDocument { uri, version } = event.text_document;
                        if let Some(doc) = documents.get_mut(&uri)
                            && version > doc.version
                            && event
                                .content_changes
                                .iter()
                                .all(|change| change.range.is_none())
                            && let Some(change) = event.content_changes.into_iter().last()
                        {
                            *doc = Document::check(change.text, version)?;
                            publish(&mut output, &uri, Some(doc), mode)?;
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
                            publish(&mut output, &uri, None, mode)?;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(state == State::Shutdown)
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

fn success(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
