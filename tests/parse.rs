use cljsound::parse::{ParsedSource, clojure_parser, contains_byte};

#[test]
fn keeps_source_and_utf8_byte_spans() {
    let source = "; main 🦀\n(let [m {:n \"é\"}] (get m :n))\n";
    let parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), source).unwrap();
    let root = parsed.root();
    assert!(!root.has_error());
    assert_eq!(parsed.source(), source);

    let mut cursor = root.walk();
    let form = root
        .named_children(&mut cursor)
        .find(|node| node.kind() == "list_lit")
        .expect("expected a top-level list");
    let start = source.find("(let").unwrap();
    let stop = source.len() - 1;
    assert_eq!(form.byte_range(), start..stop);
    assert_eq!(
        &source[form.byte_range()],
        "(let [m {:n \"é\"}] (get m :n))"
    );
    for offset in 0..=source.len() {
        assert_eq!(
            contains_byte(form.byte_range(), offset),
            (start..stop).contains(&offset)
        );
    }
    assert!(!contains_byte(stop..stop, stop));
}

#[test]
fn retains_syntax_errors() {
    let source = "(let [m {:n 7}] (get m :n)";
    let parsed = ParsedSource::parse(&mut clojure_parser().unwrap(), source).unwrap();
    assert!(parsed.root().has_error());
    assert_eq!(parsed.source(), source);
}
