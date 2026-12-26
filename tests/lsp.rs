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
    assert_eq!(responses.len(), 9);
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
    assert_eq!(responses[4]["method"], "window/logMessage");
    assert_eq!(responses[4]["params"]["type"], 2);
    assert_eq!(
        responses[5]["result"]["contents"],
        json!({"kind": "markdown", "value": "`Int64` (cljsound)"})
    );
    assert_eq!(
        responses[6]["params"],
        json!({"uri": uri, "diagnostics": []})
    );
    assert!(responses[7]["result"].is_null());
    assert!(responses[8]["result"].is_null());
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
    assert_eq!(responses.len(), 14, "{responses:?}");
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
    assert_eq!(
        responses[3]["result"]["contents"],
        json!({"kind": "markdown", "value": "`Int64` (cljsound)"})
    );
    for offset in [4, 6, 8] {
        assert_eq!(responses[offset]["method"], "window/logMessage");
        assert_eq!(responses[offset]["params"]["type"], 2);
        assert_eq!(
            responses[offset + 1]["params"],
            json!({"uri": uri, "diagnostics": []})
        );
    }
    assert_eq!(
        responses[10]["result"]["contents"]["value"],
        "`inc` expects `Int64`, got `Nil` (cljsound)"
    );
    assert_eq!(responses[11]["params"]["version"], 3);
    assert_eq!(responses[11]["params"]["diagnostics"], json!([]));
    assert_eq!(responses[12]["params"]["version"], 4);
    assert_eq!(
        responses[12]["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );
    assert!(responses[13]["result"].is_null());
}

#[cfg(unix)]
#[test]
fn unsaved_buffer_under_symlinked_dir_preserves_contracts_across_save_and_close() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let base = std::env::temp_dir().join(format!("cljsound-lsp-symlink-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let real_dir = base.join("real/src/app");
    fs::create_dir_all(&real_dir).unwrap();
    let link_root = base.join("link");
    symlink(base.join("real"), &link_root).unwrap();

    let unsaved_link_path = link_root.join("src/app/pos.clj");
    let caller_link_path = link_root.join("src/app/caller.clj");
    let caller_src = concat!(
        "(ns app.caller (:require [app.pos :as pos]))\n",
        "(defn check-call [] (pos/row {:line 1}))\n",
    );
    fs::write(&caller_link_path, caller_src).unwrap();

    let pos_int = concat!(
        "(ns app.pos)\n",
        "(defn row {:malli/schema [:=> [:cat [:map {:closed true} [:line :int]]] :int]}\n",
        "  [{:keys [line]}] (inc line))\n",
    );
    let pos_str = concat!(
        "(ns app.pos)\n",
        "(defn row {:malli/schema [:=> [:cat [:map {:closed true} [:line :string]]] :string]}\n",
        "  [{:keys [line]}] line)\n",
    );

    let root_uri = format!("file://{}", link_root.display());
    let pos_uri = format!("file://{}", unsaved_link_path.display());
    let caller_uri = format!("file://{}", caller_link_path.display());

    // Simulate saving the unsaved buffer before didChange/didClose:
    // Because `run` feeds all messages in one batch, verify two sessions:
    // (1) open unsaved -> file created on disk -> didChange -> didClose.
    // To interleave disk write between didOpen and didChange, drive `lsp::serve` over a pipe.
    use std::io::{BufReader, Write};
    let (server_reader, mut client_writer) = std::io::pipe().unwrap();
    let (client_reader, mut server_writer) = std::io::pipe().unwrap();
    let handle = std::thread::spawn(move || {
        lsp::serve(
            BufReader::new(server_reader),
            &mut server_writer,
            Mode::Parallel,
        )
        .unwrap()
    });

    let mut reader = BufReader::new(client_reader);
    let mut send = |msg: Value| {
        let framed = frame(&msg.to_string());
        client_writer.write_all(framed.as_bytes()).unwrap();
        client_writer.flush().unwrap();
    };
    let recv = |reader: &mut BufReader<_>| -> Value {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        let size: usize = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        header.clear();
        reader.read_line(&mut header).unwrap();
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    };

    send(json!({"id": 1, "method": "initialize", "params": {"rootUri": root_uri}}));
    let init_resp = recv(&mut reader);
    assert_eq!(init_resp["id"], 1);

    send(json!({"method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": caller_uri, "version": 1, "text": caller_src}
    }}));
    let d1 = recv(&mut reader);
    assert_eq!(d1["params"]["uri"], caller_uri);
    assert_eq!(d1["params"]["diagnostics"], json!([]));

    // Open unsaved pos.clj (does not exist on disk yet) with :string contract -> caller gets error
    send(json!({"method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": pos_uri, "version": 1, "text": pos_str}
    }}));
    let p1 = recv(&mut reader);
    let p2 = recv(&mut reader);
    let caller_diag = [&p1, &p2]
        .into_iter()
        .find(|m| m["params"]["uri"] == caller_uri)
        .unwrap();
    assert_eq!(
        caller_diag["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );

    // Save file to disk with :int contract, then edit in buffer (`didChange`) to :string again
    fs::write(&unsaved_link_path, pos_int).unwrap();
    send(json!({"method": "textDocument/didChange", "params": {
        "textDocument": {"uri": pos_uri, "version": 2},
        "contentChanges": [{"text": pos_int}]
    }}));
    let c1 = recv(&mut reader);
    let c2 = recv(&mut reader);
    let caller_after_int = [&c1, &c2]
        .into_iter()
        .find(|m| m["params"]["uri"] == caller_uri)
        .unwrap();
    assert_eq!(caller_after_int["params"]["diagnostics"], json!([]));

    // Edit again to :string after file exists on disk -> contract must NOT be poisoned/merged to None
    send(json!({"method": "textDocument/didChange", "params": {
        "textDocument": {"uri": pos_uri, "version": 3},
        "contentChanges": [{"text": pos_str}]
    }}));
    let e1 = recv(&mut reader);
    let e2 = recv(&mut reader);
    let caller_after_str = [&e1, &e2]
        .into_iter()
        .find(|m| m["params"]["uri"] == caller_uri)
        .unwrap();
    assert_eq!(
        caller_after_str["params"]["diagnostics"][0]["code"], "definite-type-error",
        "contract must stay active after saving unsaved buffer under symlink"
    );

    // Close pos.clj -> reloads disk version (:int), clearing caller error
    send(json!({"method": "textDocument/didClose", "params": {
        "textDocument": {"uri": pos_uri}
    }}));
    let cl1 = recv(&mut reader);
    let cl2 = recv(&mut reader);
    let caller_after_close = [&cl1, &cl2]
        .into_iter()
        .find(|m| m["params"]["uri"] == caller_uri)
        .unwrap();
    assert_eq!(caller_after_close["params"]["diagnostics"], json!([]));

    send(json!({"id": 2, "method": "shutdown"}));
    let _ = recv(&mut reader);
    send(json!({"method": "exit"}));
    drop(client_writer);
    assert!(handle.join().unwrap());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn duplicate_did_open_replaces_existing_buffer_state() {
    let uri = "file:///dup.clj";
    let (exited, responses) = run(vec![
        json!({"id": 1, "method": "initialize", "params": {"initializationOptions": {"mode": "standalone"}}}),
        json!({"method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": uri, "version": 1, "text": "(inc \"bad\")"}
        }}),
        json!({"method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": uri, "version": 5, "text": "(inc 1)"}
        }}),
        json!({"id": 2, "method": "textDocument/hover", "params": {
            "textDocument": {"uri": uri},
            "position": {"line": 0, "character": 0}
        }}),
        json!({"id": 3, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);
    assert_eq!(responses[1]["params"]["version"], 1);
    assert_eq!(
        responses[1]["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );
    assert_eq!(responses[2]["params"]["version"], 5);
    assert_eq!(responses[2]["params"]["diagnostics"], json!([]));
    assert_eq!(
        responses[3]["result"]["contents"],
        json!({"kind": "markdown", "value": "`Int64` (cljsound)"})
    );
}

#[test]
fn uri_to_path_handles_localhost_rejects_relative_and_validates_percent_encoding() {
    use std::path::PathBuf;
    assert_eq!(
        lsp::uri_to_path("file:///tmp/a%20b.clj"),
        Some(PathBuf::from("/tmp/a b.clj"))
    );
    assert_eq!(
        lsp::uri_to_path("file://localhost/tmp/sample.clj"),
        Some(PathBuf::from("/tmp/sample.clj"))
    );
    assert_eq!(
        lsp::uri_to_path("file:///tmp/%E3%81%82.clj"),
        Some(PathBuf::from("/tmp/あ.clj"))
    );
    // Reject relative authorities, remote hosts, malformed percent escapes, NUL bytes, and non-file schemes
    for invalid in [
        "http:///tmp/a.clj",
        "file://relative/a.clj",
        "file://example.com/tmp/a.clj",
        "file://",
        "file:///tmp/trailing%",
        "file:///tmp/short%2",
        "file:///tmp/bad%GG.clj",
        "file:///tmp/nul%00.clj",
        "file:///tmp/badutf8%FF.clj",
    ] {
        assert_eq!(
            lsp::uri_to_path(invalid),
            None,
            "expected None for {invalid}"
        );
    }
}

#[test]
fn protocol_handles_invalid_init_mode_empty_changes_client_responses_and_non_object_json() {
    let uri = "file:///proto.clj";
    let (exited, responses) = run(vec![
        // Non-object JSON and batch arrays must return -32600 Invalid Request
        json!([{"id": 99, "method": "initialize"}]),
        json!(42),
        // Invalid initializationOptions.mode logs a warning and keeps default (parallel)
        json!({"id": 1, "method": "initialize", "params": {"initializationOptions": {"mode": "strict"}}}),
        // Client response (has id, no method) must be ignored without -32601
        json!({"jsonrpc": "2.0", "id": 77, "result": null}),
        // Object without string method and without id must return -32600
        json!({"jsonrpc": "2.0"}),
        json!({"method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": uri, "version": 1, "text": "(let [s \"bad\"] (inc s))"}
        }}),
        // Empty contentChanges advances document version
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": []
        }}),
        // Now version 2 is rejected as out-of-order because empty contentChanges advanced version to 2
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": "(inc 1)"}]
        }}),
        // Invalid range edit clears stale diagnostics and logs warning
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": uri, "version": 3},
            "contentChanges": [edit((0, 5), (0, 2), "x")]
        }}),
        json!({"id": 2, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);
    // 0: batch array -> -32600
    assert_eq!(responses[0]["error"]["code"], -32600);
    // 1: number 42 -> -32600
    assert_eq!(responses[1]["error"]["code"], -32600);
    // 2: logMessage warning for invalid initializationOptions.mode
    assert_eq!(responses[2]["method"], "window/logMessage");
    assert_eq!(responses[2]["params"]["type"], 2);
    assert!(
        responses[2]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("initializationOptions.mode"),
        "{:?}",
        responses[2]
    );
    // 3: initialize response
    assert_eq!(responses[3]["id"], 1);
    // Client response id=77 produced NO response; next is {"jsonrpc": "2.0"} -> -32600
    assert_eq!(responses[4]["error"]["code"], -32600);
    // 5: didOpen v1 publishDiagnostics (1 error in parallel mode because let-bound contextual)
    assert_eq!(responses[5]["params"]["version"], 1);
    assert_eq!(
        responses[5]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // 6: empty contentChanges v2 publishDiagnostics
    assert_eq!(responses[6]["params"]["version"], 2);
    assert_eq!(
        responses[6]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // 7: duplicate v2 rejected with logMessage warning
    assert_eq!(responses[7]["method"], "window/logMessage");
    assert!(
        responses[7]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("out-of-order")
    );
    // 8 & 9: invalid edit range -> logMessage warning + empty diagnostics published
    assert_eq!(responses[8]["method"], "window/logMessage");
    assert_eq!(
        responses[9]["params"],
        json!({"uri": uri, "diagnostics": []})
    );
    // 10: shutdown response
    assert_eq!(responses[10]["id"], 2);
}

#[test]
fn workspace_indexing_skips_oversized_files_with_warning() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("cljsound-lsp-bigfile-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();

    let oversized = dir.join("src/huge.clj");
    let mut content = String::from(
        "(ns app.huge)\n(defn big {:malli/schema [:=> [:cat :int] :int]} [x] (inc x))\n;; ",
    );
    content.push_str(&"a".repeat(4 * 1024 * 1024 + 64));
    fs::write(&oversized, content).unwrap();

    let root_uri = format!("file://{}", dir.display());
    let (exited, responses) = run(vec![
        json!({"id": 1, "method": "initialize", "params": {"rootUri": root_uri}}),
        json!({"id": 2, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);
    let logs: Vec<_> = responses
        .iter()
        .filter(|m| m.get("method").and_then(Value::as_str) == Some("window/logMessage"))
        .collect();
    assert_eq!(logs.len(), 1, "{responses:?}");
    assert!(
        logs[0]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("exceeds 4 MiB limit")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hover_uses_plaintext_for_clients_without_markdown() {
    let uri = "file:///hover.clj";
    for (formats, contents) in [
        (
            json!(["plaintext"]),
            json!({"kind": "plaintext", "value": "inc expects Int64, got Nil (cljsound)"}),
        ),
        (
            json!(["plaintext", "markdown"]),
            json!({"kind": "markdown", "value": "`inc` expects `Int64`, got `Nil` (cljsound)"}),
        ),
    ] {
        let (_, responses) = run(vec![
            json!({"id": 1, "method": "initialize", "params": {
                "capabilities": {"textDocument": {"hover": {"contentFormat": formats}}}
            }}),
            json!({"method": "textDocument/didOpen", "params": {
                "textDocument": {"uri": uri, "version": 1, "text": "(inc nil)"}
            }}),
            json!({"id": 2, "method": "textDocument/hover", "params": {
                "textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}
            }}),
        ]);
        assert_eq!(responses[2]["result"]["contents"], contents);
    }
}

#[test]
fn workspace_indexing_logs_unreadable_files_and_indexes_the_rest() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("cljsound-lsp-non-utf8-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("bad.clj"), [0xff_u8]).unwrap();
    fs::write(
        dir.join("good.clj"),
        "(ns app.good)\n(defn f {:malli/schema [:=> [:cat :int] :int]} [x] x)\n",
    )
    .unwrap();

    let (_, responses) = run(vec![
        json!({"id": 1, "method": "initialize", "params": {
            "rootUri": format!("file://{}", dir.display())
        }}),
        json!({"method": "textDocument/didOpen", "params": {"textDocument": {
            "uri": "file:///caller.clj", "version": 1,
            "text": "(ns app.caller (:require [app.good :as g]))\n(g/f \"x\")"
        }}}),
    ]);
    assert_eq!(responses[0]["method"], "window/logMessage");
    let message = responses[0]["params"]["message"].as_str().unwrap();
    assert!(message.contains("bad.clj"), "{message}");
    assert_eq!(
        responses[2]["params"]["diagnostics"][0]["code"],
        "definite-type-error"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_change_suppresses_incremental_results_until_a_full_text() {
    let uri = "file:///sample.clj";
    let change = |version, edits: Vec<Value>| {
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": edits,
        }})
    };
    let open = |uri, version, text| {
        json!({"method": "textDocument/didOpen", "params": {"textDocument": {
            "uri": uri, "version": version, "text": text
        }}})
    };
    let good = "(let [s 1] (inc s))";
    let bad = "(let [s nil] (inc s))";
    let to_nil = || edit((0, 8), (0, 9), "nil");
    let (exited, responses) = run(vec![
        json!({"id": 1, "method": "initialize", "params": {}}),
        open(uri, 1, good),
        change(2, vec![edit((0, 9), (0, 8), "2")]),
        // Edits on top of the missed version publish nothing.
        change(3, vec![to_nil()]),
        change(4, vec![]),
        // Another file's contracts do not revive the stale text.
        open(
            "file:///other.clj",
            1,
            "(ns other) (defn f {:malli/schema [:=> [:cat :int] :int]} [x] x)",
        ),
        // Edits before a full text are irrelevant; those after it apply.
        change(
            5,
            vec![edit((9, 0), (9, 0), "x"), json!({"text": good}), to_nil()],
        ),
        change(6, vec![edit((0, 8), (0, 11), "1")]),
        change(7, vec![edit((9, 0), (9, 0), "x")]),
        open(uri, 8, bad),
        change(9, vec![edit((0, 8), (0, 11), "1")]),
        json!({"id": 2, "method": "shutdown"}),
        json!({"method": "exit"}),
    ]);
    assert!(exited);
    let published: Vec<_> = responses
        .iter()
        .filter(|r| r["method"] == "textDocument/publishDiagnostics" && r["params"]["uri"] == uri)
        .map(|r| {
            (
                r["params"]["version"].as_i64(),
                r["params"]["diagnostics"].as_array().unwrap().len(),
            )
        })
        .collect();
    assert_eq!(
        published,
        [
            (Some(1), 0),
            (None, 0),
            (Some(5), 1),
            (Some(6), 0),
            (None, 0),
            (Some(8), 1),
            (Some(9), 0),
        ]
    );
}
