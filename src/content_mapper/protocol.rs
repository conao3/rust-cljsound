//! Wire types for the TypeScript 7.1 content mapper protocol.
//!
//! Field names follow `schemas/contentmapper.schema.json` in `typescript@7.1.2`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const POSITION_ENCODING: &str = "utf-8";
pub const DIAGNOSTIC_SOURCE: &str = "cljsound";

/// Diagnostic code for an unknown mapper option.
pub const UNKNOWN_OPTION: i32 = 1001;
/// Diagnostic code for a mapper option with the wrong JSON type.
pub const INVALID_OPTION_TYPE: i32 = 1002;

/// Hover (1) and Definition (8).
pub const FEATURES: usize = 9;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub position_encodings: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub position_encoding: &'static str,
    pub diagnostic_source: &'static str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenProjectParams {
    pub project_handle: String,
    pub config_file_name: String,
    #[serde(default)]
    pub options: Value,
    #[serde(default)]
    pub compiler_options: Value,
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenProjectResult {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub option_diagnostics: Vec<OptionDiagnostic>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionDiagnostic {
    pub path: Vec<String>,
    pub message_text: String,
    pub code: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransformParams {
    pub project_handle: String,
    pub content: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseProjectParams {
    pub project_handle: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransformResult {
    pub text: String,
    pub extension: &'static str,
    pub mappings: Vec<Segment>,
    /// Mapper-authored errors. The projection skips what it cannot model, so
    /// the array is always empty.
    pub diagnostics: [(); 0],
    pub diagnostic_directives: DiagnosticDirectives,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanMapKind {
    Verbatim = 0,
    Atom = 1,
    Alias = 2,
}

/// `[virtualStart, virtualLength, originalStart, originalLength, kind, features]`
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(into = "[usize; 6]")]
pub struct Segment {
    pub virtual_start: usize,
    pub virtual_length: usize,
    pub original_start: usize,
    pub original_length: usize,
    pub kind: SpanMapKind,
    pub features: usize,
}

impl From<Segment> for [usize; 6] {
    fn from(segment: Segment) -> Self {
        [
            segment.virtual_start,
            segment.virtual_length,
            segment.original_start,
            segment.original_length,
            segment.kind as usize,
            segment.features,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectivePolicy {
    Ignore = 0,
    Expect = 1,
}

/// `[originalStart, originalLength, virtualStart, virtualEnd, policy]`
///
/// An expect directive omits its index and so selects the only entry of
/// `unusedExpectDirectiveDiagnostics`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(into = "[usize; 5]")]
pub struct Directive {
    pub original_start: usize,
    pub original_length: usize,
    pub virtual_start: usize,
    pub virtual_end: usize,
    pub policy: DirectivePolicy,
}

impl From<Directive> for [usize; 5] {
    fn from(directive: Directive) -> Self {
        [
            directive.original_start,
            directive.original_length,
            directive.virtual_start,
            directive.virtual_end,
            directive.policy as usize,
        ]
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticDirectives {
    pub unused_expect_directive_diagnostics: [UnusedExpectDiagnostic; 1],
    pub directives: Vec<Directive>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnusedExpectDiagnostic {
    pub code: i32,
    pub message_text: &'static str,
}

/// Mirrors the code TypeScript uses for an unused `@ts-expect-error`.
pub const UNUSED_EXPECT: UnusedExpectDiagnostic = UnusedExpectDiagnostic {
    code: 2578,
    message_text: "Unused '@cljsound-ts-expect-error' directive.",
};
