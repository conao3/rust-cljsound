use std::io::{BufRead, Cursor, Read};

use cljsound::{document::Mode, lsp};
use serde_json::{Value, json};

fn frame(body: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

fn run_raw(input: &str) -> (bool, Vec<Value>) {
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

fn run(messages: Vec<Value>) -> (bool, Vec<Value>) {
    let input: String = messages
        .into_iter()
        .map(|msg| frame(&msg.to_string()))
        .collect();
    run_raw(&input)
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

#[test]
fn cross_file_contracts_index_workspace_and_republish_on_schema_edit() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("cljsound-lsp-ws-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src/app")).unwrap();

    let pos_path = dir.join("src/app/pos.clj");
    let caller_path = dir.join("src/app/caller.clj");
    let pos_v1 = concat!(
        "(ns app.pos)\n",
        "(defn row\n",
        "  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int]]] :int]}\n",
        "  [{:keys [line]}]\n",
        "  (inc line))\n",
    );
    let type_column = pos_v1.lines().nth(2).unwrap().find(":int").unwrap();
    let caller_src = concat!(
        "(ns app.caller (:require [app.pos :as pos]))\n",
        "(defn use-row [] (pos/row {:line 1}))\n",
    );
    fs::write(&pos_path, pos_v1).unwrap();
    fs::write(&caller_path, caller_src).unwrap();

    let root_uri = format!("file://{}", dir.display());
    let pos_uri = format!("file://{}", pos_path.display());
    let caller_uri = format!("file://{}", caller_path.display());

    let (exited, responses) = run(vec![
        json!({"id": 1, "method": "initialize", "params": {"rootUri": root_uri}}),
        json!({"method": "initialized", "params": {}}),
        json!({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": caller_uri, "version": 1, "text": caller_src}}}),
        json!({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": pos_uri, "version": 1, "text": pos_v1}}}),
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": pos_uri, "version": 2},
            "contentChanges": [edit((2, type_column), (2, type_column + 4), ":string")]
        }}),
        json!({"method": "textDocument/didClose", "params": {"textDocument": {"uri": pos_uri}}}),
        json!({"id": 2, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);

    // Collect publishDiagnostics for caller_uri in order
    let caller_publishes: Vec<_> = responses
        .iter()
        .filter(|msg| {
            msg.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
                && msg["params"]["uri"] == caller_uri
        })
        .collect();
    assert_eq!(caller_publishes.len(), 3, "{responses:?}");
    assert_eq!(caller_publishes[0]["params"]["diagnostics"], json!([]));
    assert_eq!(
        caller_publishes[1]["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );
    assert_eq!(caller_publishes[2]["params"]["diagnostics"], json!([]));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn invalid_json_body_returns_parse_error_and_keeps_serving() {
    let input = [
        frame(&json!({"id": 1, "method": "initialize", "params": {}}).to_string()),
        frame("{"),
        frame(&json!({"id": 2, "method": "shutdown"}).to_string()),
        frame(&json!({"method": "exit"}).to_string()),
    ]
    .concat();
    let (exited, responses) = run_raw(&input);
    assert!(exited);
    assert_eq!(responses.len(), 3, "{responses:?}");
    assert_eq!(responses[0]["id"], 1);
    assert!(responses[1]["id"].is_null());
    assert_eq!(responses[1]["error"]["code"], -32700);
    assert_eq!(responses[2]["id"], 2);
    assert!(responses[2]["result"].is_null());
}

#[test]
fn workspace_folders_indexes_contracts_across_all_roots() {
    use std::fs;
    let base = std::env::temp_dir().join(format!("cljsound-lsp-multiroot-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let folder1 = base.join("folder1");
    let folder2 = base.join("folder2");
    fs::create_dir_all(folder1.join("src/app")).unwrap();
    fs::create_dir_all(folder2.join("src/lib")).unwrap();

    let caller_path = folder1.join("src/app/caller.clj");
    let contract_path = folder2.join("src/lib/pos.clj");
    let caller_src = concat!(
        "(ns app.caller (:require [lib.pos :as pos]))\n",
        "(defn bad-call [] (pos/row {:line \"not-an-int\"}))\n",
    );
    let contract_src = concat!(
        "(ns lib.pos)\n",
        "(defn row\n",
        "  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int]]] :int]}\n",
        "  [{:keys [line]}]\n",
        "  (inc line))\n",
    );
    fs::write(&caller_path, caller_src).unwrap();
    fs::write(&contract_path, contract_src).unwrap();

    let folder1_uri = format!("file://{}", folder1.display());
    let folder2_uri = format!("file://{}", folder2.display());
    let caller_uri = format!("file://{}", caller_path.display());

    let (exited, responses) = run(vec![
        json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "rootUri": folder1_uri,
                "workspaceFolders": [
                    {"uri": folder1_uri, "name": "folder1"},
                    {"uri": folder2_uri, "name": "folder2"}
                ]
            }
        }),
        json!({"method": "initialized", "params": {}}),
        json!({
            "method": "textDocument/didOpen",
            "params": {"textDocument": {"uri": caller_uri, "version": 1, "text": caller_src}}
        }),
        json!({"id": 2, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);

    let caller_publishes: Vec<_> = responses
        .iter()
        .filter(|msg| {
            msg.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
                && msg["params"]["uri"] == caller_uri
        })
        .collect();
    assert_eq!(caller_publishes.len(), 1, "{responses:?}");
    let diags = caller_publishes[0]["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0]["code"], "definite-type-error");

    let _ = fs::remove_dir_all(&base);
}

fn edit(start: (usize, usize), end: (usize, usize), text: &str) -> Value {
    json!({
        "range": {
            "start": {"line": start.0, "character": start.1},
            "end": {"line": end.0, "character": end.1},
        },
        "text": text,
    })
}

#[test]
fn incremental_sync_uses_utf16_and_applies_edits_in_order() {
    let uri = "file:///sample.clj";
    let change = |version, edits: Vec<Value>| {
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": edits,
        }})
    };
    let hover = |id, line, character| {
        json!({"id": id, "method": "textDocument/hover", "params": {
            "textDocument": {"uri": uri},
            "position": {"line": line, "character": character},
        }})
    };
    let (exited, responses) = run(vec![
        json!({"id": 1, "method": "initialize", "params": {"initializationOptions": {"mode": "standalone"}}}),
        json!({"method": "textDocument/didOpen", "params": {"textDocument": {
            "uri": uri, "version": 1, "text": "(do \"😀\" (inc \"s\"))\r\n(inc 1)\r(inc 2)\n"
        }}}),
        change(
            2,
            vec![
                edit((0, 5), (0, 7), "é"),
                edit((0, 13), (0, 16), "7"),
                edit((1, 7), (2, 7), "\r\n(inc nil)"),
            ],
        ),
        hover(2, 0, 8),
        // Reject a split surrogate without keeping the first edit.
        change(
            3,
            vec![edit((2, 5), (2, 8), "\"😀\""), edit((2, 7), (2, 8), "7")],
        ),
        change(3, vec![edit((2, 8), (2, 5), "7")]),
        change(
            3,
            vec![edit((2, 0), (3, 0), "good"), edit((4, 0), (4, 0), "bad")],
        ),
        hover(3, 2, 0),
        // An invalid notification did not consume the next version.
        change(3, vec![edit((2, 5), (2, 8), "7")]),
        change(
            4,
            vec![json!({"text": "(inc 7)"}), edit((0, 5), (0, 6), "nil")],
        ),
        json!({"id": 4, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);
    assert_eq!(responses.len(), 8, "{responses:?}");
    assert_eq!(
        responses[0]["result"]["capabilities"]["textDocumentSync"]["change"],
        2
    );
    assert_eq!(
        responses[1]["params"]["diagnostics"][0]["range"]["start"],
        json!({"line": 0, "character": 9})
    );
    let revised = &responses[2]["params"];
    assert_eq!(revised["version"], 2);
    assert_eq!(revised["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(
        revised["diagnostics"][0]["range"]["start"],
        json!({"line": 2, "character": 0})
    );
    assert_eq!(responses[3]["result"]["contents"]["value"], "Int64");
    assert_eq!(
        responses[4]["result"]["contents"]["value"],
        "`inc` expects Int64, got Nil"
    );
    assert_eq!(responses[5]["params"]["version"], 3);
    assert_eq!(responses[5]["params"]["diagnostics"], json!([]));
    assert_eq!(responses[6]["params"]["version"], 4);
    assert_eq!(
        responses[6]["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );
}
