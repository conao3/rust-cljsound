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
            "`Nil` (cljsound)"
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
        "`Int64` (cljsound) (under the Malli input contract)"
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
        schema.replace(":cat", ":*"),
        format!("{schema}\n"),
    ] {
        let doc = Document::check(format!("{non_contract}{source}"), 1).unwrap();
        assert!(doc.diagnostics(Mode::Standalone).is_empty());
    }
}

#[test]
fn let_and_defn_map_destructuring_infers_types_and_flags_errors() {
    let ok = Document::check(
        "(let [{:keys [line character]} {:line 1 :character 2}] (+ line character))".into(),
        1,
    )
    .unwrap();
    assert!(ok.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        ok.hover(Position {
            line: 0,
            character: 0
        })
        .unwrap()
        .contents
        .value,
        "`Int64` (cljsound)"
    );

    // :or default fills in absent key, but does NOT replace an explicit nil value
    let or_absent = Document::check(
        "(let [{:keys [port] :or {port 8080}} {}] (inc port))".into(),
        1,
    )
    .unwrap();
    assert!(or_absent.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        or_absent
            .hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
        "`Int64` (cljsound)"
    );

    let or_nil = Document::check(
        "(let [{:keys [port] :or {port 8080}} {:port nil}] (inc port))".into(),
        1,
    )
    .unwrap();
    for mode in [Mode::Parallel, Mode::Standalone] {
        let diags = or_nil.diagnostics(mode);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "definite-type-error");
    }

    // :as binding and namespaced/nested keys
    let nested = Document::check(
        "(let [{{:keys [line]} :start :as r} {:start {:line 3}}] (inc line))".into(),
        1,
    )
    .unwrap();
    assert!(nested.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        nested
            .hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
        "`Int64` (cljsound)"
    );

    let as_and_ns = Document::check(
        "(let [{:foo/keys [n] :as m} {:foo/n 4}] (+ n (:foo/n m)))".into(),
        1,
    )
    .unwrap();
    assert!(as_and_ns.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        as_and_ns
            .hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
        "`Int64` (cljsound)"
    );

    // Seq input to map destructuring remains unchecked (sound)
    let seq_input = Document::check("(let [{:keys [a]} (rest [:a 1])] (inc a))".into(), 1).unwrap();
    assert!(seq_input.diagnostics(Mode::Standalone).is_empty());
}

#[test]
fn when_let_and_control_forms_propagate_narrowing_through_destructuring() {
    let ok = Document::check(
        "(let [flag false] (when-let [{:keys [n]} (if flag {:n 7} nil)] (inc n)))".into(),
        1,
    )
    .unwrap();
    assert!(ok.diagnostics(Mode::Standalone).is_empty());

    let bad = Document::check(
        "(let [flag false] (when-let [{:keys [n]} (if flag {:n \"s\"} nil)] (inc n)))".into(),
        1,
    )
    .unwrap();
    assert_eq!(bad.diagnostics(Mode::Parallel).len(), 1);
    assert_eq!(
        bad.diagnostics(Mode::Parallel)[0].code,
        "definite-type-error"
    );

    let narrowed = Document::check(
        "(let [x (if false 1 nil)] [(when (some? x) (inc x)) (if-not (some? x) 0 (inc x))])".into(),
        1,
    )
    .unwrap();
    assert!(narrowed.diagnostics(Mode::Standalone).is_empty());

    let vec_dest = Document::check(
        "(let [[a & more :as v] [1 2 3]] (if (some? a) (+ a (count v)) (count more)))".into(),
        1,
    )
    .unwrap();
    assert!(vec_dest.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        vec_dest
            .hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
        "`Int64` (cljsound)"
    );
}

#[test]
fn malli_attr_map_metadata_and_arrow_schemas_type_destructured_defn() {
    // 1. {:malli/schema ...} in defn attr-map with {:keys [...]} destructuring
    let attr_source = concat!(
        "(defn position->row-col\n",
        "  \"Converts LSP position.\"\n",
        "  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}\n",
        "  [{:keys [lin character]}]\n",
        "  [(inc lin) (inc character)])",
    );
    let doc = Document::check(attr_source.into(), 1).unwrap();
    for mode in [Mode::Parallel, Mode::Standalone] {
        let diags = doc.diagnostics(mode);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "definite-type-error");
        assert!(
            diags[0]
                .message
                .contains("(under the Malli input contract)")
        );
    }

    // 2. ^{:malli/schema ...} reader metadata on defn symbol
    let meta_source = concat!(
        "(defn ^:private ^{:malli/schema [:=> [:cat [:map [:name :string] [:count :int]]] :int]} bad-count\n",
        "  [{:keys [name count]}]\n",
        "  (+ name count))",
    );
    let doc = Document::check(meta_source.into(), 1).unwrap();
    assert_eq!(doc.diagnostics(Mode::Parallel).len(), 1);
    assert_eq!(
        doc.diagnostics(Mode::Parallel)[0].code,
        "definite-type-error"
    );

    // 3. (m/=> fn-name schema) placed AFTER defn, with open map and :any param
    let arrow_source = concat!(
        "(ns app.core (:require [malli.core :as m]))\n",
        "(defn handle [db {:keys [name age unknown]}]\n",
        "  [(inc name) (inc age) (inc unknown)])\n",
        "(m/=> handle [:=> [:cat :any [:map [:name :string] [:age :int]]] :any])",
    );
    let doc = Document::check(arrow_source.into(), 1).unwrap();
    let diags = doc.diagnostics(Mode::Parallel);
    // Only (inc name) fails: age is Int64 (ok), unknown is unchecked on open map (no false positive)
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].code, "definite-type-error");
    assert_eq!(diags[0].range.start.line, 2);

    // 4. Non-malli alias `m` must NOT be treated as malli.core/=>
    let non_malli = concat!(
        "(ns app.core (:require [other.lib :as m]))\n",
        "(defn handle [x] (inc x))\n",
        "(m/=> handle [:=> [:cat :string] :any])",
    );
    let doc = Document::check(non_malli.into(), 1).unwrap();
    assert!(doc.diagnostics(Mode::Standalone).is_empty());

    // 5. Optional key in closed map triggers possible-type-error unless guarded
    let optional_source = concat!(
        "(defn f\n",
        "  {:malli/schema [:=> [:cat [:map {:closed true} [:line {:optional true} :int]]] :any]}\n",
        "  [p]\n",
        "  [(inc (:line p)) (when-some [l (:line p)] (inc l)) (inc (:lin p))])",
    );
    let doc = Document::check(optional_source.into(), 1).unwrap();
    let diags = doc.diagnostics(Mode::Parallel);
    assert_eq!(diags.len(), 2);
    assert_eq!(diags[0].code, "possible-type-error");
    assert_eq!(diags[1].code, "definite-type-error");

    // 6. Multi-arity defn with [:function ...] Malli schema
    let multi_arity = concat!(
        "(defn step\n",
        "  {:malli/schema [:function [:=> [:cat :int] :int] [:=> [:cat :string :int] :int]]}\n",
        "  ([x] (inc x))\n",
        "  ([s n] (+ s n)))",
    );
    let doc = Document::check(multi_arity.into(), 1).unwrap();
    let diags = doc.diagnostics(Mode::Parallel);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].range.start.line, 3);
    assert_eq!(diags[0].code, "definite-type-error");
}

#[test]
fn threading_macros_case_and_defmethod_track_types_and_catch_errors() {
    // -> and ->>
    let ok = Document::check("(-> {:a 1} (assoc :b 2) :a inc)".into(), 1).unwrap();
    assert!(ok.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        ok.hover(Position {
            line: 0,
            character: 0
        })
        .unwrap()
        .contents
        .value,
        "`Int64` (cljsound)"
    );

    let bad_thread = Document::check("(-> {:a \"s\"} :a inc)".into(), 1).unwrap();
    assert_eq!(bad_thread.diagnostics(Mode::Parallel).len(), 1);
    assert_eq!(
        bad_thread.diagnostics(Mode::Parallel)[0].code,
        "definite-type-error"
    );

    let thread_last = Document::check("(->> [1 2 3] count (+ 10))".into(), 1).unwrap();
    assert!(thread_last.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        thread_last
            .hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
        "`Int64` (cljsound)"
    );

    // some-> short-circuits nil cleanly and catches non-nil type error
    let some_nil = Document::check("(some-> {:a {:b nil}} :a :b inc)".into(), 1).unwrap();
    assert!(some_nil.diagnostics(Mode::Standalone).is_empty());

    let some_bad = Document::check("(some-> {:a {:b \"bad\"}} :a :b inc)".into(), 1).unwrap();
    assert_eq!(some_bad.diagnostics(Mode::Parallel).len(), 1);
    assert_eq!(
        some_bad.diagnostics(Mode::Parallel)[0].code,
        "definite-type-error"
    );

    // cond->
    let cond_ok = Document::check(
        "(let [flag false] (:n (cond-> {:n 1} flag (assoc :n 2))))".into(),
        1,
    )
    .unwrap();
    assert!(cond_ok.diagnostics(Mode::Standalone).is_empty());
    assert_eq!(
        cond_ok
            .hover(Position {
                line: 0,
                character: 0
            })
            .unwrap()
            .contents
            .value,
        "`Int64` (cljsound)"
    );

    // case skips compile-time test constants and checks branch bodies
    let case_doc = Document::check(
        "(defn f [x] (case x (inc \"not-a-call\") (let [m {:n nil}] (inc (:n m))) 0))".into(),
        1,
    )
    .unwrap();
    let diags = case_doc.diagnostics(Mode::Parallel);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].code, "definite-type-error");

    // defmethod checks body with destructured parameters
    let defmethod_doc = Document::check(
        "(defmethod handle :pos [{:keys [line]}] (let [m {:n \"bad\"}] (inc (:n m))))".into(),
        1,
    )
    .unwrap();
    assert_eq!(defmethod_doc.diagnostics(Mode::Parallel).len(), 1);
}

#[test]
fn malli_contract_checks_call_sites_and_propagates_return_types() {
    let source = concat!(
        "(ns app.core (:require [malli.core :as m]))\n",
        "(defn position->row-col\n",
        "  {:malli/schema [:=> [:cat [:map {:closed true} [:line :int] [:character :int]]] [:vector :int]]}\n",
        "  [{:keys [line character]}]\n",
        "  [(inc line) (inc character)])\n",
        "(defn find-pos [x] {:line 1})\n",
        "(m/=> find-pos [:=> [:cat :any] [:maybe [:map [:line :int]]]])\n",
        "(defn callers [unknown]\n",
        "  (position->row-col {:line 0 :character 1})\n",
        "  (position->row-col {:lin 0 :character 1})\n",
        "  (position->row-col unknown)\n",
        "  (inc (position->row-col {:line 0 :character 1}))\n",
        "  (when-let [{:keys [line]} (find-pos unknown)]\n",
        "    (inc line))\n",
        "  (let [p (find-pos unknown)]\n",
        "    (inc (:line p))))",
    );
    let doc = Document::check(source.into(), 1).unwrap();
    let diags = doc.diagnostics(Mode::Parallel);
    // Expected 3 diagnostics:
    // 1. Line 9: {:lin 0 :character 1} fails closed map contract on position->row-col
    // 2. Line 11: (inc (position->row-col ...)) fails because return type is Vector (Int64)
    // 3. Line 15: (inc (:line p)) fails because p is {:line Int64, ..} | Nil (possible-type-error)
    assert_eq!(diags.len(), 3, "{diags:?}");
    assert_eq!(diags[0].range.start.line, 9);
    assert_eq!(diags[0].code, "definite-type-error");
    assert!(diags[0].message.contains("`position->row-col` expects"));

    assert_eq!(diags[1].range.start.line, 11);
    assert_eq!(diags[1].code, "definite-type-error");
    assert!(diags[1].message.contains("Vector (Int64)"));

    assert_eq!(diags[2].range.start.line, 15);
    assert_eq!(diags[2].code, "possible-type-error");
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
    assert_eq!(hover.contents.value, "`Bool` (cljsound)");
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
        "`Int64` (cljsound)"
    );
    let partial = Document::check("(inc (cond false 1))".into(), 1).unwrap();
    assert_eq!(
        partial.diagnostics(Mode::Standalone)[0].code,
        "possible-type-error"
    );
}

#[test]
fn cond_truthy_literal_default_removes_implicit_nil() {
    for source in [
        "(inc (cond false 1 :default 2))",
        "(inc (cond false 1 true 2))",
        "(inc (cond false 1 :otherwise 2))",
        "(inc (cond false 1 \"default\" 2))",
        "(inc (cond false 1 0 2))",
    ] {
        let doc = Document::check(source.into(), 1).unwrap();
        assert!(
            doc.diagnostics(Mode::Parallel).is_empty(),
            "unexpected parallel diagnostics for {source}: {:?}",
            doc.diagnostics(Mode::Parallel)
        );
        assert!(
            doc.diagnostics(Mode::Standalone).is_empty(),
            "unexpected standalone diagnostics for {source}: {:?}",
            doc.diagnostics(Mode::Standalone)
        );
    }
    let falsy_tail = Document::check("(inc (cond false 1 nil 2))".into(), 1).unwrap();
    assert_eq!(
        falsy_tail.diagnostics(Mode::Parallel)[0].code,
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
    assert_eq!(hover.contents.value, "`Int64` (cljsound)");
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
    assert_eq!(
        hover.contents.value,
        "Unchecked: type size limit (cljsound)"
    );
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

fn nil_narrowing_source(params: &str, body: &str) -> String {
    let schema = if params.contains('b') {
        "[:cat [:maybe :string] :boolean]"
    } else {
        "[:cat [:maybe :string]]"
    };
    format!(
        "(defn f {{:malli/schema [:=> [:cat :string] :boolean]}} [s] (= s \"a\"))\n\
         (defn g {{:malli/schema [:=> {schema} :boolean]}} [{params}] {body})"
    )
}

#[test]
fn nil_tests_narrow_locals_in_branches_and_logical_operands() {
    for (params, body) in [
        ("x", "(if (some? x) (f x) false)"),
        ("x", "(when x (f x))"),
        ("x", "(and (some? x) (f x))"),
        ("x", "(and x (f x))"),
        ("x", "(if (nil? x) false (f x))"),
        ("x", "(if (not (nil? x)) (f x) false)"),
        ("x", "(if (not (some? x)) false (f x))"),
        ("x", "(if-not (nil? x) (f x) false)"),
        ("x", "(when-not (nil? x) (f x))"),
        ("x", "(when (not (nil? x)) (f x))"),
        ("x", "(cond (nil? x) false :else (f x))"),
        ("x", "(cond (nil? x) false (f x) true :else (f x))"),
        ("x", "(or (nil? x) (f x))"),
        ("x", "(and (some? x) (not (nil? x)) (f x))"),
        ("x b", "(if (or b (nil? x)) false (f x))"),
        ("x b", "(if (or (nil? x) b) false (f x))"),
        ("x b", "(if (and b (some? x)) (f x) false)"),
        ("x b", "(if (and (some? x) b) (f x) false)"),
        ("x b", "(and b (some? x) (f x))"),
        ("x b", "(or b (nil? x) (f x))"),
    ] {
        let source = nil_narrowing_source(params, body);
        let doc = Document::check(source.clone(), 1).unwrap();
        for mode in [Mode::Parallel, Mode::Standalone] {
            assert!(
                doc.diagnostics(mode).is_empty(),
                "{body}: {:?}",
                doc.diagnostics(mode)
            );
        }
    }
}

#[test]
fn nil_tests_do_not_narrow_the_opposite_outcome() {
    for (params, body, code) in [
        ("x", "(if (some? x) false (f x))", "definite-type-error"),
        ("x", "(or x (f x))", "definite-type-error"),
        ("x", "(and (nil? x) (f x))", "definite-type-error"),
        ("x", "(if (nil? x) (f x) false)", "definite-type-error"),
        ("x", "(when-not (some? x) (f x))", "definite-type-error"),
        ("x", "(when (nil? x) (f x))", "definite-type-error"),
        (
            "x",
            "(cond (some? x) false :else (f x))",
            "definite-type-error",
        ),
        ("x", "(if-not (nil? x) false (f x))", "definite-type-error"),
        (
            "x",
            "(if (not (nil? x)) false (f x))",
            "definite-type-error",
        ),
        (
            "x b",
            "(if (and b (some? x)) false (f x))",
            "possible-type-error",
        ),
        (
            "x b",
            "(if (or b (some? x)) (f x) false)",
            "possible-type-error",
        ),
        ("x b", "(and (or b (some? x)) (f x))", "possible-type-error"),
        ("x b", "(or b (f x))", "possible-type-error"),
    ] {
        let source = nil_narrowing_source(params, body);
        let doc = Document::check(source.clone(), 1).unwrap();
        for mode in [Mode::Parallel, Mode::Standalone] {
            let diagnostics = doc.diagnostics(mode);
            assert_eq!(diagnostics.len(), 1, "{body}: {diagnostics:?}");
            assert_eq!(diagnostics[0].code, code, "{body}");
        }
    }
}

#[test]
fn nil_tests_on_two_locals_combine_their_refinements() {
    let f = "(defn f {:malli/schema [:=> [:cat :string] :boolean]} [s] (= s \"a\"))\n";
    let schema = "{:malli/schema [:=> [:cat [:maybe :string] [:maybe :string]] :boolean]}";
    for (body, count) in [
        ("(and x y (f x) (f y))", 0),
        ("(if (or (nil? x) (nil? y)) false (and (f x) (f y)))", 0),
        (
            "(cond (nil? x) false (nil? y) false :else (and (f x) (f y)))",
            0,
        ),
        ("(if (or (nil? x) (nil? y)) (f y) false)", 1),
        ("(cond (nil? x) false :else (and (f x) (f y)))", 1),
    ] {
        let source = format!("{f}(defn g {schema} [x y] {body})");
        let doc = Document::check(source, 1).unwrap();
        for mode in [Mode::Parallel, Mode::Standalone] {
            let diagnostics = doc.diagnostics(mode);
            assert_eq!(diagnostics.len(), count, "{body}: {diagnostics:?}");
        }
    }
}

#[test]
fn logical_forms_keep_operand_value_types() {
    for (source, count) in [
        ("(defn p [m] (inc (or (:port m) 8080)))", 0),
        ("(let [m {:port nil}] (inc (or (:port m) 8080)))", 0),
        ("(let [x nil] (inc (and x 1)))", 1),
        ("(let [x 1] (inc (not x)))", 1),
        ("(let [x 1] (inc (nil? x)))", 1),
    ] {
        let doc = Document::check(source.into(), 1).unwrap();
        assert_eq!(
            doc.diagnostics(Mode::Parallel).len(),
            count,
            "{source}: {:?}",
            doc.diagnostics(Mode::Parallel)
        );
    }
}

#[test]
fn opposite_outcome_narrowing_reports_definite_primitive_errors() {
    for body in [
        "(if (some? x) false (inc x))",
        "(or x (inc x))",
        "(and (nil? x) (inc x))",
        "(when-not x (inc x))",
        "(cond (some? x) 0 :else (inc x))",
    ] {
        let source =
            format!("(defn g {{:malli/schema [:=> [:cat [:maybe :int]] :any]}} [x] {body})");
        let doc = Document::check(source, 1).unwrap();
        for mode in [Mode::Parallel, Mode::Standalone] {
            let diagnostics = doc.diagnostics(mode);
            assert_eq!(diagnostics.len(), 1, "{body}: {diagnostics:?}");
            assert_eq!(diagnostics[0].code, "definite-type-error", "{body}");
        }
    }
}

#[test]
fn def_with_docstring_one_arg_def_and_octal_string_escapes_are_checked() {
    // 1. 3-argument `(def sym "docstring" init)` checks `init` and works with Clantic schema defs
    let doc_def = concat!(
        "(def bare)\n",
        "(def bad \"A docstring\" (let [s \"oops\"] (inc s)))\n",
    );
    let checked = Document::check(doc_def.into(), 1).unwrap();
    let diags = checked.diagnostics(Mode::Parallel);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].range.start.line, 1);
    assert_eq!(diags[0].code, "definite-type-error");

    let clantic_doc_def = concat!(
        "(ns app.clantic (:require [conao3.clantic :as c]))\n",
        "(def User \"User schema\" {:age :string})\n",
        "(defn check-user [raw]\n",
        "  (let [u (c/validate User raw)]\n",
        "    (inc (:age u))))\n",
    );
    let clantic_checked = Document::check(clantic_doc_def.into(), 1).unwrap();
    let clantic_diags = clantic_checked.diagnostics(Mode::Parallel);
    assert_eq!(clantic_diags.len(), 1, "{clantic_diags:?}");
    assert_eq!(clantic_diags[0].code, "definite-type-error");

    // 2. Octal escapes in string literals (`\0` .. `\377`) resolve as `String`
    for escaped in [r#""\0""#, r#""\033[31m""#, r#""\377""#, r#""\47abc""#] {
        let src = format!("(let [s {escaped}] (inc s))");
        let doc = Document::check(src.clone(), 1).unwrap();
        let d = doc.diagnostics(Mode::Parallel);
        assert_eq!(
            d.len(),
            1,
            "expected String type error for {src}, got {d:?}"
        );
        assert!(d[0].message.contains("got String"), "{:?}", d[0]);
    }
}

#[test]
fn display_type_preserves_non_standard_map_tails_and_describe_error_aligns_with_arity_ops() {
    use cljsound::checker::generated::CljsoundTy as Ty;
    use cljsound::document::{describe_error, display_type};

    let closed = Ty::HmapCons {
        key: "a".into(),
        value: Box::new(Ty::Int64),
        rest: Box::new(Ty::HmapNil),
    };
    let open = Ty::HmapCons {
        key: "a".into(),
        value: Box::new(Ty::Int64),
        rest: Box::new(Ty::HmapOpen),
    };
    let union_tail = Ty::HmapCons {
        key: "a".into(),
        value: Box::new(Ty::Int64),
        rest: Box::new(Ty::Union {
            left: Box::new(Ty::HmapNil),
            right: Box::new(Ty::HmapCons {
                key: "b".into(),
                value: Box::new(Ty::Str),
                rest: Box::new(Ty::HmapNil),
            }),
        }),
    };
    let optional = |value| Ty::HmapOpt {
        key: "b".into(),
        value: Box::new(value),
        rest: Box::new(open.clone()),
    };
    assert_eq!(
        display_type(&optional(Ty::Str)),
        "{:a Int64, :b String (optional), ..}"
    );
    assert_eq!(
        display_type(&optional(Ty::Never)),
        "{:a Int64, :b absent, ..}"
    );
    assert_eq!(display_type(&closed), "{:a Int64}");
    assert_eq!(display_type(&open), "{:a Int64, ..}");
    assert_eq!(
        display_type(&union_tail),
        "{:a Int64, .. | {:b String} | {}}"
    );

    for (op, expected_substr) in [
        ("assoc-arity:2", "expects a map and a key/value pair, got 2"),
        ("get-arity:1", "expects 2 or 3 argument(s), got 1"),
        (
            "keyword lookup-arity:3",
            "expects 1 or 2 argument(s), got 3",
        ),
        ("--arity:0", "expects at least 1 argument(s), got 0"),
        ("<-arity:0", "expects at least 1 argument(s), got 0"),
        ("<=-arity:0", "expects at least 1 argument(s), got 0"),
        (">-arity:0", "expects at least 1 argument(s), got 0"),
        (">=-arity:0", "expects at least 1 argument(s), got 0"),
        ("==-arity:0", "expects at least 1 argument(s), got 0"),
        ("inc-arity:2", "expects 1 argument(s), got 2"),
        ("some?-arity:0", "expects 1 argument(s), got 0"),
        ("nil?-arity:2", "expects 1 argument(s), got 2"),
        ("not-arity:2", "expects 1 argument(s), got 2"),
        ("first-arity:0", "expects 1 argument(s), got 0"),
        ("rest-arity:0", "expects 1 argument(s), got 0"),
        ("next-arity:0", "expects 1 argument(s), got 0"),
        ("count-arity:2", "expects 1 argument(s), got 2"),
        ("future-op-arity:4", "`future-op` got 4 argument(s)"),
    ] {
        let msg = describe_error(op, &None, &None);
        assert!(msg.contains(expected_substr), "{op} -> {msg}");
    }
}

fn codes(source: &str) -> Vec<(u32, &'static str)> {
    Document::check(source.into(), 1)
        .unwrap()
        .diagnostics(Mode::Parallel)
        .iter()
        .map(|diagnostic| (diagnostic.range.start.line, diagnostic.code))
        .collect()
}

#[test]
fn optional_fields_of_open_maps_check_arguments_and_lookups() {
    let source = concat!(
        "(defn f\n",
        "  {:malli/schema [:=> [:cat [:map [:id :int] [:n {:optional true} :int]]] :any]}\n",
        "  [m]\n",
        "  (inc (:id m))\n",
        "  (inc (:n m))\n",
        "  (if (some? (:n m)) (inc (:n m)) 0)\n",
        "  (inc (:n m 0))\n",
        "  (inc (:other m)))\n",
        "(f {:id 1})\n",
        "(f {:id 1 :n 2 :extra \"x\"})\n",
        "(f {:id 1 :n \"two\"})\n",
        "(f {:n 2})\n",
    );
    assert_eq!(
        codes(source),
        [
            (4, "possible-type-error"),
            (10, "definite-type-error"),
            (11, "definite-type-error"),
        ]
    );
}

#[test]
fn optional_fields_are_not_limited_in_number_or_order() {
    let source = concat!(
        "(defn f\n",
        "  {:malli/schema [:=> [:cat [:map {:closed true} [:a {:optional true} :int] [:b {:optional true} :int]\n",
        "    [:c {:optional true} :int] [:d {:optional true} :int] [:e :int]]] :any]}\n",
        "  [m]\n",
        "  (inc (:d m 0)))\n",
        "(f {:e 1 :d 2 :a 3})\n",
        "(f {:e 1 :d \"two\"})\n",
        "(f {:e 1 :z 2})\n",
    );
    assert_eq!(
        codes(source),
        [(6, "definite-type-error"), (7, "definite-type-error")]
    );
}

#[test]
fn optional_fields_of_an_argument_type_only_warn_when_the_key_may_be_absent() {
    let source = concat!(
        "(defn required {:malli/schema [:=> [:cat [:map [:n :int]]] :any]} [m] m)\n",
        "(defn text {:malli/schema [:=> [:cat [:map [:n {:optional true} :string]]] :any]} [m] m)\n",
        "(defn same {:malli/schema [:=> [:cat [:map [:n {:optional true} :int]]] :any]} [m] m)\n",
        "(defn caller\n",
        "  {:malli/schema [:=> [:cat [:map [:n {:optional true} :int]]] :any]}\n",
        "  [m]\n",
        "  (required m)\n",
        "  (text m)\n",
        "  (same m)\n",
        "  (if (some? (:n m)) (required m) 0)\n",
        "  (if (some? (:n m)) (text m) 0)\n",
        "  (if (nil? (:n m)) (required m) 0))\n",
    );
    assert_eq!(
        codes(source),
        [
            (6, "possible-type-error"),
            (7, "possible-type-error"),
            (10, "definite-type-error"),
            (11, "definite-type-error"),
        ]
    );
}

#[test]
fn deeply_shared_types_are_checked_quickly() {
    use std::fmt::Write;

    let mut bindings = "a0 {:x 1}".to_owned();
    for i in 1..=40 {
        write!(bindings, " a{i} {{:l a{0} :r a{0}}}", i - 1).unwrap();
    }
    for body in ["(if (some? 1) a40 a40)", "[a40 a40]"] {
        let source = format!("(let [{bindings}] {body} (inc nil))");
        let doc = Document::check(source, 1).unwrap();
        assert_eq!(doc.diagnostics(Mode::Standalone).len(), 1, "{body}");
    }
    let source = format!("(let [{bindings} b (if (some? 1) a40 a40)] (inc b))");
    let doc = Document::check(source, 1).unwrap();
    assert_eq!(
        doc.diagnostics(Mode::Parallel)[0].code,
        "definite-type-error"
    );
}
