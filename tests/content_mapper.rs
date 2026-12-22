use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Mapper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Mapper {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cljsound"))
            .arg("content-mapper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }

    fn request(&mut self, id: Value, method: &str, params: Value) -> Value {
        let message =
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        write!(
            self.input,
            "Content-Length: {}\r\n\r\n{message}",
            message.len()
        )
        .unwrap();
        self.input.flush().unwrap();

        let mut header = String::new();
        self.output.read_line(&mut header).unwrap();
        let length: usize = header
            .strip_prefix("Content-Length: ")
            .unwrap()
            .trim_end()
            .parse()
            .unwrap();
        self.output.read_line(&mut String::new()).unwrap();
        let mut response = vec![0; length];
        self.output.read_exact(&mut response).unwrap();
        let mut response: Value = serde_json::from_slice(&response).unwrap();
        assert_eq!(response["id"], id);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].take()
    }

    fn finish(self) {
        let Self {
            mut child, input, ..
        } = self;
        drop(input);
        assert!(child.wait().unwrap().success());
    }
}

#[test]
fn serves_a_project_over_stdio() {
    let mut mapper = Mapper::start();
    assert_eq!(
        mapper.request(
            json!("api1"),
            "initialize",
            json!({"positionEncodings": ["utf-8", "utf-16"]}),
        ),
        json!({"positionEncoding": "utf-8", "diagnosticSource": "cljsound"})
    );
    let opened = mapper.request(
        json!(2),
        "openProject",
        json!({
            "projectHandle": "p",
            "configFileName": "/app/tsconfig.json",
            "compilerOptions": {"jsx": 4, "strict": true},
            "options": {"unknown": 1},
        }),
    );
    assert_eq!(opened["optionDiagnostics"][0]["path"], json!(["unknown"]));

    let content = "(ns é (:require [\"ui\" :refer [Button]]))\n[:> Button {:on-pres 1}]\n";
    let result = mapper.request(
        json!("api3"),
        "transform",
        json!({"projectHandle": "p", "fileName": "/app/a.cljs", "content": content}),
    );
    assert_eq!(result["extension"], ".tsx");
    let text = result["text"].as_str().unwrap();
    let mapped = result["mappings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|segment| {
            let at = |index: usize| segment[index].as_u64().unwrap() as usize;
            (&text[at(0)..at(0) + at(1)], &content[at(2)..at(2) + at(3)])
        })
        .collect::<Vec<_>>();
    assert_eq!(
        mapped,
        [
            ("Button", "Button"),
            ("\"ui\"", "\"ui\""),
            ("Button", "Button"),
            ("onPres", ":on-pres"),
            ("1", "1"),
        ]
    );
    assert_eq!(
        mapper.request(json!(4), "closeProject", json!({"projectHandle": "p"})),
        Value::Null
    );
    mapper.finish();
}

#[test]
fn npm_package_manifest_lists_existing_files_and_matches_root_license() {
    use std::fs;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pkg_dir = root.join("npm/cljsound-content-mapper");
    let pkg_json: Value =
        serde_json::from_str(&fs::read_to_string(pkg_dir.join("package.json")).unwrap()).unwrap();

    let files = pkg_json["files"]
        .as_array()
        .expect("package.json must declare files");
    assert!(!files.is_empty());
    for entry in files {
        let rel = entry.as_str().unwrap();
        let path = pkg_dir.join(rel);
        assert!(
            path.exists(),
            "npm package file entry {rel:?} does not exist at {}",
            path.display()
        );
    }

    let exec = pkg_json["typescript"]["contentMapper"]["exec"]
        .as_array()
        .unwrap();
    let script_rel = exec[1].as_str().unwrap();
    let script_path = pkg_dir.join(script_rel);
    assert!(script_path.is_file(), "missing launcher {script_rel}");
    let script = fs::read_to_string(&script_path).unwrap();
    for sig in ["SIGINT", "SIGTERM", "SIGHUP"] {
        assert!(script.contains(sig), "launcher must forward {sig}");
    }

    let root_license = fs::read(root.join("LICENSE")).unwrap();
    let npm_license = fs::read(pkg_dir.join("LICENSE")).unwrap();
    assert_eq!(
        root_license, npm_license,
        "npm LICENSE must match root LICENSE"
    );
}
