use cljsound::checker::generated::{self, CljsoundTy as T, CljsoundVerdict as V};
use cljsound::document::{Document, Mode};
use cljsound::parse::{ParsedSource, clojure_parser};
use cljsound::{position::Position, resolve};

fn check(source: &str) -> V {
    let parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), source).unwrap();
    generated::check_module(resolve::resolve(&parsed))
        .pop()
        .unwrap()
        .0
}

#[test]
fn lookup_distinguishes_absent_and_present_nil() {
    for source in [
        "(let [m {:n 7}] (inc (get m :n)))",
        "(let [m {}] (inc (get m :n 0)))",
        "(let [m {:n 7}] (inc (:n m)))",
        "(inc (:n {} 0))",
    ] {
        assert!(
            matches!(check(source), V::Accepted { ty: T::Int64 }),
            "{source}"
        );
    }
    for (source, expected) in [
        ("(let [m {:n \"7\"}] (inc (get m :n)))", "string"),
        ("(let [m {:n nil}] (inc (get m :n 0)))", "nil"),
    ] {
        match (check(source), expected) {
            (
                V::DefiniteTypeError {
                    actual: Some(T::Str),
                    ..
                },
                "string",
            )
            | (
                V::DefiniteTypeError {
                    actual: Some(T::Nil),
                    ..
                },
                "nil",
            ) => {}
            (got, _) => panic!("{source}: {got:?}"),
        }
    }
}

#[test]
fn branch_refinement_and_unknown_bindings() {
    let source = "(let [b false m (if b {:n 7} {})] (if (some? (get m :n)) (inc (get m :n)) 0))";
    assert!(matches!(check(source), V::Accepted { ty: T::Int64 }));
    let source = "(let [b false x (if b 1 \"s\")] (inc x))";
    assert!(matches!(check(source), V::PossibleTypeError { .. }));
    for source in [
        "(inc external)",
        "(let [inc other] (inc \"s\"))",
        "(ns example (:refer-clojure :exclude [inc]))\n(inc \"s\")",
        "(get \"foo\" 0)",
    ] {
        assert!(matches!(check(source), V::Unchecked { .. }), "{source}");
    }
}

#[test]
fn reader_boundaries_and_name_resolution_do_not_create_false_diagnostics() {
    for (source, expected) in [
        ("'(inc \"s\")", "quoted-form"),
        ("#_(inc \"s\")", "discarded-form"),
        ("#?(:clj (inc \"s\"))", "reader-conditional"),
        (
            "(ns example (:require [other.ns :as other]))\n(other/inc \"s\")",
            "unsupported-call",
        ),
        ("(let [inc 1] (inc \"s\"))", "shadowed-or-unresolved-call"),
        ("(external-macro (inc \"s\"))", "unsupported-call"),
    ] {
        assert!(
            matches!(check(source), V::Unchecked { reason } if reason == expected),
            "{source}"
        );
        assert!(
            Document::check(source.into(), 0)
                .unwrap()
                .diagnostics(Mode::Standalone)
                .is_empty(),
            "{source}"
        );
    }
}

#[test]
fn editor_positions_and_parallel_diagnostic_filter() {
    let doc = Document::check("(do \"😀\" (inc \"s\"))\r\n(inc (get {} :n))".into(), 1).unwrap();
    let parallel = doc.diagnostics(Mode::Parallel);
    let standalone = doc.diagnostics(Mode::Standalone);
    assert_eq!(parallel.len(), 1);
    assert_eq!(standalone.len(), 2);
    assert_eq!(
        standalone[0].range.start,
        Position {
            line: 0,
            character: 9
        }
    );
    assert_eq!(
        parallel[0].range.start,
        Position {
            line: 1,
            character: 0
        }
    );
    let hover = doc
        .hover(Position {
            line: 0,
            character: 5,
        })
        .unwrap();
    assert_eq!(hover.contents.value, "`String` (cljsound)");
    assert!(
        doc.hover(Position {
            line: 0,
            character: 6
        })
        .is_none()
    );
}

#[test]
fn derived_core_calls_preserve_types_and_report_invalid_operands() {
    for source in [
        "(dec 0)",
        "(identity 1)",
        "(-> 4 dec clojure.core/dec)",
        "(inc (:n (hash-map :n nil :n 1)))",
        "(count (mapv inc [1 2]))",
        "(count (reduce conj [] [1 2]))",
        "(count (into [] (list 1 2)))",
        "(count (vec nil))",
        "(->> (list 1) (into []) count)",
        "(let [x 2] (count (mapv clojure.core/dec [x x])))",
    ] {
        assert!(
            matches!(check(source), V::Accepted { ty: T::Int64 }),
            "{source}"
        );
    }
    for op in [
        "boolean?",
        "number?",
        "integer?",
        "int?",
        "string?",
        "map?",
        "keyword?",
        "vector?",
        "seq?",
        "sequential?",
        "coll?",
        "true?",
        "false?",
        "boolean",
    ] {
        let source = format!("({op} (if true nil [1]))");
        assert!(
            matches!(check(&source), V::Accepted { ty: T::Bool }),
            "{source}"
        );
    }
    for source in [
        "(zero? 0)",
        "(pos? 2)",
        "(neg? -1)",
        "(empty? nil)",
        "(contains? {:n nil} :n)",
        "(contains? #{:n :k} :k)",
        "(-> {:n nil} (contains? :n))",
        "(-> [1] seq vec vector?)",
    ] {
        assert!(
            matches!(check(source), V::Accepted { ty: T::Bool }),
            "{source}"
        );
    }
    for source in [
        "(dec nil)",
        "(zero? false)",
        "(pos? :a)",
        "(neg? [])",
        "(inc (last []))",
        "(inc (second nil))",
        "(inc (contains? #{} :n))",
        "(inc (map? {}))",
        "(vector? 1 2)",
        "(contains? {})",
    ] {
        assert!(
            matches!(check(source), V::DefiniteTypeError { .. }),
            "{source}"
        );
    }
}

#[test]
fn higher_order_calls_check_only_resolved_functions_and_lexical_slots() {
    for source in [
        "(mapv inc [1 nil])",
        "(->> [] (mapv (fn [v] (inc nil))))",
        "(mapv f [(dec nil)])",
        "(filter (fn [v] (inc nil)) [])",
        "(let [x nil] (map (fn [v] (inc x)) []))",
    ] {
        let doc = Document::check(source.into(), 1).unwrap();
        assert_eq!(doc.diagnostics(Mode::Standalone).len(), 1, "{source}");
    }
    for source in [
        "(let [inc 0] (mapv inc [nil]))",
        "(let [x nil] (map (fn [v] (inc v)) []))",
        "(let [map 0] (map (inc nil) []))",
        "(ns a (:refer-clojure :only [inc])) (dec nil)",
        "(ns a (:refer-clojure :exclude [dec])) (mapv dec [nil])",
        "(mapv inc [#?(:clj nil)])",
        "(contains? (list 1) :n)",
        "(contains? #{1} :n)",
        "(last 2)",
        "(vec :unsupported)",
    ] {
        assert!(matches!(check(source), V::Unchecked { .. }), "{source}");
        assert!(
            Document::check(source.into(), 1)
                .unwrap()
                .diagnostics(Mode::Standalone)
                .is_empty(),
            "{source}"
        );
    }
}
