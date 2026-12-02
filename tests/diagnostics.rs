use cljsound::document::{Document, Mode};
use cljsound::position::Position;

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
