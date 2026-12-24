use std::collections::BTreeMap;
use std::io;

use serde::Serialize;

use crate::checker::generated::{
    self, CljsoundFinding as Finding, CljsoundTy as Ty, CljsoundVerdict as Verdict,
};
use crate::parse::{ParsedSource, clojure_parser};
use crate::position::{Lines, Position, Range};
use crate::resolve::{self, WorkspaceContracts};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Emit only context-proven diagnostics suitable for running alongside clojure-lsp
    #[default]
    Parallel,
    /// Emit all diagnostics including standalone top-level literal calls
    Standalone,
}

#[derive(Debug, Serialize)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: u8,
    pub code: &'static str,
    pub source: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Hover {
    pub range: Range,
    pub contents: Markup,
}

#[derive(Debug, Serialize)]
pub struct Markup {
    pub kind: &'static str,
    pub value: String,
}

impl Hover {
    /// Drops the code spans, the only Markdown syntax in a hover.
    pub fn into_plaintext(mut self) -> Self {
        self.contents.kind = "plaintext";
        self.contents.value = self.contents.value.replace('`', "");
        self
    }
}

pub struct Document {
    pub version: i32,
    text: String,
    lines: Lines,
    findings: Vec<Finding>,
}

impl Document {
    pub fn check(text: String, version: i32) -> io::Result<Self> {
        Self::check_with_contracts(text, version, &WorkspaceContracts::default())
    }

    pub fn check_with_contracts(
        text: String,
        version: i32,
        workspace: &WorkspaceContracts,
    ) -> io::Result<Self> {
        let mut parser = clojure_parser().map_err(io::Error::other)?;
        let parsed = ParsedSource::parse(&mut parser, &text)
            .ok_or_else(|| io::Error::other("Clojure parsing did not finish"))?;
        let mut findings: Vec<_> =
            generated::check_module(resolve::resolve_with_contracts(&parsed, workspace))
                .into_iter()
                .flat_map(|(_, findings)| findings)
                .filter(|f| f.span.start < f.span.stop)
                .collect();
        findings.sort_by_key(|f| f.span.start);
        Ok(Self {
            version,
            lines: Lines::new(&text),
            text,
            findings,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn diagnostics(&self, mode: Mode) -> Vec<Diagnostic> {
        self.findings
            .iter()
            .filter_map(|f| {
                if !f.diagnostic || (matches!(mode, Mode::Parallel) && !f.contextual) {
                    return None;
                }
                let (severity, code, mut message) = match &f.verdict {
                    Verdict::DefiniteTypeError {
                        code,
                        expected,
                        actual,
                    } => (
                        1,
                        "definite-type-error",
                        describe_error(code, expected, actual),
                    ),
                    Verdict::PossibleTypeError {
                        code,
                        expected,
                        actual,
                        ..
                    } => (
                        2,
                        "possible-type-error",
                        format!(
                            "Possible type error: {}",
                            describe_error(code, expected, actual)
                        ),
                    ),
                    _ => return None,
                };
                append_assumptions(&mut message, f);
                Some(Diagnostic {
                    range: self.lines.range(&self.text, &f.span)?,
                    severity,
                    code,
                    source: "cljsound",
                    message,
                })
            })
            .collect()
    }

    pub fn hover(&self, p: Position) -> Option<Hover> {
        let offset = self.lines.offset(&self.text, p)? as u64;
        let candidates = self.findings[..self.findings.partition_point(|f| f.span.start <= offset)]
            .iter()
            .filter(|f| offset < f.span.stop)
            .cloned()
            .collect();
        let finding = generated::hover_at(candidates, offset)?;
        let quoted = |ty: &Option<Ty>| format!("`{}`", display_type_detail(ty));
        let mut value = match &finding.verdict {
            Verdict::Accepted { ty } => format!("`{}`", display_type(ty)),
            Verdict::DefiniteTypeError {
                code,
                expected,
                actual,
            } => describe_error_with(code, expected, actual, quoted),
            Verdict::PossibleTypeError { ty, .. } => {
                format!("{} (possible type error)", quoted(ty))
            }
            Verdict::Unchecked { reason } => format!("Unchecked: {}", reason.replace('-', " ")),
        };
        value.push_str(" (cljsound)");
        append_assumptions(&mut value, &finding);
        Some(Hover {
            range: self.lines.range(&self.text, &finding.span)?,
            contents: Markup {
                kind: "markdown",
                value,
            },
        })
    }
}

fn append_assumptions(text: &mut String, finding: &Finding) {
    if finding.contract {
        text.push_str(" (under the Malli input contract)");
    }
    if finding.clantic {
        text.push_str(" (under the Clantic return contract)");
    }
}

pub fn describe_error(op: &str, expected: &Option<Ty>, actual: &Option<Ty>) -> String {
    describe_error_with(op, expected, actual, display_type_detail)
}

fn describe_error_with(
    op: &str,
    expected: &Option<Ty>,
    actual: &Option<Ty>,
    display: impl Fn(&Option<Ty>) -> String,
) -> String {
    if let Some((op, count)) = op.split_once("-arity:") {
        if op == "assoc" {
            return format!("`assoc` expects a map and a key/value pair, got {count} argument(s)");
        }
        let expected = match op {
            "get" => Some("2 or 3"),
            "keyword lookup" => Some("1 or 2"),
            "-" | "<" | "<=" | ">" | ">=" | "==" => Some("at least 1"),
            "inc" | "some?" | "nil?" | "not" | "first" | "rest" | "next" | "count" => Some("1"),
            _ => None,
        };
        match expected {
            Some(expected) => format!("`{op}` expects {expected} argument(s), got {count}"),
            None => format!("`{op}` got {count} argument(s)"),
        }
    } else {
        format!(
            "`{op}` expects {}, got {}",
            display(expected),
            display(actual)
        )
    }
}

fn display_type_detail(ty: &Option<Ty>) -> String {
    ty.as_ref()
        .map_or_else(|| "type too large to display".into(), display_type)
}

pub fn display_type(ty: &Ty) -> String {
    match ty {
        Ty::Never => "Never".into(),
        Ty::Nil => "Nil".into(),
        Ty::Bool => "Bool".into(),
        Ty::Int64 => "Int64".into(),
        Ty::Str => "String".into(),
        Ty::Kw => "Keyword".into(),
        Ty::KwLit { name } => format!(":{name}"),
        Ty::Vector { elem } => format!("Vector ({})", display_type(elem)),
        Ty::Seq { elem } => format!("Seq ({})", display_type(elem)),
        Ty::HmapNil => "{}".into(),
        Ty::HmapOpen => "{..}".into(),
        Ty::HmapCons { .. } | Ty::HmapOpt { .. } => {
            let mut fields = BTreeMap::new();
            let mut rest = ty;
            loop {
                let (key, field, tail) = match rest {
                    Ty::HmapCons { key, value, rest } => (key, display_type(value), rest),
                    Ty::HmapOpt { key, value, rest } if **value == Ty::Never => {
                        (key, "absent".into(), rest)
                    }
                    Ty::HmapOpt { key, value, rest } => {
                        (key, format!("{} (optional)", display_type(value)), rest)
                    }
                    _ => break,
                };
                fields.entry(key).or_insert(field);
                rest = tail;
            }
            let mut parts: Vec<_> = fields
                .into_iter()
                .map(|(k, v)| format!(":{k} {v}"))
                .collect();
            match rest {
                Ty::HmapNil => {}
                Ty::HmapOpen => parts.push("..".into()),
                other => parts.push(format!(".. | {}", display_type(other))),
            }
            format!("{{{}}}", parts.join(", "))
        }
        Ty::Union { .. } => {
            let mut branches = vec![ty];
            let mut types = Vec::new();
            while let Some(branch) = branches.pop() {
                match branch {
                    Ty::Union { left, right } => branches.extend([left.as_ref(), right.as_ref()]),
                    Ty::Never => {}
                    branch => types.push(display_type(branch)),
                }
            }
            types.sort_unstable();
            types.dedup();
            if types.is_empty() {
                "Never".into()
            } else {
                types.join(" | ")
            }
        }
    }
}
