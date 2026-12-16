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
            "Unchecked: reader conditional",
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
