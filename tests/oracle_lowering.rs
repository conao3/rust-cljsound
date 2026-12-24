use std::collections::HashMap;

use cljsound::checker::generated::{CljsoundTy as Ty, CljsoundVerdict as Verdict, check_module};
use cljsound::parse::{ParsedSource, clojure_parser};
use cljsound::resolve;
use tree_sitter::Node;

const ORACLE_CLJ: &str = include_str!("oracle.clj");
const ORACLE_LEAN: &str = include_str!("Oracle.lean");

fn non_trivia_children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !matches!(child.kind(), "comment" | "dis_expr"))
        .collect()
}

fn extract_oracle_clj_cases(source: &str) -> Vec<(String, String)> {
    let mut parser = clojure_parser().expect("clojure parser");
    let parsed = ParsedSource::parse(&mut parser, source).expect("parsed oracle.clj");
    assert!(
        !parsed.root().has_error(),
        "tests/oracle.clj must parse without syntax errors"
    );

    for top in non_trivia_children(parsed.root()) {
        if top.kind() != "list_lit" {
            continue;
        }
        let items = non_trivia_children(top);
        if items.len() != 3 {
            continue;
        }
        let head = items[0].utf8_text(source.as_bytes()).unwrap();
        let name = items[1].utf8_text(source.as_bytes()).unwrap();
        if head == "def" && name == "cases" && items[2].kind() == "vec_lit" {
            let mut out = Vec::new();
            for entry in non_trivia_children(items[2]) {
                assert_eq!(entry.kind(), "vec_lit", "oracle case entry must be vector");
                let pair = non_trivia_children(entry);
                assert_eq!(pair.len(), 2, "oracle case vector must have 2 elements");
                assert_eq!(pair[0].kind(), "str_lit");
                assert_eq!(pair[1].kind(), "quoting_lit");
                let raw_label = pair[0].utf8_text(source.as_bytes()).unwrap();
                let label = raw_label
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .expect("quoted case label")
                    .to_owned();
                let raw_quoted = pair[1].utf8_text(source.as_bytes()).unwrap();
                let form = raw_quoted
                    .strip_prefix('\'')
                    .expect("single-quoted oracle form")
                    .to_owned();
                out.push((label, form));
            }
            return out;
        }
    }
    panic!("(def cases [...]) not found in tests/oracle.clj");
}

fn extract_oracle_lean_labels(source: &str) -> Vec<String> {
    let body = source
        .split_once("casesToCompare : List (String × CoreExpr) :=")
        .expect("casesToCompare header in tests/Oracle.lean")
        .1
        .split_once("private def observe")
        .expect("observe definition in tests/Oracle.lean")
        .0;

    let mut labels = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim_start();
        let rest = trimmed
            .strip_prefix("[ (\"")
            .or_else(|| trimmed.strip_prefix(", (\""));
        if let Some(rest) = rest {
            let (label, _) = rest
                .split_once('"')
                .expect("closing quote on Oracle.lean case label");
            labels.push(label.to_owned());
        }
    }
    labels
}

fn operator_from_code(code: &str) -> &str {
    match code.split_once("-arity:") {
        Some((op, _)) => op,
        None => code,
    }
}

fn ty_allows_nil(ty: &Ty) -> bool {
    match ty {
        Ty::Nil => true,
        Ty::Union { left, right } => ty_allows_nil(left) || ty_allows_nil(right),
        _ => false,
    }
}

fn ty_allows_bool(ty: &Ty) -> bool {
    match ty {
        Ty::Bool => true,
        Ty::Union { left, right } => ty_allows_bool(left) || ty_allows_bool(right),
        _ => false,
    }
}

fn ty_allows_int64(ty: &Ty) -> bool {
    match ty {
        Ty::Int64 => true,
        Ty::Union { left, right } => ty_allows_int64(left) || ty_allows_int64(right),
        _ => false,
    }
}

fn ty_allows_str(ty: &Ty) -> bool {
    match ty {
        Ty::Str => true,
        Ty::Union { left, right } => ty_allows_str(left) || ty_allows_str(right),
        _ => false,
    }
}

#[test]
fn oracle_clj_and_oracle_lean_share_exact_case_list_and_lower_consistently() {
    let cases = extract_oracle_clj_cases(ORACLE_CLJ);
    let lean_labels = extract_oracle_lean_labels(ORACLE_LEAN);
    let clj_labels: Vec<String> = cases.iter().map(|(label, _)| label.clone()).collect();
    assert_eq!(
        clj_labels, lean_labels,
        "tests/oracle.clj and tests/Oracle.lean case labels must match 1-to-1"
    );
    assert_eq!(cases.len(), 102);

    let expected_type_errors: HashMap<&str, &str> = HashMap::from([
        ("inc-string", "inc"),
        ("inc-nil", "inc"),
        ("inc-bool", "inc"),
        ("inc-keyword", "inc"),
        ("inc-map", "inc"),
        ("inc-arity", "inc"),
        ("get-arity", "get"),
        ("keyword-arity", "keyword lookup"),
        ("some-arity", "some?"),
        ("eager-default", "inc"),
        ("mul-unary-string", "*"),
        ("lt-first-pair-type", "<"),
        ("add-variadic-type", "+"),
        ("add-type-error", "+"),
        ("lt-arity", "<"),
        ("contract-absent-key", "inc"),
        ("destruct-map-or-present-nil", "inc"),
        ("and-type-error", "inc"),
        ("not-arity", "not"),
        ("nil?-arity", "nil?"),
        ("if-some?-else-nil", "inc"),
        ("or-local-nil", "inc"),
        ("and-nil?-operand", "inc"),
    ]);

    // These 4 cases succeed dynamically via short-circuiting while containing an intentional
    // static type error inside the unreached user-written branch.
    let dead_branch_errors: HashMap<&str, &str> = HashMap::from([
        ("when-let-nil", "inc"),
        ("when-false", "inc"),
        ("and-short-circuit", "inc"),
        ("or-short-circuit", "inc"),
    ]);

    let mut parser = clojure_parser().expect("clojure parser");
    for (label, form) in &cases {
        let parsed = ParsedSource::parse(&mut parser, form)
            .unwrap_or_else(|| panic!("failed to parse oracle case {label}: {form}"));
        assert!(
            !parsed.root().has_error(),
            "oracle case {label} has syntax error: {form}"
        );

        let exprs = resolve::resolve(&parsed);
        assert_eq!(
            exprs.len(),
            1,
            "oracle case {label} must lower to one top-level CoreExpr"
        );

        let (verdict, findings) = check_module(exprs).into_iter().next().unwrap();
        let mut definite_ops = Vec::new();
        if let Verdict::DefiniteTypeError { ref code, .. } = verdict {
            definite_ops.push(operator_from_code(code).to_owned());
        }
        for finding in &findings {
            if !finding.diagnostic {
                continue;
            }
            match &finding.verdict {
                Verdict::DefiniteTypeError { code, .. } => {
                    let op = operator_from_code(code).to_owned();
                    if !definite_ops.contains(&op) {
                        definite_ops.push(op);
                    }
                }
                Verdict::PossibleTypeError { code, .. } => {
                    panic!(
                        "closed concrete oracle case {label} ({form}) unexpectedly produced PossibleTypeError({code})"
                    );
                }
                _ => {}
            }
        }

        if label == "lt-short-circuit" {
            // Comparison chains intentionally omit diagnostic spans on later pairs because an
            // earlier pair may short-circuit to false at runtime, while keeping the overall
            // expression blocked rather than unsoundly accepted.
            assert!(
                matches!(&verdict, Verdict::Unchecked { reason } if reason == "subexpression-error"),
                "lt-short-circuit expected blocked subexpression verdict, got {verdict:?}"
            );
            assert!(
                definite_ops.is_empty(),
                "lt-short-circuit must not report false-positive diagnostic, got {definite_ops:?}"
            );
        } else if let Some(&expected_op) = expected_type_errors
            .get(label.as_str())
            .or_else(|| dead_branch_errors.get(label.as_str()))
        {
            assert!(
                !matches!(verdict, Verdict::Accepted { .. }),
                "error oracle case {label} ({form}) must not be Accepted"
            );
            assert!(
                definite_ops.iter().any(|op| op == expected_op),
                "oracle case {label} ({form}) expected DefiniteTypeError for `{expected_op}`, got verdict={verdict:?}, definite_ops={definite_ops:?}"
            );
        } else {
            assert!(
                definite_ops.is_empty(),
                "valid oracle case {label} ({form}) produced false-positive DefiniteTypeError: {definite_ops:?}"
            );
            match &verdict {
                Verdict::Accepted { ty } => {
                    // Basic sanity check that accepted type is inhabited (not Never).
                    assert!(
                        ty_allows_nil(ty)
                            || ty_allows_bool(ty)
                            || ty_allows_int64(ty)
                            || ty_allows_str(ty)
                            || matches!(
                                ty,
                                Ty::Kw
                                    | Ty::KwLit { .. }
                                    | Ty::HmapNil
                                    | Ty::HmapOpen
                                    | Ty::HmapCons { .. }
                                    | Ty::HmapOpt { .. }
                                    | Ty::Vector { .. }
                                    | Ty::Seq { .. }
                            ),
                        "accepted oracle case {label} ({form}) inferred uninhabited type {ty:?}"
                    );
                }
                other => panic!(
                    "valid oracle case {label} ({form}) was not accepted after lowering: {other:?}"
                ),
            }
        }
    }
}
