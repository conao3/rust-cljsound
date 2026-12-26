use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use cljsound::checker::generated::{
    self, CljsoundCoreExpr as Expr, CljsoundFinding as Finding, CljsoundVerdict as Verdict,
};
use cljsound::document::{Document, Mode};
use cljsound::parse::{ParsedSource, clojure_parser};
use cljsound::position::Lines;
use cljsound::resolve;
use serde::Serialize;
use tree_sitter::Node;

type ByteRange = (u64, u64);

#[derive(Debug, Default, Serialize)]
struct Calls {
    total: usize,
    resolved: usize,
    accepted: usize,
    definite_errors: usize,
    possible_errors: usize,
    inferred_types: usize,
    exact_typed_hovers: usize,
    limitations: BTreeMap<String, usize>,
}

fn range(node: Node<'_>) -> ByteRange {
    (node.start_byte() as u64, node.end_byte() as u64)
}

fn nodes(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    node.named_children(&mut node.walk())
        .collect::<Vec<_>>()
        .into_iter()
        .filter(|n| !matches!(n.kind(), "comment" | "dis_expr"))
}

fn call<'a>(node: Node<'_>, text: &'a str) -> Option<&'a str> {
    if node.kind() != "list_lit" {
        return None;
    }
    let head = nodes(node).next()?;
    let raw = &text[head.byte_range()];
    if head.kind() == "kwd_lit" {
        return Some("keyword lookup");
    }
    let name = raw.strip_prefix("clojure.core/").unwrap_or(raw);
    matches!(
        name,
        "dec"
            | "zero?"
            | "pos?"
            | "neg?"
            | "identity"
            | "second"
            | "ffirst"
            | "nfirst"
            | "fnext"
            | "nnext"
            | "last"
            | "seq"
            | "vec"
            | "empty?"
            | "boolean?"
            | "integer?"
            | "int?"
            | "number?"
            | "string?"
            | "keyword?"
            | "vector?"
            | "map?"
            | "seq?"
            | "coll?"
            | "sequential?"
            | "true?"
            | "false?"
            | "boolean"
            | "vector"
            | "list"
            | "hash-map"
            | "contains?"
            | "mapv"
            | "reduce"
            | "into"
            | "inc"
            | "get"
            | "some?"
            | "first"
            | "rest"
            | "next"
            | "count"
            | "assoc"
            | "conj"
            | "+"
            | "-"
            | "*"
            | "<"
            | "<="
            | ">"
            | ">="
            | "=="
    )
    .then_some(name)
}

fn lowered(exprs: &[Expr]) -> HashMap<ByteRange, &Expr> {
    let mut sites = HashMap::new();
    let mut stack: Vec<_> = exprs.iter().collect();
    while let Some(expr) = stack.pop() {
        match expr {
            Expr::At { span, expr } => {
                sites.insert((span.start, span.stop), expr.as_ref());
                stack.push(expr);
            }
            Expr::Entry { value, rest, .. }
            | Expr::VectorCons { value, rest }
            | Expr::Numeric {
                left: value,
                right: rest,
                ..
            }
            | Expr::Conj {
                coll: value,
                item: rest,
            }
            | Expr::LetE {
                value, body: rest, ..
            }
            | Expr::Seq { first: value, rest }
            | Expr::AndE {
                left: value,
                right: rest,
            }
            | Expr::OrE {
                left: value,
                right: rest,
            } => stack.extend([value.as_ref(), rest.as_ref()]),
            Expr::IfE { test, yes, no } => stack.extend([test.as_ref(), yes.as_ref(), no.as_ref()]),
            Expr::Get { map, key, fallback }
            | Expr::Assoc {
                map,
                key,
                value: fallback,
            } => {
                stack.extend([map.as_ref(), key.as_ref(), fallback.as_ref()]);
            }
            Expr::Inc { arg }
            | Expr::SomeQ { arg }
            | Expr::NotE { arg }
            | Expr::Collection { arg, .. }
            | Expr::NumericIdentity { arg, .. }
            | Expr::DestructMap { arg }
            | Expr::CheckArg { arg, .. }
            | Expr::ContractCall { args: arg }
            | Expr::AssumeInputs { body: arg, .. } => stack.push(arg),
            Expr::AssumeCall { args, body, .. } => stack.extend([args.as_ref(), body.as_ref()]),
            _ => {}
        }
    }
    sites
}

fn limitation(
    node: Node<'_>,
    finding: Option<&Finding>,
    sites: &HashMap<ByteRange, &Expr>,
    text: &str,
) -> String {
    if let Some(Finding {
        verdict: Verdict::Unchecked { reason },
        ..
    }) = finding
    {
        return reason.clone();
    }
    let mut parent = node.parent();
    while let Some(ancestor) = parent {
        if let Some(Expr::Unchecked { reason }) = sites.get(&range(ancestor)) {
            let detail = if ancestor.kind() == "list_lit" {
                nodes(ancestor)
                    .next()
                    .filter(|head| head.kind() == "sym_lit")
                    .map(|head| &text[head.byte_range()])
            } else {
                Some(ancestor.kind())
            };
            return detail.map_or_else(|| reason.clone(), |head| format!("{reason}: {head}"));
        }
        parent = ancestor.parent();
    }
    "no-exact-finding".into()
}

fn measure(source: &str, counts: &mut BTreeMap<String, Calls>) -> serde_json::Value {
    let parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), source).unwrap();
    let exprs = resolve::resolve(&parsed);
    let findings: HashMap<_, _> = generated::check_module(exprs.clone())
        .into_iter()
        .flat_map(|(_, fs)| fs)
        .map(|f| ((f.span.start, f.span.stop), f))
        .collect();
    let sites = lowered(&exprs);
    let document = Document::check(source.into(), 1).unwrap();
    let lines = Lines::new(source);
    let mut stack = vec![parsed.root()];
    let mut hovers = Vec::new();
    let mut expression_hovers = Vec::new();
    while let Some(node) = stack.pop() {
        if matches!(
            node.kind(),
            "quoting_lit" | "syn_quoting_lit" | "var_quoting_lit" | "meta_lit" | "old_meta_lit"
        ) || (node.kind() == "list_lit"
            && nodes(node).next().is_some_and(|h| {
                matches!(&source[h.byte_range()], "quote" | "ns" | "clojure.core/ns")
            }))
        {
            continue;
        }
        stack.extend(nodes(node));
        let span = range(node);
        let finding = findings.get(&span);
        let verdict = finding.map(|f| &f.verdict);
        let has_type = matches!(
            verdict,
            Some(Verdict::Accepted { .. } | Verdict::PossibleTypeError { ty: Some(_), .. })
        );
        let typed_hover = || {
            if !has_type {
                return None;
            }
            let call_range = lines
                .range(
                    source,
                    &generated::CljsoundSpan {
                        start: span.0,
                        stop: span.1,
                    },
                )
                .unwrap();
            document.hover(call_range.start).filter(|hover| {
                hover.range == call_range && !hover.contents.value.starts_with("Unchecked: ")
            })
        };
        let Some(op) = call(node, source) else {
            if matches!(node.kind(), "list_lit" | "map_lit" | "vec_lit")
                && matches!(verdict, Some(Verdict::Accepted { .. }))
                && let Some(hover) = typed_hover()
            {
                expression_hovers.push(hover);
            }
            continue;
        };
        let stats = counts.entry(op.into()).or_default();
        stats.total += 1;
        stats.resolved += usize::from(
            matches!(
                sites.get(&span),
                Some(
                    Expr::Get { .. }
                        | Expr::Inc { .. }
                        | Expr::SomeQ { .. }
                        | Expr::Collection { .. }
                        | Expr::Assoc { .. }
                        | Expr::Conj { .. }
                        | Expr::Numeric { .. }
                        | Expr::NumericIdentity { .. }
                        | Expr::EmptyVector
                        | Expr::Int64 { .. }
                        | Expr::At { .. }
                        | Expr::VectorCons { .. }
                        | Expr::EmptyMap
                        | Expr::LetE { .. }
                        | Expr::WrongArity { .. }
                )
            ) || (matches!(op, "<" | ">" | "<=" | ">=" | "==")
                && matches!(sites.get(&span), Some(Expr::Seq { .. }))),
        );
        match verdict {
            Some(Verdict::Accepted { .. }) => stats.accepted += 1,
            Some(Verdict::DefiniteTypeError { .. }) => stats.definite_errors += 1,
            Some(Verdict::PossibleTypeError { .. }) => stats.possible_errors += 1,
            _ => {
                *stats
                    .limitations
                    .entry(limitation(node, finding, &sites, source))
                    .or_default() += 1
            }
        }
        stats.inferred_types += usize::from(has_type);
        if let Some(hover) = typed_hover() {
            stats.exact_typed_hovers += 1;
            hovers.push(serde_json::json!({"op": op, "hover": hover}));
        }
    }
    serde_json::json!({
        "parse_error": parsed.root().has_error(),
        "parallel": document.diagnostics(Mode::Parallel),
        "standalone": document.diagnostics(Mode::Standalone),
        "hovers": hovers,
        "other_expression_hovers": expression_hovers,
    })
}

#[test]
fn distinguishes_unreached_calls_from_resolved_calls_without_types() {
    let mut counts = BTreeMap::new();
    let observations = measure(
        "(defn f [x] (inc x)) (defn g [inc] (inc 3)) '(inc 4) [(inc 5)] (inc 6)",
        &mut counts,
    );
    let inc = &counts["inc"];
    assert_eq!(
        (
            inc.total,
            inc.resolved,
            inc.accepted,
            inc.exact_typed_hovers
        ),
        (4, 3, 2, 2)
    );
    assert_eq!(inc.limitations.values().sum::<usize>(), 2);
    assert_eq!(observations["parallel"], serde_json::json!([]));
}

#[test]
fn reports_a_diagnostic_without_counting_its_hover_as_a_type() {
    let mut counts = BTreeMap::new();
    let observations = measure("(let [m {:n nil}] (inc (get m :n 0)))", &mut counts);
    assert_eq!(counts["inc"].definite_errors, 1);
    assert_eq!(counts["inc"].inferred_types, 0);
    assert_eq!(counts["inc"].exact_typed_hovers, 0);
    assert_eq!(counts["get"].exact_typed_hovers, 1);
    assert_eq!(observations["parallel"][0]["code"], "definite-type-error");
}

fn clj_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            clj_files(&entry.path(), files);
        } else if kind.is_file() && entry.path().extension().is_some_and(|ext| ext == "clj") {
            files.push(entry.path());
        }
    }
}

#[test]
#[ignore = "requires an external Clojure corpus"]
fn measure_corpus() {
    let root = PathBuf::from(std::env::var_os("CLJSOUND_CORPUS_ROOT").unwrap());
    let output = PathBuf::from(std::env::var_os("CLJSOUND_CORPUS_OUTPUT").unwrap());
    let mut files = Vec::new();
    clj_files(&root, &mut files);
    files.sort_unstable();
    assert!(!files.is_empty(), "No .clj files in {}", root.display());
    let mut counts = BTreeMap::new();
    let observations: BTreeMap<_, _> = files
        .iter()
        .map(|path| {
            let source = fs::read_to_string(path).unwrap();
            (
                path.strip_prefix(&root).unwrap(),
                measure(&source, &mut counts),
            )
        })
        .collect();
    let report = serde_json::json!({"calls": counts, "files": observations});
    serde_json::to_writer_pretty(fs::File::create(output).unwrap(), &report).unwrap();
}

#[test]
fn opaque_callbacks_do_not_count_as_verified_calls() {
    let mut counts = BTreeMap::new();
    measure(
        "(mapv f [(dec 2)]) (mapv inc [1]) (into {} [(vec [])]) (reduce f [])",
        &mut counts,
    );
    assert_eq!(counts["mapv"].resolved, 1);
    assert_eq!(counts["into"].resolved, 0);
    assert_eq!(counts["reduce"].resolved, 0);
    assert_eq!(counts["dec"].inferred_types, 1);
    assert_eq!(counts["vec"].inferred_types, 1);
}
