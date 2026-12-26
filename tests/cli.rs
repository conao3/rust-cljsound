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
fn check_exit_codes_cover_warnings_empty_inputs_and_missing_paths() {
    let root = temp_dir("exit-codes");
    fs::create_dir_all(root.join("empty")).unwrap();
    fs::write(
        root.join("warn.clj"),
        "(let [x (if false 1 \"s\")] (inc x))\n",
    )
    .unwrap();
    fs::write(root.join("ok.clj"), "(inc 1)\n").unwrap();

    for (args, code) in [
        (&["warn.clj"][..], 0),
        (&["warn.clj", "--deny-warnings"], 1),
        (&["ok.clj", "--deny-warnings", "--fail-on-empty"], 0),
        (&["empty"], 0),
        (&["empty", "--deny-warnings"], 0),
        (&["empty", "--fail-on-empty"], 2),
        (&["missing.clj"], 2),
    ] {
        let out = Command::new(cljsound_bin())
            .current_dir(&root)
            .arg("check")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn server_runs_without_a_subcommand() {
    let out = Command::new(cljsound_bin())
        .args(["server", "--mode", "standalone"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    // End of input before `shutdown` is an abnormal end of the session.
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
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
fn check_lists_non_utf8_files_and_checks_the_rest() {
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
        .args(["check", "src", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("src/bad.clj"), "stderr was: {stderr}");
    let diagnostics: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(diagnostics.as_array().unwrap().len(), 1, "{diagnostics}");
    assert_eq!(diagnostics[0]["path"], "src/other.clj");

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

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_reports_clantic_lookup_errors_after_successful_validation() {
    let root = temp_dir("clantic");
    fs::write(
        root.join("resolver.clj"),
        r#"(ns app.resolver (:require [conao3.clantic :as c]))
(def player-schema {:profile {:player/score :int}
                    :bonus [:optional :int]
                    :limit [:default :int nil]})
(defn typo [raw]
  (inc (:scroe (c/validate {:name :string :score [:default :int 0]} raw))))
(defn good [raw]
  (inc (:score (c/validate {:name :string :score [:default :int 0]} raw))))
(defn nested-typo [raw]
  (inc (get (:profile (conao3.clantic/validate player-schema raw)) :player/scroe)))
(defn nested-good [raw]
  (inc (get (:profile (c/validate player-schema raw)) :player/score)))
(defn bound [raw]
  (let [{:keys [profile]} (c/validate player-schema raw)]
    (inc (:player/scroe profile))))
(defn optional [raw]
  (inc (:bonus (c/validate player-schema raw))))
(defn guarded [raw]
  (let [m (c/validate player-schema raw)]
    (if (some? (:bonus m)) (inc (:bonus m)) 0)))
(defn verbatim-default [raw]
  (inc (:limit (c/validate player-schema raw))))
(defn threaded [raw]
  (-> (c/validate player-schema raw) :profile :player/scroe inc))
"#,
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "resolver.clj", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let diagnostics: Value = serde_json::from_slice(&output.stdout).unwrap();
    let actual: Vec<_> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            let message = diagnostic["message"].as_str().unwrap();
            assert!(
                message.ends_with("(under the Clantic return contract)"),
                "{message}"
            );
            (
                diagnostic["range"]["start"]["line"].as_u64().unwrap(),
                diagnostic["code"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            (5, "definite-type-error"),
            (9, "definite-type-error"),
            (14, "definite-type-error"),
            (16, "possible-type-error"),
            (21, "possible-type-error"),
            (23, "definite-type-error"),
        ],
        "{diagnostics}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_leaves_unresolved_clantic_schema_and_names_unchecked() {
    let root = temp_dir("clantic-unchecked");
    fs::write(
        root.join("resolver.clj"),
        r#"(ns app.resolver
  (:require [conao3.clantic :as c] [app.other :as other :refer [validate]]
            [app.different :as-alias conao3.clantic]))
(def schema {:score :int})
(def replaceable {:score :int})
(def replaceable {:scroe :int})
(defn unchecked-examples [raw schema validate get]
  (inc (:scroe (c/validate schema raw)))
  (inc (:scroe (c/validate replaceable raw)))
  (inc (:scroe (validate {:score :int} raw)))
  (inc (:scroe (other/validate {:score :int} raw)))
  (inc (:scroe (conao3.clantic/validate {:score :int} raw)))
  (inc (:scroe (c/validate {:score :int :dynamic [:validate :int pred]} raw)))
  (inc (:scroe (c/validate {:score [:default :int (calculate)]} raw)))
  (inc (:scroe (c/validate {::score :int} raw)))
  (inc (:scroe (c/validate #:app{:score :int} raw)))
  (inc (:scroe (c/validate {:score :int :score :string} raw)))
  (inc (get (c/validate {:score :int} raw) :scroe)))
(defn same-file-shadow [raw]
  (let [schema {:scroe :int}]
    (inc (:scroe (c/validate schema raw)))))
"#,
    )
    .unwrap();

    fs::write(
        root.join("late_namespace.clj"),
        r#"(def schema {:score :int})
(ns app.late (:require [conao3.clantic :as c] [app.shape :refer [schema]]))
(defn unchecked-before-ns [raw] (inc (:scroe (c/validate schema raw))))
"#,
    )
    .unwrap();
    fs::write(
        root.join("shadowed_core.clj"),
        r#"(ns app.shadowed (:require [conao3.clantic :as c]))
(do (defn inc [x] x))
(defn unchecked-core [raw] (inc (:scroe (c/validate {:score :int} raw))))
"#,
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", ".", "--mode", "standalone", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let diagnostics: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(diagnostics, serde_json::json!([]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_distinguishes_clantic_decoder_success_and_failure() {
    let root = temp_dir("clantic-decoder");
    fs::write(
        root.join("resolver.clj"),
        r#"(ns app.resolver (:require [conao3.clantic :as c]))
(def decoder (c/compile-decoder {:name :string :score [:default :int "0"]}))
(defn guarded-typo [raw]
  (if-let [row (:ok (c/decode-result decoder raw))]
    (inc (:scroe row))
    0))
(defn guarded-good [raw]
  (if-let [row (:ok (conao3.clantic/decode-result decoder raw))]
    (inc (:score row))
    0))
(defn unguarded [raw]
  (inc (:score (:ok (c/decode-result decoder raw)))))
(defn failure [raw]
  (if-some [issues (:error (c/decode-result decoder raw))]
    (inc (:code (first issues)))
    0))
(defn shadowed [decoder raw]
  (inc (:scroe (:ok (c/decode-result decoder raw)))))
(defn raw-input [raw]
  (c/decode-result decoder (inc (:scroe {:score 0}))))
"#,
    )
    .unwrap();

    let output = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "resolver.clj", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let diagnostics: Value = serde_json::from_slice(&output.stdout).unwrap();
    let actual: Vec<_> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            (
                diagnostic["range"]["start"]["line"].as_u64().unwrap(),
                diagnostic["code"].as_str().unwrap(),
                diagnostic["message"]
                    .as_str()
                    .unwrap()
                    .ends_with("(under the Clantic return contract)"),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            (4, "definite-type-error", true),
            (11, "possible-type-error", true),
            (14, "definite-type-error", true),
            (19, "definite-type-error", false),
        ],
        "{diagnostics}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn sarif_encodes_file_uris_and_declares_utf16_columns() {
    let root = temp_dir("sarif-uri");
    let name = "a#b?c% d\\é.clj";
    let encoded_name = "a%23b%3Fc%25%20d%5C%C3%A9.clj";
    let path = root.join(name);
    fs::write(&path, "(do \"😀\" (inc nil))").unwrap();

    for (input, absolute) in [(name, false), (path.to_str().unwrap(), true)] {
        let out = Command::new(cljsound_bin())
            .current_dir(&root)
            .args(["check", input, "--mode", "standalone", "--output", "sarif"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let sarif: Value = serde_json::from_slice(&out.stdout).unwrap();
        let run = &sarif["runs"][0];
        assert_eq!(run["columnKind"], "utf16CodeUnits");
        let location = &run["results"][0]["locations"][0]["physicalLocation"];
        let uri = location["artifactLocation"]["uri"].as_str().unwrap();
        if absolute {
            assert!(uri.starts_with("file:///"), "{uri}");
            assert!(uri.ends_with(&format!("/{encoded_name}")), "{uri}");
        } else {
            assert_eq!(uri, encoded_name);
        }
        assert_eq!(location["region"]["startColumn"], 10);
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_deduplicates_overlapping_path_arguments() {
    let root = temp_dir("dedup");
    fs::create_dir_all(root.join("src/app")).unwrap();
    fs::write(root.join("src/app/bad.cljc"), "(let [s \"bad\"] (inc s))\n").unwrap();

    // Overlapping arguments `.`, `src`, `./src/app/bad.cljc` must report each diagnostic once.
    let out = Command::new(cljsound_bin())
        .current_dir(&root)
        .args([
            "check",
            ".",
            "src",
            "./src/app/bad.cljc",
            "--output",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let items: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(items.as_array().unwrap().len(), 1, "{items}");
    assert_eq!(items[0]["path"], "src/app/bad.cljc");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_warns_on_stderr_when_no_clj_files_exist_or_syntax_errors_occur() {
    let empty_root = temp_dir("empty");
    let cljs_only = temp_dir("cljs-only");
    fs::write(cljs_only.join("app.cljs"), "(inc \"bad\")\n").unwrap();

    for dir in [&empty_root, &cljs_only] {
        let out = Command::new(cljsound_bin())
            .current_dir(dir)
            .args(["check", ".", "--output", "json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json, serde_json::json!([]));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("warning: no .clj or .cljc files found"),
            "stderr was: {stderr}"
        );
    }

    // File with syntax error emits warning on stderr while keeping stdout valid JSON and preserving exit code.
    let broken_root = temp_dir("broken");
    fs::write(broken_root.join("broken.clj"), "(defn f [x]\n  (inc x)\n").unwrap();
    let broken_out = Command::new(cljsound_bin())
        .current_dir(&broken_root)
        .args(["check", "broken.clj", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(broken_out.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&broken_out.stdout).unwrap();
    assert_eq!(json, serde_json::json!([]));
    let stderr = String::from_utf8_lossy(&broken_out.stderr);
    assert!(
        stderr.contains("broken.clj: syntax error, some forms were not checked"),
        "stderr was: {stderr}"
    );

    let _ = fs::remove_dir_all(&empty_root);
    let _ = fs::remove_dir_all(&cljs_only);
    let _ = fs::remove_dir_all(&broken_root);
}

#[cfg(unix)]
#[test]
fn check_skips_symlinks_during_directory_walk_and_rejects_special_files() {
    use std::os::unix::fs::symlink;

    let root = temp_dir("symlink-walk");
    let external = temp_dir("symlink-target");
    fs::write(external.join("ext.clj"), "(let [s \"bad\"] (inc s))\n").unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/ok.clj"), "(inc 1)\n").unwrap();
    symlink(external.join("ext.clj"), root.join("src/linked.clj")).unwrap();
    symlink(&external, root.join("src/linked_dir")).unwrap();

    // Directory traversal skips symlinked files and directories (cycle-safe), while explicit file target follows metadata.
    let walk_out = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "src", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(walk_out.status.code(), Some(0));

    let explicit_out = Command::new(cljsound_bin())
        .current_dir(&root)
        .args(["check", "src/linked.clj", "--output", "json"])
        .output()
        .unwrap();
    assert_eq!(explicit_out.status.code(), Some(1));

    // Explicit character device (`/dev/null` on Unix) is neither a regular file nor directory -> exit 2
    if PathBuf::from("/dev/null").exists() {
        let special = Command::new(cljsound_bin())
            .args(["check", "/dev/null"])
            .output()
            .unwrap();
        assert_eq!(special.status.code(), Some(2));
    }

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&external);
}

#[test]
fn help_output_documents_modes_and_outputs_and_sarif_handles_windows_drives() {
    let help = Command::new(cljsound_bin())
        .args(["check", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("parallel"), "{text}");
    assert!(text.contains("standalone"), "{text}");
    assert!(text.contains("Diagnostic filtering mode"), "{text}");

    assert_eq!(
        cljsound::check::sarif_uri("C:/Users/dev/project/src/core.clj"),
        "file:///C:/Users/dev/project/src/core.clj"
    );
    assert_eq!(
        cljsound::check::sarif_uri(r"D:\work\my app\a.clj"),
        "file:///D:/work/my%20app/a.clj"
    );
}

#[test]
fn action_installs_the_release_of_this_version_by_default() {
    let action = include_str!("../action.yml");
    let default = format!("\n    default: v{}\n", env!("CARGO_PKG_VERSION"));
    assert!(action.contains(&default), "expected {default:?}");
}

#[cfg(unix)]
#[test]
fn check_ends_quietly_when_the_reader_stops_early() {
    use std::io::Read;
    use std::process::Stdio;

    let root = temp_dir("closed-stdout");
    let source = "(let [s nil] (inc s))\n".repeat(3000);
    fs::write(root.join("many.clj"), source).unwrap();
    for format in ["text", "json", "sarif"] {
        let mut child = Command::new(cljsound_bin())
            .current_dir(&root)
            .args(["check", "many.clj", "--output", format])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = child.stdout.take().unwrap();
        stdout.read_exact(&mut [0; 1]).unwrap();
        drop(stdout);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{format}");
        assert!(output.stderr.is_empty(), "{format}: {output:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn check_reports_other_write_errors() {
    let root = temp_dir("full-stdout");
    fs::write(root.join("bad.clj"), "(let [s nil] (inc s))\n").unwrap();
    for format in ["text", "json", "sarif"] {
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let output = Command::new(cljsound_bin())
            .current_dir(&root)
            .args(["check", "bad.clj", "--output", format])
            .stdout(full)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{format}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with("cljsound: "), "{format}: {stderr}");
    }
}
