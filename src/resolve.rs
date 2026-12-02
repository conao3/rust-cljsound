use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::checker::generated::{CljsoundCoreExpr as Expr, CljsoundSpan as Span};
use crate::parse::ParsedSource;

const MAX_DEPTH: usize = 48;
const MAX_SEQUENCE: usize = 48;
const CORE: &[&str] = &["let", "inc", "get", "some?", "defn", "defn-"];

pub fn resolve(parsed: &ParsedSource<'_>) -> Vec<Expr> {
    let top_level = children(parsed.root());
    let mut resolver = Resolver {
        source: parsed.source(),
        excluded: HashSet::new(),
        all_excluded: false,
    };
    top_level
        .into_iter()
        .map(|form| {
            resolver.namespace(&[form]);
            resolver.lower(form, &mut Vec::new(), 0)
        })
        .collect()
}

struct Resolver<'a> {
    source: &'a str,
    excluded: HashSet<&'a str>,
    all_excluded: bool,
}

impl<'a> Resolver<'a> {
    fn text(&self, n: Node<'_>) -> &'a str {
        &self.source[n.byte_range()]
    }

    fn namespace(&mut self, declarations: &[Node<'_>]) {
        for &form in declarations {
            if form.kind() != "list_lit" {
                continue;
            }
            let parts = namespace_forms(form);
            let Some(head) = parts.first().and_then(|n| self.symbol(*n)) else {
                continue;
            };
            match head {
                "ns" | "clojure.core/ns" => {
                    let clauses = parts.get(2..).unwrap_or_default();
                    if form.has_error() || has_reader_conditional(clauses) {
                        self.all_excluded = true;
                        continue;
                    }
                    for clause in clauses.iter().filter(|n| n.kind() == "list_lit") {
                        let opts = namespace_forms(*clause);
                        match opts.first().map(|n| self.text(*n)) {
                            Some(":refer-clojure") => {
                                for pair in opts[1..].as_chunks::<2>().0 {
                                    let names: Vec<_> = namespace_forms(pair[1])
                                        .into_iter()
                                        .filter_map(|n| self.binding(n))
                                        .collect();
                                    match self.text(pair[0]) {
                                        ":exclude" | ":rename" => {
                                            self.excluded.extend(names);
                                        }
                                        ":only" => self.excluded.extend(
                                            CORE.iter()
                                                .copied()
                                                .filter(|name| !names.contains(name)),
                                        ),
                                        _ => self.all_excluded = true,
                                    }
                                }
                            }
                            Some(":use") => self.all_excluded = true,
                            Some(":require") => self.require(&opts[1..]),
                            _ => {}
                        }
                    }
                }
                "declare" | "clojure.core/declare" => {
                    for name in &parts[1..] {
                        if let Some(name) = self.binding(*name) {
                            self.excluded.insert(name);
                        } else {
                            self.all_excluded = true;
                        }
                    }
                }
                "def"
                | "defn"
                | "defn-"
                | "defmacro"
                | "clojure.core/defn"
                | "clojure.core/defn-"
                | "clojure.core/defmacro" => {
                    if let Some(name) = parts.get(1) {
                        if let Some(name) = self.binding(*name) {
                            self.excluded.insert(name);
                        } else {
                            self.all_excluded = true;
                        }
                    }
                }
                "in-ns"
                | "refer"
                | "use"
                | "refer-clojure"
                | "clojure.core/in-ns"
                | "clojure.core/refer"
                | "clojure.core/use"
                | "clojure.core/refer-clojure" => {
                    self.all_excluded = true;
                }
                _ => {}
            }
        }
    }

    fn require(&mut self, specs: &[Node<'_>]) {
        let mut pending = specs.to_vec();
        while let Some(spec) = pending.pop() {
            if !matches!(spec.kind(), "vec_lit" | "list_lit") {
                continue;
            }
            let parts = namespace_forms(spec);
            let args = parts.get(1..).unwrap_or_default();
            if args.first().is_some_and(|n| n.kind() != "kwd_lit") {
                pending.extend(args);
                continue;
            }
            let options = args.as_chunks::<2>().0;
            let mut renamed = HashMap::new();
            for pair in options
                .iter()
                .filter(|pair| self.text(pair[0]) == ":rename")
            {
                for [from, to] in namespace_forms(pair[1]).as_chunks::<2>().0 {
                    if let (Some(from), Some(to)) = (self.binding(*from), self.binding(*to)) {
                        renamed.insert(from, to);
                    }
                }
            }
            for pair in options {
                if self.text(pair[0]) != ":refer" {
                    continue;
                }
                if self.text(pair[1]) == ":all" {
                    self.all_excluded = true;
                } else {
                    for node in namespace_forms(pair[1]) {
                        if let Some(name) = self.binding(node) {
                            self.excluded.insert(*renamed.get(name).unwrap_or(&name));
                        }
                    }
                }
            }
        }
    }

    fn keyword(&self, n: Node<'_>) -> Option<&'a str> {
        (n.kind() == "kwd_lit")
            .then(|| self.text(n))
            .and_then(|text| text.strip_prefix(':'))
            .filter(|name| !name.is_empty() && !name.starts_with(':'))
    }

    fn binding(&self, n: Node<'_>) -> Option<&'a str> {
        let name = self.symbol(n)?;
        (!name.contains(['/', '.']) && name != "&").then_some(name)
    }

    fn symbol(&self, n: Node<'_>) -> Option<&'a str> {
        if n.kind() != "sym_lit" {
            return None;
        }
        let name = n.child_by_field_name("name")?;
        let start = n
            .child_by_field_name("namespace")
            .map_or(name.start_byte(), |ns| ns.start_byte());
        Some(&self.source[start..name.end_byte()])
    }

    fn lower(&self, n: Node<'_>, env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let expr = if depth >= MAX_DEPTH {
            unchecked("nesting-limit")
        } else if n.is_error() || n.is_missing() {
            unchecked("syntax-error")
        } else {
            match n.kind() {
                "nil_lit" => Expr::Nil,
                "bool_lit" => Expr::Bool {
                    value: self.text(n) == "true",
                },
                "num_lit" => integer(self.text(n)).map_or_else(
                    || unchecked("unsupported-number"),
                    |value| Expr::Int64 { value },
                ),
                "str_lit" => clojure_string(self.text(n)).map_or_else(
                    || unchecked("unsupported-string"),
                    |value| Expr::Str { value },
                ),
                "kwd_lit" => self.keyword(n).map_or_else(
                    || unchecked("auto-resolved-keyword"),
                    |key| Expr::Kw { name: key.into() },
                ),
                "sym_lit" => env
                    .iter()
                    .rev()
                    .position(|name| Some(*name) == self.symbol(n))
                    .map_or_else(
                        || unchecked("unresolved-symbol"),
                        |i| Expr::Var { index: i.into() },
                    ),
                "map_lit" if !n.has_error() => self.map(n, env, depth + 1),
                "list_lit" if !n.has_error() => self.list(n, env, depth + 1),
                "map_lit" | "list_lit" => unchecked("syntax-error"),
                "quoting_lit" | "syn_quoting_lit" | "var_quoting_lit" => unchecked("quoted-form"),
                "dis_expr" => unchecked("discarded-form"),
                "read_cond_lit" | "splicing_read_cond_lit" => unchecked("reader-conditional"),
                _ => unchecked("unsupported-form"),
            }
        };
        Expr::At {
            span: span(n),
            expr: Box::new(expr),
        }
    }

    fn map(&self, n: Node<'_>, env: &mut Vec<&'a str>, depth: usize) -> Expr {
        if n.child_by_field_name("meta").is_some() || n.child_by_field_name("old_meta").is_some() {
            return unchecked("unsupported-metadata");
        }
        let nodes = forms(n);
        if has_splice(&nodes) {
            return unchecked("reader-conditional");
        }
        let (pairs, remainder) = nodes.as_chunks::<2>();
        if !remainder.is_empty() {
            return unchecked("incomplete-map");
        }
        if nodes.len() > 2 * MAX_SEQUENCE {
            return unchecked("map-size-limit");
        }
        let mut tail = Expr::EmptyMap;
        for pair in pairs.iter().rev() {
            let Some(key) = self.keyword(pair[0]) else {
                return unchecked("non-keyword-map-key");
            };
            tail = Expr::Entry {
                key: key.into(),
                value: Box::new(self.lower(pair[1], env, depth)),
                rest: Box::new(tail),
            };
        }
        tail
    }

    fn list(&self, n: Node<'_>, env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let nodes = forms(n);
        if has_splice(&nodes) {
            return unchecked("reader-conditional");
        }
        let Some((&head, args)) = nodes.split_first() else {
            return unchecked("unsupported-empty-list");
        };
        if let Some(key) = self.keyword(head) {
            return match args {
                [map] | [map, _] => Expr::Get {
                    map: Box::new(self.lower(*map, env, depth)),
                    key: Box::new(Expr::At {
                        span: span(head),
                        expr: Box::new(Expr::Kw { name: key.into() }),
                    }),
                    fallback: Box::new(
                        args.get(1)
                            .map_or(Expr::Nil, |n| self.lower(*n, env, depth)),
                    ),
                },
                _ => arity("keyword lookup", args.len()),
            };
        }
        let Some(name) = self.symbol(head) else {
            return unchecked("unresolved-call");
        };
        let op = if matches!(name, "if" | "do" | "def") {
            name
        } else if let Some(core) = name.strip_prefix("clojure.core/") {
            core
        } else if !self.all_excluded && !self.excluded.contains(name) && !env.contains(&name) {
            name
        } else {
            return unchecked("shadowed-or-unresolved-call");
        };
        let mut args = args.iter().map(|n| self.lower(*n, env, depth));
        match (op, name, nodes.len() - 1) {
            ("if", "if", 2 | 3) => Expr::IfE {
                test: Box::new(args.next().unwrap()),
                yes: Box::new(args.next().unwrap()),
                no: Box::new(args.next().unwrap_or(Expr::Nil)),
            },
            ("inc", _, 1) => Expr::Inc {
                arg: Box::new(args.next().unwrap()),
            },
            ("some?", _, 1) => Expr::SomeQ {
                arg: Box::new(args.next().unwrap()),
            },
            ("get", _, 2 | 3) => Expr::Get {
                map: Box::new(args.next().unwrap()),
                key: Box::new(args.next().unwrap()),
                fallback: Box::new(args.next().unwrap_or(Expr::Nil)),
            },
            ("inc" | "some?" | "get", _, n) => arity(op, n),
            ("let", _, _) => self.let_form(&nodes[1..], env, depth),
            ("do", "do", _) => self.body(&nodes[1..], env, depth),
            ("def", "def", 2) if depth == 1 && self.binding(nodes[1]).is_some() => {
                inspect(self.lower(nodes[2], env, depth))
            }
            ("defn" | "defn-", _, _) if depth == 1 => self.defn(&nodes[1..], env, depth),
            _ => unchecked("unsupported-call"),
        }
    }

    fn body(&self, forms: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        if forms.len() > MAX_SEQUENCE {
            return unchecked("body-size-limit");
        }
        let mut lowered = forms.iter().rev().map(|n| self.lower(*n, env, depth));
        let tail = lowered.next().unwrap_or(Expr::Nil);
        lowered.fold(tail, |rest, first| Expr::Seq {
            first: Box::new(first),
            rest: Box::new(rest),
        })
    }

    fn let_form(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let Some((&bindings, body)) = nodes.split_first() else {
            return unchecked("invalid-let");
        };
        if bindings.kind() != "vec_lit" {
            return unchecked("invalid-let");
        }
        let entries = forms(bindings);
        if has_splice(&entries) {
            return unchecked("reader-conditional");
        }
        let (pairs, remainder) = entries.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_SEQUENCE {
            return unchecked("invalid-let-bindings");
        }
        let start = env.len();
        let mut bindings = Vec::new();
        for pair in pairs {
            let Some(name) = self.binding(pair[0]) else {
                env.truncate(start);
                return unchecked("unsupported-destructuring");
            };
            bindings.push((span(pair[0]), self.lower(pair[1], env, depth)));
            env.push(name);
        }
        let body = self.body(body, env, depth);
        env.truncate(start);
        bindings
            .into_iter()
            .rev()
            .fold(body, |body, (binder, value)| Expr::LetE {
                binder,
                value: Box::new(value),
                body: Box::new(body),
            })
    }

    fn defn(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let mut tail = nodes.get(1..).unwrap_or_default();
        for kind in ["str_lit", "map_lit"] {
            if tail.first().is_some_and(|node| node.kind() == kind) {
                tail = &tail[1..];
            }
        }
        let Some((&params, body)) = tail.split_first() else {
            return unchecked("unsupported-defn");
        };
        if params.kind() != "vec_lit" {
            return unchecked("unsupported-defn");
        }
        let params = forms(params);
        if params.len() > MAX_SEQUENCE {
            return unchecked("parameter-limit");
        }
        let Some(names) = params
            .iter()
            .map(|p| self.binding(*p))
            .collect::<Option<Vec<_>>>()
        else {
            return unchecked("unsupported-parameters");
        };
        let start = env.len();
        env.extend(names);
        let expr = self.body(body, env, depth);
        env.truncate(start);
        inspect(expr)
    }
}

fn children(n: Node<'_>) -> Vec<Node<'_>> {
    n.named_children(&mut n.walk())
        .filter(|n| n.kind() != "comment")
        .collect()
}

fn forms(n: Node<'_>) -> Vec<Node<'_>> {
    children(n)
        .into_iter()
        .filter(|n| n.kind() != "dis_expr")
        .collect()
}

fn namespace_forms(n: Node<'_>) -> Vec<Node<'_>> {
    forms(n)
        .into_iter()
        .filter(|n| !matches!(n.kind(), "meta_lit" | "old_meta_lit"))
        .collect()
}

fn has_reader_conditional(nodes: &[Node<'_>]) -> bool {
    let mut pending = nodes.to_vec();
    while let Some(node) = pending.pop() {
        match node.kind() {
            "read_cond_lit" | "splicing_read_cond_lit" => return true,
            "list_lit" | "vec_lit" | "map_lit" => pending.extend(namespace_forms(node)),
            _ => {}
        }
    }
    false
}

fn has_splice(nodes: &[Node<'_>]) -> bool {
    nodes.iter().any(|n| n.kind() == "splicing_read_cond_lit")
}

fn span(n: Node<'_>) -> Span {
    Span {
        start: n.start_byte() as u64,
        stop: n.end_byte() as u64,
    }
}

fn unchecked(reason: &str) -> Expr {
    Expr::Unchecked {
        reason: reason.into(),
    }
}

fn inspect(body: Expr) -> Expr {
    Expr::Seq {
        first: Box::new(unchecked("definition")),
        rest: Box::new(body),
    }
}

fn arity(op: &str, count: usize) -> Expr {
    Expr::WrongArity {
        operation: op.into(),
        actual: count.into(),
    }
}

fn integer(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (digits, radix) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (hex, 16)
    } else if digits.len() > 1 && digits.starts_with('0') {
        (digits, 8)
    } else {
        (digits, 10)
    };
    let value = i128::from_str_radix(digits, radix).ok()?;
    let signed = if text.starts_with('-') {
        value.checked_neg()?
    } else {
        value
    };
    signed.try_into().ok()
}

fn clojure_string(text: &str) -> Option<String> {
    let mut inside = text.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut result = String::new();
    while let Some(c) = inside.next() {
        let c = if c == '\\' {
            match inside.next()? {
                't' => '\t',
                'r' => '\r',
                'n' => '\n',
                'b' => '\u{8}',
                'f' => '\u{c}',
                c @ ('"' | '\\') => c,
                'u' => {
                    let mut code = 0;
                    for _ in 0..4 {
                        code = code * 16 + inside.next()?.to_digit(16)?;
                    }
                    char::from_u32(code)?
                }
                _ => return None,
            }
        } else {
            c
        };
        result.push(c);
    }
    Some(result)
}
