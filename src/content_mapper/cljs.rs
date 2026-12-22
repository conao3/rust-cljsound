//! ClojureScript views over the Tree-sitter syntax tree.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::Node;

use super::protocol::DirectivePolicy;
use crate::resolve::clojure_string;

/// A symbol split into its namespace and name, without metadata.
#[derive(Clone)]
pub struct Symbol<'a> {
    pub namespace: Option<(&'a str, Range<usize>)>,
    pub name: &'a str,
    pub range: Range<usize>,
}

impl Symbol<'_> {
    /// Drops `prefix` and `suffix` bytes from the name, as for `.-prop` and `Comp.`.
    pub fn trim(&self, prefix: usize, suffix: usize) -> Self {
        Self {
            namespace: self.namespace.clone(),
            name: &self.name[prefix..self.name.len() - suffix],
            range: self.range.start + prefix..self.range.end - suffix,
        }
    }
}

pub fn text<'a>(source: &'a str, node: Node<'_>) -> &'a str {
    &source[node.byte_range()]
}

pub fn symbol<'a>(source: &'a str, node: Node<'_>) -> Option<Symbol<'a>> {
    if node.kind() != "sym_lit" {
        return None;
    }
    let name = node.child_by_field_name("name")?;
    Some(Symbol {
        namespace: node
            .child_by_field_name("namespace")
            .map(|ns| (text(source, ns), ns.byte_range())),
        name: text(source, name),
        range: name.byte_range(),
    })
}

/// The name of an unqualified symbol.
pub fn simple_symbol<'a>(source: &'a str, node: Node<'_>) -> Option<&'a str> {
    symbol(source, node)
        .filter(|sym| sym.namespace.is_none())
        .map(|sym| sym.name)
}

/// The name of a keyword, without its colon or namespace.
pub fn keyword<'a>(source: &'a str, node: Node<'_>) -> Option<&'a str> {
    if node.kind() != "kwd_lit" {
        return None;
    }
    Some(text(source, node.child_by_field_name("name")?))
}

/// Like [`keyword`], but only for keywords without a namespace.
pub fn simple_keyword<'a>(source: &'a str, node: Node<'_>) -> Option<&'a str> {
    keyword(source, node).filter(|_| node.child_by_field_name("namespace").is_none())
}

/// The value of a string or character literal. ClojureScript characters are strings.
pub fn string(source: &str, node: Node<'_>) -> Option<String> {
    let text = text(source, node);
    match node.kind() {
        "str_lit" => clojure_string(text),
        "char_lit" => {
            let name = text.strip_prefix('\\')?;
            let mut chars = name.chars();
            let first = chars.next()?;
            if chars.as_str().is_empty() {
                return Some(first.to_string());
            }
            let c = match name {
                "newline" => '\n',
                "return" => '\r',
                "space" => ' ',
                "tab" => '\t',
                "backspace" => '\u{8}',
                "formfeed" => '\u{c}',
                _ => {
                    let radix = match first {
                        'u' => 16,
                        'o' => 8,
                        _ => return None,
                    };
                    char::from_u32(u32::from_str_radix(chars.as_str(), radix).ok()?)?
                }
            };
            Some(c.to_string())
        }
        _ => None,
    }
}

/// A static map key: a keyword or string.
pub fn static_key(source: &str, node: Node<'_>) -> Option<String> {
    keyword(source, node)
        .map(str::to_owned)
        .or_else(|| string(source, node).filter(|_| node.kind() == "str_lit"))
}

fn is_conditional(node: Node<'_>) -> bool {
    matches!(node.kind(), "read_cond_lit" | "splicing_read_cond_lit")
}

fn raw_values<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    node.children_by_field_name("value", &mut node.walk())
        .filter(|child| !child.is_error() && !child.is_missing())
        .collect()
}

/// Replaces reader conditionals with the forms their ClojureScript branch reads as.
pub fn expand<'t>(source: &str, node: Node<'t>) -> Vec<Node<'t>> {
    let mut pending = vec![node];
    let mut out = Vec::new();
    while let Some(node) = pending.pop() {
        if !is_conditional(node) {
            out.push(node);
            continue;
        }
        let branches = raw_values(node);
        let branch = |feature| {
            branches
                .as_chunks::<2>()
                .0
                .iter()
                .find(|pair| simple_keyword(source, pair[0]) == Some(feature))
                .map(|pair| pair[1])
        };
        let Some(selected) = branch("cljs").or_else(|| branch("default")) else {
            continue;
        };
        if node.kind() == "splicing_read_cond_lit" {
            pending.extend(raw_values(selected).into_iter().rev());
        } else {
            pending.push(selected);
        }
    }
    out
}

/// The forms inside a collection, without metadata, comments, discarded forms
/// or recovery nodes, and with reader conditionals resolved.
pub fn values<'t>(source: &str, node: Node<'t>) -> Vec<Node<'t>> {
    raw_values(node)
        .into_iter()
        .flat_map(|child| expand(source, child))
        .collect()
}

pub fn has_metadata(node: Node<'_>) -> bool {
    node.child_by_field_name("meta").is_some() || node.child_by_field_name("old_meta").is_some()
}

/// Top-level forms. Complete forms inside a recovery node are kept so an
/// unfinished form does not hide the rest of the buffer.
pub fn top_forms<'t>(source: &str, root: Node<'t>) -> Vec<Node<'t>> {
    let mut pending = vec![root];
    let mut out = Vec::new();
    while let Some(node) = pending.pop() {
        if node.is_error() || node.kind() == "source" {
            let children: Vec<_> = node.named_children(&mut node.walk()).collect();
            pending.extend(children.into_iter().rev());
        } else if !matches!(
            node.kind(),
            "comment" | "dis_expr" | "meta_lit" | "old_meta_lit"
        ) && !node.is_missing()
        {
            out.extend(expand(source, node));
        }
    }
    out
}

/// Visits every node outside discarded forms.
pub fn walk<'t>(root: Node<'t>, mut visit: impl FnMut(Node<'t>)) {
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        let skip = node.kind() == "dis_expr";
        if !skip {
            visit(node);
        }
        if !skip && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.node() == root {
                return;
            }
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// A suppression comment and the form it applies to.
#[derive(Clone)]
pub struct Suppression {
    pub policy: DirectivePolicy,
    pub range: Range<usize>,
}

/// Facts that need a pass over the whole file before projection.
#[derive(Default)]
pub struct Facts<'a> {
    /// Suppressions by the id of the node they precede.
    pub suppressions: HashMap<usize, Suppression>,
    /// Unqualified symbols in the component position of `[:> Comp ...]`.
    pub components: HashSet<&'a str>,
    /// Names defined at the top level, which hide `cljs.core` macros and functions.
    pub definitions: HashSet<&'a str>,
}

impl<'a> Facts<'a> {
    pub fn collect(source: &'a str, root: Node<'_>) -> Self {
        let mut facts = Self::default();
        walk(root, |node| match node.kind() {
            "comment" => {
                if let Some(suppression) = suppression(source, node)
                    && let Some(form) = following_form(node)
                {
                    for form in expand(source, form) {
                        facts.suppressions.insert(form.id(), suppression.clone());
                    }
                }
            }
            "vec_lit" => {
                if let [marker, component, ..] = values(source, node)[..]
                    && simple_keyword(source, marker) == Some(">")
                    && let Some(name) = simple_symbol(source, component)
                {
                    facts.components.insert(name);
                }
            }
            _ => {}
        });
        for form in top_forms(source, root) {
            if form.kind() == "list_lit"
                && let [head, name, ..] = values(source, form)[..]
                && let Some(head) = symbol(source, head)
                && head.name.starts_with("def")
                && let Some(name) = simple_symbol(source, name)
            {
                facts.definitions.insert(name);
            }
        }
        facts
    }
}

fn suppression(source: &str, comment: Node<'_>) -> Option<Suppression> {
    let line = text(source, comment).trim_end();
    let body = line.trim_start_matches(';').trim_start();
    let policy = match body.split_whitespace().next()? {
        "@cljsound-ts-ignore" => DirectivePolicy::Ignore,
        "@cljsound-ts-expect-error" => DirectivePolicy::Expect,
        _ => return None,
    };
    let start = comment.start_byte();
    Some(Suppression {
        policy,
        range: start..start + line.len(),
    })
}

fn following_form(comment: Node<'_>) -> Option<Node<'_>> {
    let mut node = comment.next_named_sibling()?;
    while node.kind() == "comment" {
        node = node.next_named_sibling()?;
    }
    (node.kind() != "dis_expr").then_some(node)
}
