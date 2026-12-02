use std::ops::Range;

use tree_sitter::{LanguageError, Node, Parser, Tree};

leanfran::lean! {
    mod span;
    r#"
    def containsByte (start stop cursor : Nat) : Bool :=
      (start <= cursor) && (cursor < stop)

    theorem containsByte_iff (start stop cursor : Nat) :
        containsByte start stop cursor = true ↔ start ≤ cursor ∧ cursor < stop := by
      simp [containsByte]
    "#
}

/// A Tree-sitter parser for Clojure source. It does not read or evaluate forms.
pub fn clojure_parser() -> Result<Parser, LanguageError> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_clojure::LANGUAGE.into())?;
    Ok(parser)
}

/// Source text and its concrete syntax tree, including any recovery nodes.
pub struct ParsedSource<'a> {
    source: &'a str,
    tree: Tree,
}

impl<'a> ParsedSource<'a> {
    pub fn parse(parser: &mut Parser, source: &'a str) -> Option<Self> {
        parser.parse(source, None).map(|tree| Self { source, tree })
    }

    pub fn source(&self) -> &'a str {
        self.source
    }

    pub fn root(&self) -> Node<'_> {
        self.tree.root_node()
    }
}

/// Tests membership in a half-open UTF-8 byte range.
pub fn contains_byte(range: Range<usize>, offset: usize) -> bool {
    span::contains_byte(range.start.into(), range.end.into(), offset.into())
}
