use cljsound::document::{Document, Mode};
use cljsound::position::Position;

#[test]
fn standalone_reports_a_failing_variadic_numeric_step() {
    for source in ["(+ 1 \"text\" 3)", "(+ 1 2 \"text\")", "(< \"text\" 2 3)"] {
        let doc = Document::check(source.into(), 1).unwrap();
        let result = doc.diagnostics(Mode::Standalone);
        assert_eq!(result.len(), 1, "{source}");
        assert_eq!(result[0].code, "definite-type-error", "{source}");
        assert_eq!(result[0].range.start.character, 1, "{source}");
        assert!(doc.diagnostics(Mode::Parallel).is_empty(), "{source}");
    }
    let doc = Document::check("(< 2 1 \"not reached\")".into(), 1).unwrap();
    assert!(doc.diagnostics(Mode::Standalone).is_empty());
}

#[test]
fn nested_literal_calls_do_not_create_parallel_context() {
    for source in [
        "(+ (+ 1 2 3) 4 \"text\")",
        "(+ (+ 1 2 3) \"text\")",
        "(+ (+ (inc 1) 2 3) 4 \"text\")",
        "(inc (< 1 2 3))",
        "(inc (conj [] \"text\" \"more\"))",
        "(inc (assoc {} :x 1 :y 2))",
    ] {
        let doc = Document::check(source.into(), 1).unwrap();
        assert_eq!(doc.diagnostics(Mode::Standalone).len(), 1, "{source}");
        assert!(doc.diagnostics(Mode::Parallel).is_empty(), "{source}");
    }
}

#[test]
fn parallel_variadic_numeric_errors_keep_source_context() {
    for source in [
        "(let [x \"text\"] (+ 1 2 x))",
        "(let [x \"text\"] (+ x 1 2))",
        "(let [x 1] (+ x 2 \"text\"))",
        "(let [x 1] (+ (+ x 2 3) 4 \"text\"))",
        "(let [x 1] (+ (+ (inc x) 2 3) 4 \"text\"))",
        "(let [x 1] (+ 1 (some? x) 3))",
        "(let [x 1] (+ 1 {:x x} 3))",
        "(let [x \"text\"] (< 1 x 3))",
    ] {
        let doc = Document::check(source.into(), 1).unwrap();
        for mode in [Mode::Standalone, Mode::Parallel] {
            let result = doc.diagnostics(mode);
            assert_eq!(result.len(), 1, "{source}");
            assert_eq!(result[0].code, "definite-type-error", "{source}");
            assert_eq!(
                result[0].range.start.character as usize,
                source.find("] (").unwrap() + 3,
                "{source}"
            );
        }
    }
    let doc = Document::check("(let [x \"text\"] (< 2 1 x))".into(), 1).unwrap();
    assert!(doc.diagnostics(Mode::Standalone).is_empty());
    assert!(doc.diagnostics(Mode::Parallel).is_empty());
}

#[test]
fn unary_numeric_identities_preserve_nil_and_check_non_numbers() {
    for source in ["(+ nil)", "(* nil)"] {
        let doc = Document::check(source.into(), 1).unwrap();
        assert!(doc.diagnostics(Mode::Standalone).is_empty());
        assert_eq!(
            doc.hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
            "Nil"
        );
    }
    let doc = Document::check("(* \"text\")".into(), 1).unwrap();
    assert_eq!(
        doc.diagnostics(Mode::Standalone)[0].code,
        "definite-type-error"
    );
}

#[test]
fn parallel_collection_errors_depend_on_source_context() {
    let local = Document::check("(let [xs []] (inc (first xs)))".into(), 1).unwrap();
    let literal = Document::check("(inc (first []))".into(), 1).unwrap();
    assert_eq!(
        local.diagnostics(Mode::Parallel)[0].code,
        "definite-type-error"
    );
    assert!(literal.diagnostics(Mode::Parallel).is_empty());
}

#[test]
fn closed_malli_input_contract_labels_hover_and_flags_absent_keys() {
    let schema = "; cljsound-input [:=> [:cat [:map {:closed true} [:line :int]]] :any]\n";
    let source = "(defn position [p] [(inc (:line p)) (inc (:lin p))])";
    let doc = Document::check(format!("{schema}{source}"), 1).unwrap();
    let hover = doc.hover(Position {
        line: 1,
        character: source.find("(inc").unwrap() as u32,
    });
    assert_eq!(
        hover.unwrap().contents.value,
        "Int64 (under the Malli input contract)"
    );
    for mode in [Mode::Parallel, Mode::Standalone] {
        let diagnostics = doc.diagnostics(mode);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "definite-type-error");
        assert!(
            diagnostics[0]
                .message
                .ends_with("(under the Malli input contract)")
        );
    }
    for non_contract in [
        String::new(),
        schema.replace("true", "false"),
        schema.replace("[:line :int]", "[:line {:optional true} :int]"),
        schema.replace(":cat", ":*"),
        format!("{schema}\n"),
    ] {
        let doc = Document::check(format!("{non_contract}{source}"), 1).unwrap();
        assert!(doc.diagnostics(Mode::Standalone).is_empty());
    }
}

#[test]
fn recur_arguments_are_checked_without_inventing_loop_local_types() {
    let source = "(loop [i 0] (cond (= i 1) 1 :else (recur (inc i) (inc nil))))";
    let doc = Document::check(source.into(), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Standalone);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].range.start.character as usize,
        source.find("(inc nil)").unwrap()
    );
}

#[test]
fn if_some_keeps_false_and_narrows_the_bound_value() {
    let source = "(if-some [x (if true false nil)] x :missing)";
    let doc = Document::check(source.into(), 1).unwrap();
    let hover = doc
        .hover(Position {
            line: 0,
            character: source.find("] x").unwrap() as u32 + 2,
        })
        .unwrap();
    assert_eq!(hover.contents.value, "Bool");
}

#[test]
fn cond_else_removes_the_implicit_nil_result() {
    let source = "(inc (cond false 1 :else 2))";
    let doc = Document::check(source.into(), 1).unwrap();
    assert!(doc.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        doc.hover(Position {
            line: 0,
            character: 0
        })
        .unwrap()
        .contents
        .value,
        "Int64"
    );
    let partial = Document::check("(inc (cond false 1))".into(), 1).unwrap();
    assert_eq!(
        partial.diagnostics(Mode::Standalone)[0].code,
        "possible-type-error"
    );
}

#[test]
fn destructured_parameters_do_not_hide_independent_checks_or_resolve_shadowed_calls() {
    let source = "(defn example [{:keys [inc]} [get]] (inc nil) (get nil) (clojure.core/inc nil))";
    let doc = Document::check(source.into(), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Standalone);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "definite-type-error");
    assert_eq!(
        diagnostics[0].range.start.character as usize,
        source.find("(clojure.core/inc").unwrap()
    );
}

#[test]
fn loop_locals_are_not_inferred_from_the_initializer() {
    let source = "(loop [i \"text\"] (if flag (inc i) (inc nil)))";
    let doc = Document::check(source.into(), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Standalone);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].range.start.character as usize,
        source.find("(inc nil)").unwrap()
    );
}

#[test]
fn later_loop_initializers_see_earlier_initial_values() {
    let source = "(loop [x \"text\" y (inc x)] (inc x))";
    let doc = Document::check(source.into(), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Parallel);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "definite-type-error");
    assert_eq!(
        diagnostics[0].range.start.character as usize,
        source.find("(inc x)").unwrap()
    );
}

#[test]
fn lookup_checks_its_default_independently_of_the_map_type() {
    let source = "(defn example [m] (get m :present (inc \"text\")))";
    let doc = Document::check(source.into(), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Standalone);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "definite-type-error");
}

#[test]
fn parallel_mode_keeps_lookup_diagnostics_in_a_sequence() {
    let source = "(inc (do 1 (get {} :missing)))";
    let doc = Document::check(source.into(), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Parallel);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "definite-type-error");
}

#[test]
fn lookup_on_an_uninhabited_map_does_not_widen_the_result() {
    let source = "(let [m nil x (if (some? m) (get m 0 \"text\") 1)] (inc x))";
    let doc = Document::check(source.into(), 1).unwrap();
    assert!(doc.diagnostics(Mode::Standalone).is_empty());
    let hover = doc
        .hover(Position {
            line: 0,
            character: 0,
        })
        .unwrap();
    assert_eq!(hover.contents.value, "Int64");
}

#[test]
fn shared_map_types_are_bounded_before_crossing_into_rust() {
    let doc = Document::check(shared_map_source("m10"), 1).unwrap();
    let hover = doc
        .hover(Position {
            line: 0,
            character: 0,
        })
        .unwrap();
    assert_eq!(hover.contents.value, "Unchecked: type size limit");
}

#[test]
fn a_large_type_does_not_hide_a_confirmed_error() {
    let doc = Document::check(shared_map_source("(inc m10)"), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Parallel);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "definite-type-error");
    assert!(diagnostics[0].message.contains("type too large to display"));
}

#[test]
fn a_large_type_does_not_hide_a_possible_error() {
    let doc = Document::check(shared_map_source("(inc (if false 1 m10))"), 1).unwrap();
    let diagnostics = doc.diagnostics(Mode::Parallel);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "possible-type-error");
    assert!(diagnostics[0].message.contains("type too large to display"));
}

fn shared_map_source(body: &str) -> String {
    use std::fmt::Write;

    let mut source = "(let [m0 {} ".to_owned();
    for i in 1..=10 {
        let previous = i - 1;
        write!(source, "m{i} {{:left m{previous} :right m{previous}}} ").unwrap();
    }
    write!(source, "] {body})").unwrap();
    source
}
