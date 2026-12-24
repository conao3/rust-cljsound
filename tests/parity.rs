use std::process::Command;

use cljsound::checker::generated::{
    CljsoundCollectionOp as C, CljsoundCoreExpr as E, CljsoundNumericOp as N, CljsoundSpan as Span,
    CljsoundTy as T, CljsoundVerdict as V, check_module, hover_at,
};

fn tag(v: V) -> String {
    match v {
        V::Accepted { ty: T::Int64 } => "accepted:Int64".into(),
        V::Accepted { ty: T::Nil } => "accepted:Nil".into(),
        V::DefiniteTypeError {
            code,
            expected: Some(T::Int64),
            actual: Some(T::Nil),
        } => format!("definite:{code}:Nil"),
        V::DefiniteTypeError {
            code,
            expected: Some(T::Str),
            actual: Some(T::Nil),
        } => format!("definite:{code}:String<-Nil"),
        V::PossibleTypeError {
            code,
            expected: Some(T::HmapCons { .. } | T::HmapOpt { .. }),
            ..
        } => format!("possible-map:{code}"),
        V::PossibleTypeError {
            code,
            expected: Some(T::Int64),
            actual: Some(T::Union { left, right }),
            ty: Some(T::Int64),
        } if matches!((left.as_ref(), right.as_ref()), (T::Int64, T::Str)) => {
            format!("possible:{code}:Int64|String")
        }
        V::DefiniteTypeError {
            code,
            expected: Some(T::HmapOpt { .. }),
            ..
        } => format!("definite-map:{code}"),
        V::Accepted { .. } => "accepted".into(),
        V::Unchecked { reason } => format!("unchecked:{reason}"),
        other => panic!("unexpected verdict: {other:?}"),
    }
}

fn optional_n() -> T {
    T::HmapOpt {
        key: "n".into(),
        value: Box::new(T::Int64),
        rest: Box::new(T::HmapOpen),
    }
}

fn check_optional(value: E) -> E {
    E::CheckArg {
        callee: "h".into(),
        expected: optional_n(),
        arg: Box::new(E::Entry {
            key: "n".into(),
            value: Box::new(value),
            rest: Box::new(E::EmptyMap),
        }),
    }
}

#[test]
#[ignore = "requires Lake and Lean; make check runs this test"]
fn same_ast_has_the_same_verdicts_and_hover_in_lean_and_rust() {
    let root = env!("CARGO_MANIFEST_DIR");
    let lean = Command::new("lake")
        .current_dir(root)
        .args([
            "-d",
            "lean",
            "env",
            "lean",
            "--run",
            &format!("{root}/tests/Parity.lean"),
        ])
        .output()
        .unwrap();
    assert!(
        lean.status.success(),
        "{}",
        String::from_utf8_lossy(&lean.stderr)
    );

    let inc = |arg| E::Inc { arg: Box::new(arg) };
    let at = |start, stop, expr| E::At {
        span: Span { start, stop },
        expr: Box::new(expr),
    };
    let var0 = || E::Var {
        index: 0usize.into(),
    };
    let check_str = |arg| E::CheckArg {
        callee: "f".into(),
        expected: T::Str,
        arg: Box::new(arg),
    };
    let maybe_str = T::Union {
        left: Box::new(T::Nil),
        right: Box::new(T::Str),
    };
    let checked = check_module(vec![
        at(0, 12, inc(at(5, 6, E::Int64 { value: 7 }))),
        inc(E::Nil),
        inc(E::IfE {
            test: Box::new(E::Bool { value: false }),
            yes: Box::new(E::Int64 { value: 7 }),
            no: Box::new(E::Str { value: "s".into() }),
        }),
        E::Unchecked {
            reason: "external".into(),
        },
        E::Get {
            map: Box::new(E::Entry {
                key: "n".into(),
                value: Box::new(E::Nil),
                rest: Box::new(E::EmptyMap),
            }),
            key: Box::new(E::Kw { name: "n".into() }),
            fallback: Box::new(E::Int64 { value: 0 }),
        },
        E::Collection {
            op: C::Count,
            arg: Box::new(E::Conj {
                coll: Box::new(E::VectorCons {
                    value: Box::new(E::Nil),
                    rest: Box::new(E::EmptyVector),
                }),
                item: Box::new(E::Str { value: "s".into() }),
            }),
        },
        E::Get {
            map: Box::new(E::Assoc {
                map: Box::new(E::Nil),
                key: Box::new(E::Kw { name: "n".into() }),
                value: Box::new(E::Numeric {
                    op: N::Add,
                    left: Box::new(E::Int64 { value: 4 }),
                    right: Box::new(E::Int64 { value: 2 }),
                }),
            }),
            key: Box::new(E::Kw { name: "n".into() }),
            fallback: Box::new(E::Nil),
        },
        E::AssumeInputs {
            inputs: vec![Some(T::Int64)],
            body: Box::new(at(
                20,
                27,
                inc(E::Var {
                    index: 0usize.into(),
                }),
            )),
        },
        E::AssumeInputs {
            inputs: vec![
                Some(T::HmapCons {
                    key: "n".into(),
                    value: Box::new(T::Int64),
                    rest: Box::new(T::HmapOpen),
                }),
                None,
            ],
            body: Box::new(at(
                30,
                42,
                inc(E::Get {
                    map: Box::new(E::DestructMap {
                        arg: Box::new(E::Var {
                            index: 0usize.into(),
                        }),
                    }),
                    key: Box::new(E::Kw { name: "n".into() }),
                    fallback: Box::new(E::Nil),
                }),
            )),
        },
        E::AssumeCall {
            clantic: false,
            call_span: Span {
                start: 50,
                stop: 60,
            },
            args: Box::new(at(
                52,
                58,
                E::CheckArg {
                    callee: "f".into(),
                    expected: T::Int64,
                    arg: Box::new(E::Nil),
                },
            )),
            ret: T::Int64,
            body: Box::new(at(
                61,
                68,
                inc(E::Var {
                    index: 0usize.into(),
                }),
            )),
        },
        E::AssumeCall {
            clantic: true,
            call_span: Span {
                start: 110,
                stop: 120,
            },
            args: Box::new(at(112, 118, inc(E::Nil))),
            ret: T::Nil,
            body: Box::new(at(121, 128, inc(var0()))),
        },
        E::OrE {
            left: Box::new(E::Nil),
            right: Box::new(E::Int64 { value: 1 }),
        },
        E::AndE {
            left: Box::new(E::Int64 { value: 1 }),
            right: Box::new(E::Nil),
        },
        E::AssumeInputs {
            inputs: vec![Some(T::Union {
                left: Box::new(T::Nil),
                right: Box::new(T::Int64),
            })],
            body: Box::new(E::OrE {
                left: Box::new(E::NotE {
                    arg: Box::new(E::SomeQ {
                        arg: Box::new(E::Var {
                            index: 0usize.into(),
                        }),
                    }),
                }),
                right: Box::new(at(
                    70,
                    80,
                    inc(E::Var {
                        index: 0usize.into(),
                    }),
                )),
            }),
        },
        E::CheckArg {
            callee: "g".into(),
            expected: T::HmapCons {
                key: "a".into(),
                value: Box::new(T::Int64),
                rest: Box::new(T::HmapOpen),
            },
            arg: Box::new(E::Entry {
                key: "a".into(),
                value: Box::new(E::Int64 { value: 1 }),
                rest: Box::new(E::Entry {
                    key: "a".into(),
                    value: Box::new(E::Str { value: "s".into() }),
                    rest: Box::new(E::EmptyMap),
                }),
            }),
        },
        E::AssumeInputs {
            inputs: vec![Some(maybe_str.clone())],
            body: Box::new(E::IfE {
                test: Box::new(E::SomeQ {
                    arg: Box::new(var0()),
                }),
                yes: Box::new(E::Bool { value: false }),
                no: Box::new(at(90, 99, check_str(var0()))),
            }),
        },
        E::AssumeInputs {
            inputs: vec![Some(maybe_str)],
            body: Box::new(E::OrE {
                left: Box::new(var0()),
                right: Box::new(at(100, 109, check_str(var0()))),
            }),
        },
        check_optional(E::Str { value: "s".into() }),
        check_optional(E::Int64 { value: 1 }),
        E::CheckArg {
            callee: "h".into(),
            expected: optional_n(),
            arg: Box::new(E::EmptyMap),
        },
        E::AssumeInputs {
            inputs: vec![Some(optional_n())],
            body: Box::new(at(
                130,
                140,
                inc(E::Get {
                    map: Box::new(var0()),
                    key: Box::new(E::Kw { name: "n".into() }),
                    fallback: Box::new(E::Int64 { value: 0 }),
                }),
            )),
        },
    ]);
    let (verdicts, findings): (Vec<_>, Vec<_>) = checked.into_iter().unzip();
    let mut lines: Vec<_> = verdicts.into_iter().map(tag).collect();
    let findings: Vec<_> = findings.into_iter().flatten().collect();
    for cursor in [4, 5, 6, 12, 20, 30, 52, 61, 70, 90, 100, 110, 112, 121, 130] {
        lines.push(match hover_at(findings.clone(), cursor) {
            Some(f) => format!(
                "{}:{}:{}:{}:{}",
                f.span.start,
                f.span.stop,
                tag(f.verdict),
                f.contract,
                f.clantic
            ),
            None => "not-found".into(),
        });
    }
    assert_eq!(
        String::from_utf8(lean.stdout).unwrap(),
        format!("{}\n", lines.join("\n"))
    );
}

fn non_trivia_children<'a>(node: tree_sitter::Node<'a>) -> Vec<tree_sitter::Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !matches!(child.kind(), "comment" | "dis_expr"))
        .collect()
}

fn extract_oracle_clj_cases(source: &str) -> Vec<(String, String)> {
    let mut parser = cljsound::parse::clojure_parser().unwrap();
    let parsed = cljsound::parse::ParsedSource::parse(&mut parser, source).unwrap();
    assert!(!parsed.root().has_error());

    for top in non_trivia_children(parsed.root()) {
        if top.kind() != "list_lit" {
            continue;
        }
        let items = non_trivia_children(top);
        if items.len() == 3
            && items[0].utf8_text(source.as_bytes()).unwrap() == "def"
            && items[1].utf8_text(source.as_bytes()).unwrap() == "cases"
            && items[2].kind() == "vec_lit"
        {
            return non_trivia_children(items[2])
                .into_iter()
                .map(|entry| {
                    let pair = non_trivia_children(entry);
                    assert_eq!(pair.len(), 2);
                    let label = pair[0]
                        .utf8_text(source.as_bytes())
                        .unwrap()
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap()
                        .to_owned();
                    let form = pair[1]
                        .utf8_text(source.as_bytes())
                        .unwrap()
                        .strip_prefix('\'')
                        .unwrap()
                        .to_owned();
                    (label, form)
                })
                .collect();
        }
    }
    panic!("(def cases [...]) not found in tests/oracle.clj");
}

fn ty_allows_outcome(ty: &T, outcome: &str) -> bool {
    match ty {
        T::Union { left, right } => {
            ty_allows_outcome(left, outcome) || ty_allows_outcome(right, outcome)
        }
        T::Nil => outcome == "nil",
        T::Bool => outcome.starts_with("bool:"),
        T::Int64 => outcome.starts_with("int:") || outcome == "overflow",
        T::Str => outcome.starts_with("string:"),
        _ => false,
    }
}

#[test]
#[ignore = "requires Lake and Lean; make check runs this test"]
fn oracle_clj_lowering_agrees_with_live_lean_oracle() {
    let root = env!("CARGO_MANIFEST_DIR");
    let lean = Command::new("lake")
        .current_dir(root)
        .args([
            "-d",
            "lean",
            "env",
            "lean",
            "--run",
            &format!("{root}/tests/Oracle.lean"),
        ])
        .output()
        .unwrap();
    assert!(
        lean.status.success(),
        "{}",
        String::from_utf8_lossy(&lean.stderr)
    );

    let oracle_stdout = String::from_utf8(lean.stdout).unwrap();
    let lean_rows: Vec<(&str, &str)> = oracle_stdout
        .lines()
        .map(|line| line.split_once('\t').expect("TSV line from Oracle.lean"))
        .collect();
    let clj_cases = extract_oracle_clj_cases(include_str!("oracle.clj"));
    assert_eq!(clj_cases.len(), lean_rows.len());

    let dead_branch_cases = [
        "when-let-nil",
        "when-false",
        "and-short-circuit",
        "or-short-circuit",
        "lt-short-circuit",
    ];

    let mut parser = cljsound::parse::clojure_parser().unwrap();
    for ((label, form), (lean_label, outcome)) in clj_cases.iter().zip(lean_rows.iter()) {
        assert_eq!(label, lean_label);
        let parsed = cljsound::parse::ParsedSource::parse(&mut parser, form).unwrap();
        assert!(
            !parsed.root().has_error(),
            "syntax error in {label}: {form}"
        );
        let exprs = cljsound::resolve::resolve(&parsed);
        assert_eq!(exprs.len(), 1);
        let (verdict, findings) = check_module(exprs).into_iter().next().unwrap();

        let mut definite_ops = Vec::new();
        if let V::DefiniteTypeError { ref code, .. } = verdict {
            let op = code.split_once("-arity:").map_or(code.as_str(), |(o, _)| o);
            definite_ops.push(op.to_owned());
        }
        for finding in &findings {
            if finding.diagnostic
                && let V::DefiniteTypeError { ref code, .. } = finding.verdict
            {
                let op = code.split_once("-arity:").map_or(code.as_str(), |(o, _)| o);
                if !definite_ops.iter().any(|existing| existing == op) {
                    definite_ops.push(op.to_owned());
                }
            }
        }

        if let Some(expected_op) = outcome.strip_prefix("type-error:") {
            assert!(
                !matches!(verdict, V::Accepted { .. }),
                "error case {label} ({form}) must not be Accepted"
            );
            assert!(
                definite_ops.iter().any(|op| op == expected_op),
                "case {label} ({form}): expected `{expected_op}`, got {definite_ops:?} ({verdict:?})"
            );
        } else if dead_branch_cases.contains(&label.as_str()) {
            assert!(
                !matches!(verdict, V::Accepted { .. }),
                "short-circuit dead-branch case {label} ({form}) should not be Accepted"
            );
        } else {
            assert!(
                definite_ops.is_empty(),
                "valid case {label} ({form}) produced false positive {definite_ops:?}"
            );
            match &verdict {
                V::Accepted { ty } => assert!(
                    ty_allows_outcome(ty, outcome),
                    "case {label} ({form}): inferred {ty:?} does not cover oracle outcome `{outcome}`"
                ),
                other => panic!("case {label} ({form}) expected Accepted, got {other:?}"),
            }
        }
    }
}
