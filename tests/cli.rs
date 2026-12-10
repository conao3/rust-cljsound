use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("cljsound-cli-{}-{label}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cljsound_bin() -> &'static str {
    env!("CARGO_BIN_EXE_cljsound")
}

#[test]
fn check_walks_clj_and_cljc_and_skips_ignored_dirs() {
    let root = temp_dir("walk");
    fs::create_dir_all(root.join("src/app")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();

    fs::write(
        root.join("src/app/good.clj"),
        "(let [{:keys [n]} {:n 1}] (inc n))\n",
    )
    .unwrap();
    fs::write(
        root.join("src/app/bad.cljc"),
        "(let [m {:n nil}] (inc (get m :n 0)))\n",
    )
    .unwrap();
    // Ignored files/dirs should not produce diagnostics
    fs::write(
        root.join("src/app/ignored.cljs"),
        "(let [m {:n nil}] (inc (get m :n 0)))\n",
    )
    .unwrap();
    fs::write(
        root.join("target/generated.clj"),
        "(let [m {:n nil}] (inc (get m :n 0)))\n",
    )
    .unwrap();
    fs::write(
        root.join(".git/hook.clj"),
        "(let [m {:n nil}] (inc (get m :n 0)))\n",
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "src", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = json.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["path"], "src/app/bad.cljc");
    assert_eq!(items[0]["code"], "definite-type-error");
    assert_eq!(items[0]["severity"], 1);

    // Default path (no positional paths) walks current directory
    let default_out = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "--output", "text"])
        .output()
        .unwrap();
    assert_eq!(default_out.status.code(), Some(1));
    let stdout = String::from_utf8(default_out.stdout).unwrap();
    assert!(stdout.contains("src/app/bad.cljc:1:19: error [definite-type-error]:"));
    assert!(!stdout.contains("target/generated.clj"));
    assert!(!stdout.contains(".git/hook.clj"));
    assert!(!stdout.contains("ignored.cljs"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_emits_valid_sarif_for_github_code_scanning() {
    let root = temp_dir("sarif");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/core.clj"),
        concat!(
            "(defn pos\n",
            "  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int]]] :any]}\n",
            "  [{:keys [lin]}]\n",
            "  (inc lin))\n",
            "(let [x (if false 1 \"s\")] (inc x))\n",
        ),
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "./src", "--output", "sarif"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let sarif: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        sarif["$schema"],
        "https://json.schemastore.org/sarif-2.1.0.json"
    );
    assert_eq!(sarif["version"], "2.1.0");
    let run = &sarif["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "cljsound");
    assert_eq!(run["tool"]["driver"]["rules"].as_array().unwrap().len(), 2);

    let results = run["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["ruleId"], "definite-type-error");
    assert_eq!(results[0]["level"], "error");
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "src/core.clj"
    );
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startLine"],
        4
    );
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startColumn"],
        3
    );

    assert_eq!(results[1]["ruleId"], "possible-type-error");
    assert_eq!(results[1]["level"], "warning");
    assert_eq!(
        results[1]["locations"][0]["physicalLocation"]["region"]["startLine"],
        5
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_file_subcommand_remains_backwards_compatible_and_handles_exit_codes() {
    let root = temp_dir("compat");
    let warning_file = root.join("warn.clj");
    fs::write(&warning_file, "(let [x (if false 1 \"s\")] (inc x))\n").unwrap();

    // Warnings alone exit 0
    let out = Command::new(cljsound_bin())
        .args([
            "check",
            "check-file",
            "--path",
            warning_file.to_str().unwrap(),
            "--mode",
            "standalone",
            "--output",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let diags: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(diags.as_array().unwrap().len(), 1);
    assert_eq!(diags[0]["code"], "possible-type-error");
    assert!(diags[0].get("path").is_none());

    // Missing path exits 2
    let missing = Command::new(cljsound_bin())
        .args(["check", root.join("missing.clj").to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_resolves_malli_contracts_across_files_and_namespaces() {
    let root = temp_dir("cross-file");
    fs::create_dir_all(root.join("src/app")).unwrap();

    fs::write(
        root.join("src/app/pos.clj"),
        concat!(
            "(ns app.pos\n",
            "  (:require [malli.core :as m]))\n\n",
            "(defn position->row-col\n",
            "  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}\n",
            "  [{:keys [line character]}]\n",
            "  [(inc line) (inc character)])\n\n",
            "(defn find-pos [x]\n",
            "  {:line 1})\n",
            "(m/=> find-pos [:=> [:cat :any] [:maybe [:map [:line :int]]]])\n\n",
            "(defn- secret-fn\n",
            "  {:malli/schema [:=> [:cat :int] :int]}\n",
            "  [x]\n",
            "  (inc x))\n",
        ),
    )
    .unwrap();

    fs::write(
        root.join("src/app/caller.clj"),
        concat!(
            "(ns app.caller\n",
            "  (:require [app.pos :as pos]\n",
            "            [app.pos :refer [find-pos] :rename {find-pos lookup-pos}]))\n\n",
            "(defn run-all [unknown]\n",
            "  (pos/position->row-col {:line 0 :character 1})\n",
            "  (pos/position->row-col {:lin 0 :character 1})\n",
            "  (inc (pos/position->row-col {:line 0 :character 1}))\n",
            "  (when-let [{:keys [line]} (lookup-pos unknown)]\n",
            "    (inc line))\n",
            "  (let [p (lookup-pos unknown)]\n",
            "    (inc (:line p)))\n",
            "  (pos/secret-fn \"not-an-int\"))\n",
        ),
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "src", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let items: Value = serde_json::from_slice(&output.stdout).unwrap();
    let diags = items.as_array().unwrap();
    assert_eq!(diags.len(), 3, "{diags:?}");
    assert_eq!(diags[0]["path"], "src/app/caller.clj");
    assert_eq!(diags[0]["range"]["start"]["line"], 6);
    assert_eq!(diags[0]["code"], "definite-type-error");
    assert_eq!(diags[1]["range"]["start"]["line"], 7);
    assert_eq!(diags[1]["code"], "definite-type-error");
    assert_eq!(diags[2]["range"]["start"]["line"], 11);
    assert_eq!(diags[2]["code"], "possible-type-error");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_reports_path_for_non_utf8_file() {
    let root = temp_dir("non-utf8");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/bad.clj"), [0xff_u8]).unwrap();
    fs::write(
        root.join("src/other.clj"),
        "(let [m {:n nil}] (inc (get m :n 0)))\n",
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "src"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("bad.clj"), "stderr was: {stderr}");

    let missing_path = root.join("missing.clj");
    let missing = Command::new(cljsound_bin())
        .args(["check", missing_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    let missing_stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing_stderr.contains("missing.clj"),
        "stderr was: {missing_stderr}"
    );

    let check_file = Command::new(cljsound_bin())
        .args([
            "check",
            "check-file",
            "--path",
            root.join("src/bad.clj").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(check_file.status.code(), Some(2));
    let check_file_stderr = String::from_utf8_lossy(&check_file.stderr);
    assert!(
        check_file_stderr.contains("bad.clj"),
        "stderr was: {check_file_stderr}"
    );

    let _ = fs::remove_dir_all(&root);
}
