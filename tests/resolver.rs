use cljsound::checker::generated::{self, CljsoundTy as T, CljsoundVerdict as V};
use cljsound::document::{Document, Mode};
use cljsound::parse::{ParsedSource, clojure_parser};
use cljsound::position::Position;
use cljsound::resolve;

fn verdicts(source: &str) -> Vec<V> {
    let parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), source).unwrap();
    generated::check_module(resolve::resolve(&parsed))
        .into_iter()
        .map(|(verdict, _)| verdict)
        .collect()
}

#[test]
fn binding_metadata_does_not_change_the_symbol_name() {
    assert!(matches!(
        &verdicts("(let [^:private inc 0] (inc \"text\"))")[..],
        [V::Unchecked { reason }] if reason == "shadowed-or-unresolved-call"
    ));
    assert!(matches!(
        &verdicts("(let [^long n 1] (inc ^long n))")[..],
        [V::Accepted { ty: T::Int64 }]
    ));
}

#[test]
fn computed_map_metadata_is_outside_the_checked_fragment() {
    let source = r#"(let [m ^{:note (inc "s")} {:n 1}] (inc (get m :n)))"#;
    assert!(matches!(
        &verdicts(source)[..],
        [V::Unchecked { reason }] if reason == "unsupported-metadata"
    ));
}

#[test]
fn prefix_imports_can_rename_core_names() {
    let source = "(ns example (:require (clojure [string :refer [upper-case] :rename {upper-case inc}])))\n(inc \"text\")";
    assert!(matches!(
        &verdicts(source)[..],
        [_, V::Unchecked { reason }] if reason == "shadowed-or-unresolved-call"
    ));
}

#[test]
fn renaming_an_import_does_not_hide_its_original_core_name() {
    let source = concat!(
        "(ns example (:require (app [util :refer [get] :rename {get app-get}])))\n",
        "(inc (get {} :missing))\n",
        "(app-get {} :missing)",
    );
    assert!(matches!(
        &verdicts(source)[..],
        [_, V::DefiniteTypeError { .. }, V::Unchecked { .. }]
    ));
}

#[test]
fn namespace_imports_respect_metadata_and_unresolved_reader_branches() {
    for (declaration, can_check_get) in [
        (
            "(ns example (:require [clojure.string :refer [upper-case] :rename ^:doc {upper-case inc}]))",
            true,
        ),
        ("(ns example (:refer-clojure :exclude [^:doc inc]))", true),
        (
            "(ns example (:require [clojure.string :refer #?(:clj [upper-case]) :rename {upper-case inc}]))",
            false,
        ),
        (
            "(ns example (:require [clojure.string :refer [#?@(:clj [upper-case])] :rename {upper-case inc}]))",
            false,
        ),
        (
            "(ns example #?(:clj (:require [clojure.string :refer [upper-case] :rename {upper-case inc}])))",
            false,
        ),
    ] {
        let source = format!(
            "{declaration}\n(inc \"text\")\n(clojure.core/inc \"text\")\n(get {{:n 7}} :n)"
        );
        assert!(
            matches!(
                &verdicts(&source)[..],
                [
                    _,
                V::Unchecked { reason },
                V::DefiniteTypeError { .. },
                get,
            ] if reason == "shadowed-or-unresolved-call"
                && can_check_get == matches!(get, V::Accepted { ty: T::Int64 })
            ),
            "{declaration}"
        );
    }
}

#[test]
fn namespace_bindings_only_affect_current_and_later_forms() {
    let source = concat!(
        "(inc \"text\")\n",
        "(defn inc [x] x)\n",
        "(inc \"text\")\n",
        "(clojure.core/inc \"text\")",
    );
    assert!(matches!(
        &verdicts(source)[..],
        [
            V::DefiniteTypeError { .. },
            _,
            V::Unchecked { .. },
            V::DefiniteTypeError { .. }
        ]
    ));
}

#[test]
fn reader_conditionals_do_not_count_as_single_arguments() {
    for source in [
        "(inc #?@(:clj []) 1)",
        "(:n #?@(:clj [{:n 1} 0]))",
        "(inc #?(:cljs :unused) 1)",
        "(:n {:n 1} #?(:cljs :unused) 0)",
        "(-> 1 (inc #?(:cljs :unused)))",
    ] {
        let doc = Document::check(source.into(), 0).unwrap();
        assert!(doc.diagnostics(Mode::Standalone).is_empty(), "{source}");
        let hover = doc.hover(Position {
            line: 0,
            character: source.find("(inc").unwrap_or(0) as u32,
        });
        assert_eq!(
            hover.unwrap().contents.value,
            "Unchecked: reader conditional (cljsound)",
            "{source}"
        );
    }
    assert!(matches!(
        &verdicts("(inc #_:discarded 1)")[..],
        [V::Accepted { ty: T::Int64 }]
    ));
}

#[test]
fn binding_conditionals_preserve_shadowing_and_macro_resolution() {
    let source = concat!(
        "(let [x 7] (if-let [x nil] 1 (inc x)))\n",
        "(let [x 7] (if-let [x x] (inc x) 0))\n",
        "(let [when-let 0] (when-let [x 7] (inc x)))\n",
        "(let [when-let 0] (clojure.core/when-let [x 7] 1 (inc x)))\n",
        "(if-some [x #?@(:clj [1])] x)",
    );
    assert!(matches!(
        &verdicts(source)[..],
        [
            V::Accepted { ty: T::Int64 },
            V::Accepted { ty: T::Int64 },
            V::Unchecked { reason },
            V::Accepted { .. },
            V::Unchecked { reason: splice },
        ] if reason == "shadowed-or-unresolved-call" && splice == "reader-conditional"
    ));
}

#[test]
fn reader_conditionals_do_not_change_malli_contract_arity() {
    let source = concat!(
        "(ns sample)\n",
        "(defn f {:malli/schema [:=> [:cat #?(:cljs :any) :int] :any]}\n",
        "  ([n] n)\n",
        "  ([x y] y))\n",
        "(f 0 \"text\")",
    );
    let doc = Document::check(source.into(), 0).unwrap();
    assert!(
        doc.diagnostics(Mode::Standalone).is_empty(),
        "The reader conditional must not create a two-argument contract"
    );
}

#[test]
fn top_level_definitions_and_do_blocks_shadow_core_vars() {
    for definition in [
        "(defmulti inc :type)",
        "(clojure.core/defmulti inc :type)",
        "(defonce get (fn [m _] m))",
        "(clojure.core/defonce get (fn [m _] m))",
        "(definline inc [x] x)",
        "(clojure.core/definline inc [x] x)",
        "(clojure.core/def inc (fn [x] x))",
        "(defprotocol Counted \"doc\" (count [this]) (inc [this extra]))",
        "(clojure.core/defprotocol Counted (count [this]) (inc [this]))",
        "(do (defn inc [x] x))",
        "(clojure.core/do (do (defmulti count :kind) (defonce inc (fn [x] x))))",
    ] {
        let shadows_inc = definition.contains("inc");
        let shadows_get = definition.contains("get");
        let shadows_count = definition.contains("count");
        let call = if shadows_get {
            "(let [m {}] (inc (get m :missing)))"
        } else if shadows_count {
            "(let [x 123] (count x))"
        } else {
            "(let [s \"text\"] (inc s))"
        };
        let source = format!("{definition}\n{call}\n(let [s \"text\"] (clojure.core/inc s))");
        let doc = Document::check(source.clone(), 0).unwrap();
        for mode in [Mode::Parallel, Mode::Standalone] {
            let diags = doc.diagnostics(mode);
            assert_eq!(
                diags.len(),
                1,
                "expected only explicit clojure.core/inc diagnostic in {mode:?} for:\n{source}\ngot: {diags:?}"
            );
            assert_eq!(diags[0].range.start.line, 2, "{source}");
        }
        if shadows_inc {
            let inner =
                Document::check(format!("{definition}\n(let [s \"text\"] (inc s))"), 0).unwrap();
            assert!(inner.diagnostics(Mode::Parallel).is_empty(), "{definition}");
            assert!(
                inner.diagnostics(Mode::Standalone).is_empty(),
                "{definition}"
            );
        }
    }
}

#[test]
fn duplicate_definitions_and_later_redefinitions_invalidate_contracts() {
    // 1. Schema-bearing defn followed by schemaless defn must drop both local and exported contracts.
    let redefined = concat!(
        "(ns app.redef)\n",
        "(defn step {:malli/schema [:=> [:cat :int] :int]} [x] (inc x))\n",
        "(defn step [x] x)\n",
        "(defn caller [] (step \"text\"))\n",
    );
    let parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), redefined).unwrap();
    assert!(
        resolve::extract_namespace_contracts(&parsed).is_none(),
        "redefined symbol must not export a stale contract"
    );
    let doc = Document::check(redefined.into(), 0).unwrap();
    assert!(doc.diagnostics(Mode::Parallel).is_empty());
    assert!(doc.diagnostics(Mode::Standalone).is_empty());

    // 2. defn followed by def / defn- also clears exported contract.
    let overwritten_by_def = concat!(
        "(ns app.over)\n",
        "(defn step {:malli/schema [:=> [:cat :int] :int]} [x] (inc x))\n",
        "(def step identity)\n",
    );
    let parsed_def =
        ParsedSource::parse(&mut clojure_parser().unwrap(), overwritten_by_def).unwrap();
    assert!(resolve::extract_namespace_contracts(&parsed_def).is_none());
}

#[test]
fn malli_arrow_is_not_guessed_without_malli_require_or_under_reader_conditionals() {
    for source in [
        concat!(
            "(ns app.cljc (:require #?(:clj [other.lib :as m])))\n",
            "(defn handle [x] (inc x))\n",
            "(m/=> handle [:=> [:cat :string] :any])\n",
        ),
        concat!(
            "(ns app.plain (:require [clojure.string :as str]))\n",
            "(defn handle [x] (inc x))\n",
            "(m/=> handle [:=> [:cat :string] :any])\n",
        ),
    ] {
        let doc = Document::check(source.into(), 0).unwrap();
        assert!(
            doc.diagnostics(Mode::Parallel).is_empty(),
            "unexpected m/=> guess in:\n{source}"
        );
        assert!(
            doc.diagnostics(Mode::Standalone).is_empty(),
            "unexpected m/=> guess in:\n{source}"
        );
    }

    // Explicit `malli.core/=>` still works even without an alias.
    let explicit = concat!(
        "(ns app.explicit)\n",
        "(defn handle [x] (inc x))\n",
        "(malli.core/=> handle [:=> [:cat :string] :any])\n",
    );
    let doc = Document::check(explicit.into(), 0).unwrap();
    assert_eq!(doc.diagnostics(Mode::Parallel).len(), 1);
}

#[test]
fn referred_call_before_local_defn_uses_referred_contract_until_shadowed() {
    let other_src = concat!(
        "(ns app.other)\n",
        "(defn f {:malli/schema [:=> [:cat :string] :string]} [s] s)\n",
    );
    let other_parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), other_src).unwrap();
    let (ns, contracts) = resolve::extract_namespace_contracts(&other_parsed).unwrap();
    let mut workspace = resolve::WorkspaceContracts::new();
    workspace.merge_namespace(ns, contracts);

    // Before `(defn f ...)` at the bottom, `(f "ok")` refers to `app.other/f` (:string -> :string).
    // After `(defn f {:malli/schema [:=> [:cat :int] :int]} ...)`, `(f 42)` uses the local contract.
    let caller_src = concat!(
        "(ns app.caller (:require [app.other :refer [f]]))\n",
        "(defn early [] (f \"ok\"))\n",
        "(defn f {:malli/schema [:=> [:cat :int] :int]} [n] (inc n))\n",
        "(defn late [] (f 42))\n",
    );
    let doc = Document::check_with_contracts(caller_src.into(), 0, &workspace).unwrap();
    assert!(
        doc.diagnostics(Mode::Parallel).is_empty(),
        "expected no false positive on early referred call, got: {:?}",
        doc.diagnostics(Mode::Parallel)
    );
}

#[test]
fn threading_macros_support_nil_q_and_not_and_check_arity() {
    assert!(matches!(
        &verdicts("(-> {:a nil} :a nil?)")[..],
        [V::Accepted { ty: T::Bool }]
    ));
    assert!(matches!(
        &verdicts("(-> {:a 1} :a not)")[..],
        [V::Accepted { ty: T::Bool }]
    ));
    assert!(matches!(
        &verdicts("(->> {:a 1} :a nil?)")[..],
        [V::Accepted { ty: T::Bool }]
    ));
    assert!(matches!(
        &verdicts("(-> 1 (nil? 2))")[..],
        [V::DefiniteTypeError { code, .. }] if code == "nil?-arity:2"
    ));
    assert!(matches!(
        &verdicts("(-> true (not false))")[..],
        [V::DefiniteTypeError { code, .. }] if code == "not-arity:2"
    ));
}
