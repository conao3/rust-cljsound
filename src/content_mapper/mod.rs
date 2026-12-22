//! `cljsound content-mapper`: a TypeScript 7.1 content mapper over stdio.
//!
//! The mapper projects ClojureScript interop with npm packages to virtual
//! TypeScript so the TypeScript compiler can check it against `.d.ts` files.
//! Source is parsed as data and never evaluated.

mod cljs;
mod emit;
mod project;
pub mod protocol;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::framing;
use crate::parse::{ParsedSource, clojure_parser};
use project::Settings;
use protocol::{
    CloseProjectParams, DIAGNOSTIC_SOURCE, DiagnosticDirectives, INVALID_OPTION_TYPE,
    InitializeParams, InitializeResult, OpenProjectParams, OpenProjectResult, OptionDiagnostic,
    POSITION_ENCODING, TransformParams, TransformResult, UNKNOWN_OPTION, UNUSED_EXPECT,
};

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;

struct Failure {
    code: i32,
    message: String,
}

impl Failure {
    fn params(message: impl Into<String>) -> Self {
        Self {
            code: INVALID_PARAMS,
            message: message.into(),
        }
    }

    fn internal(error: impl ToString) -> Self {
        Self {
            code: INTERNAL_ERROR,
            message: error.to_string(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct MapperOptions {
    /// Check `[:> Comp props? ...children]` against the component's props.
    pub reagent: bool,
    /// Check `($ Comp props? ...children)` of `uix.core` against the component's props.
    pub uix: bool,
    /// Check `($ Comp props? ...children)` of `helix.core` against the component's props.
    pub helix: bool,
    /// Check `js/...` globals against the ambient `lib` declarations.
    pub js_globals: bool,
}

impl Default for MapperOptions {
    fn default() -> Self {
        Self {
            reagent: true,
            uix: true,
            helix: true,
            js_globals: false,
        }
    }
}

impl MapperOptions {
    /// Reads the options object. Invalid entries keep their defaults.
    pub fn read(options: &Value) -> (Self, Vec<OptionDiagnostic>) {
        let mut result = Self::default();
        let mut diagnostics = Vec::new();
        let entries = match options {
            Value::Null => return (result, diagnostics),
            Value::Object(entries) => entries,
            _ => {
                diagnostics.push(OptionDiagnostic {
                    path: Vec::new(),
                    message_text: "Mapper options must be an object.".to_owned(),
                    code: INVALID_OPTION_TYPE,
                });
                return (result, diagnostics);
            }
        };
        for (name, value) in entries {
            let target = match name.as_str() {
                "reagent" => &mut result.reagent,
                "uix" => &mut result.uix,
                "helix" => &mut result.helix,
                "jsGlobals" => &mut result.js_globals,
                _ => {
                    diagnostics.push(OptionDiagnostic {
                        path: vec![name.clone()],
                        message_text: format!("Unknown mapper option '{name}'."),
                        code: UNKNOWN_OPTION,
                    });
                    continue;
                }
            };
            if let Value::Bool(value) = value {
                *target = *value;
            } else {
                diagnostics.push(OptionDiagnostic {
                    path: vec![name.clone()],
                    message_text: format!("Mapper option '{name}' must be a boolean."),
                    code: INVALID_OPTION_TYPE,
                });
            }
        }
        (result, diagnostics)
    }
}

/// State kept for an open TypeScript project.
#[derive(Debug, PartialEq, Eq)]
pub struct Project {
    /// The directory of the project configuration file, when there is one.
    pub project_root: Option<PathBuf>,
    pub jsx_enabled: bool,
    pub options: MapperOptions,
}

impl Project {
    pub fn open(params: &OpenProjectParams) -> (Self, OpenProjectResult) {
        let (options, option_diagnostics) = MapperOptions::read(&params.options);
        let project = Self {
            project_root: Some(&params.config_file_name)
                .filter(|name| !name.is_empty())
                .and_then(|name| Path::new(name).parent())
                .map(Path::to_path_buf),
            jsx_enabled: params
                .compiler_options
                .get("jsx")
                .and_then(Value::as_i64)
                .is_some_and(|jsx| jsx > 0),
            options,
        };
        (project, OpenProjectResult { option_diagnostics })
    }

    pub fn transform(&self, content: &str) -> io::Result<TransformResult> {
        let mut parser = clojure_parser().map_err(io::Error::other)?;
        let parsed = ParsedSource::parse(&mut parser, content)
            .ok_or_else(|| io::Error::other("Clojure parsing did not finish"))?;
        let code = project::project(
            content,
            parsed.root(),
            Settings {
                jsx: self.jsx_enabled,
                reagent: self.options.reagent,
                uix: self.options.uix,
                helix: self.options.helix,
                js_globals: self.options.js_globals,
            },
        );
        Ok(TransformResult {
            text: code.text,
            extension: if self.jsx_enabled { ".tsx" } else { ".ts" },
            mappings: code.segments,
            diagnostics: [],
            diagnostic_directives: DiagnosticDirectives {
                unused_expect_directive_diagnostics: [UNUSED_EXPECT],
                directives: code.directives,
            },
        })
    }
}

#[derive(Default)]
struct Server {
    projects: HashMap<String, Project>,
}

impl Server {
    fn request(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        match method {
            "initialize" => {
                let params: InitializeParams = decode(params)?;
                if !params
                    .position_encodings
                    .iter()
                    .any(|encoding| encoding == POSITION_ENCODING)
                {
                    return Err(Failure::params(
                        "cljsound requires the utf-8 position encoding",
                    ));
                }
                encode(InitializeResult {
                    position_encoding: POSITION_ENCODING,
                    diagnostic_source: DIAGNOSTIC_SOURCE,
                })
            }
            "openProject" => {
                let params: OpenProjectParams = decode(params)?;
                let (project, result) = Project::open(&params);
                self.projects.insert(params.project_handle, project);
                encode(result)
            }
            "transform" => {
                let params: TransformParams = decode(params)?;
                let project = self.projects.get(&params.project_handle).ok_or_else(|| {
                    Failure::params(format!("unknown project '{}'", params.project_handle))
                })?;
                encode(
                    project
                        .transform(&params.content)
                        .map_err(Failure::internal)?,
                )
            }
            "closeProject" => {
                let params: CloseProjectParams = decode(params)?;
                self.projects.remove(&params.project_handle);
                Ok(Value::Null)
            }
            "shutdown" => Ok(Value::Null),
            _ => Err(Failure {
                code: METHOD_NOT_FOUND,
                message: format!("unknown method '{method}'"),
            }),
        }
    }
}

fn decode<T: DeserializeOwned>(params: Value) -> Result<T, Failure> {
    serde_json::from_value(params).map_err(|error| Failure::params(error.to_string()))
}

fn encode(result: impl serde::Serialize) -> Result<Value, Failure> {
    serde_json::to_value(result).map_err(Failure::internal)
}

/// Serves content mapper requests until the input ends.
pub fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut server = Server::default();
    while let Some(frame) = framing::read(&mut input)? {
        let (id, result) = match frame {
            Ok(mut message) => {
                let id = message.get("id").cloned();
                let params = message
                    .get_mut("params")
                    .map(Value::take)
                    .unwrap_or_default();
                match (message.get("method").and_then(Value::as_str), id) {
                    (Some("exit"), _) => return Ok(()),
                    (Some(method), Some(id)) => (id, server.request(method, params)),
                    (Some(_), None) => continue,
                    (None, id) => (
                        id.unwrap_or_default(),
                        Err(Failure {
                            code: INVALID_REQUEST,
                            message: "missing method".to_owned(),
                        }),
                    ),
                }
            }
            Err(error) => (
                Value::Null,
                Err(Failure {
                    code: PARSE_ERROR,
                    message: error.to_string(),
                }),
            ),
        };
        let response = match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": error.code, "message": error.message},
            }),
        };
        framing::write(&mut output, &response)?;
    }
    Ok(())
}
