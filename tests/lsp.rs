use std::io::{BufRead, Cursor, Read};

use cljsound::{document::Mode, lsp};
use serde_json::{Value, json};

fn run(messages: Vec<Value>) -> (bool, Vec<Value>) {
    let input: String = messages
        .into_iter()
        .map(|msg| {
            let msg = msg.to_string();
            format!("Content-Length: {}\r\n\r\n{msg}", msg.len())
        })
        .collect();
    let mut output = Vec::new();
    let exited = lsp::serve(Cursor::new(input), &mut output, Mode::Parallel).unwrap();
    let mut output = Cursor::new(output);
    let mut responses = Vec::new();
    let mut header = String::new();
    while output.read_line(&mut header).unwrap() > 0 {
        let size = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        header.clear();
        output.read_line(&mut header).unwrap();
        assert_eq!(header, "\r\n");
        header.clear();
        let mut body = vec![0; size];
        output.read_exact(&mut body).unwrap();
        responses.push(serde_json::from_slice(&body).unwrap());
    }
    (exited, responses)
}

#[test]
fn lifecycle_publishes_only_current_version_and_clears_on_close() {
    let uri = "file:///sample.clj";
    let text = json!({"uri": uri});
    let hover = json!({"textDocument": text, "position": {"line": 0, "character": 0}});
    let (exited, responses) = run(vec![
        json!({"id": 0, "method": "textDocument/hover", "params": hover}),
        json!({"id": 1, "method": "initialize", "params": {"initializationOptions": {"mode": "standalone"}}}),
        json!({"method": "initialized", "params": {}}),
        json!({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "version": 1, "text": "(inc \"s\")"}}}),
        json!({"method": "textDocument/didChange", "params": {"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": "(inc 7)"}]}}),
        json!({"method": "textDocument/didChange", "params": {"textDocument": {"uri": uri, "version": 1}, "contentChanges": [{"text": "(inc nil)"}]}}),
        json!({"method": "textDocument/didSave", "params": {"textDocument": text}}),
        json!({"id": 2, "method": "textDocument/hover", "params": hover}),
        json!({"method": "textDocument/didClose", "params": {"textDocument": text}}),
        json!({"id": 3, "method": "textDocument/hover", "params": hover}),
        json!({"id": 4, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);
    assert_eq!(responses.len(), 8);
    assert_eq!(responses[0]["error"]["code"], -32002);
    assert_eq!(
        responses[1]["result"]["capabilities"]["positionEncoding"],
        "utf-16"
    );
    assert_eq!(responses[2]["params"]["version"], 1);
    assert_eq!(
        responses[2]["params"]["diagnostics"][0]["source"],
        "cljsound"
    );
    assert_eq!(
        responses[2]["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );
    assert_eq!(responses[3]["params"]["version"], 2);
    assert_eq!(responses[3]["params"]["diagnostics"], json!([]));
    assert_eq!(responses[4]["result"]["contents"]["value"], "Int64");
    assert_eq!(
        responses[5]["params"],
        json!({"uri": uri, "diagnostics": []})
    );
    assert!(responses[6]["result"].is_null());
    assert!(responses[7]["result"].is_null());
}
