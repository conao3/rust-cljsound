use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::checker::generated::{
    CljsoundCollectionOp as CollectionOp, CljsoundCoreExpr as Expr, CljsoundNumericOp as NumericOp,
    CljsoundSpan as Span, CljsoundTy as Ty, context_arg,
};
use crate::parse::{ParsedSource, clojure_parser};

const MAX_DEPTH: usize = 48;
const MAX_SEQUENCE: usize = 48;
const MAX_DESTRUCTURED_BINDINGS: usize = 128;
const CORE: &[&str] = &[
    "let",
    "when",
    "when-not",
    "if-not",
    "when-let",
    "when-some",
    "if-let",
    "if-some",
    "and",
    "or",
    "loop",
    "cond",
    "inc",
    "get",
    "some?",
    "defn",
    "defn-",
    "first",
    "rest",
    "next",
    "count",
    "assoc",
    "conj",
    "+",
    "-",
    "*",
    "<",
    "<=",
    ">",
    ">=",
    "==",
];

pub fn resolve(parsed: &ParsedSource<'_>) -> Vec<Expr> {
    let top_level = children(parsed.root());
    let mut resolver = Resolver {
        source: parsed.source(),
        excluded: HashSet::new(),
        all_excluded: false,
        aliases: HashMap::new(),
        malli_refer_arrow: false,
        malli_schemas: HashMap::new(),
    };
    for &form in &top_level {
        resolver.scan_malli_ns(form);
    }
    for &form in &top_level {
        resolver.scan_malli_arrow(form);
    }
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
    aliases: HashMap<&'a str, &'a str>,
    malli_refer_arrow: bool,
    malli_schemas: HashMap<&'a str, Node<'a>>,
}

#[derive(Default)]
struct ContractSpec {
    arities: HashMap<usize, Vec<Option<Ty>>>,
}

impl ContractSpec {
    fn for_arity(&self, arity: usize) -> Option<Vec<Option<Ty>>> {
        let inputs = self.arities.get(&arity)?;
        inputs.iter().any(Option::is_some).then(|| inputs.clone())
    }
}

impl<'a> Resolver<'a> {
    fn text(&self, n: Node<'_>) -> &'a str {
        &self.source[n.byte_range()]
    }

    fn scan_malli_ns(&mut self, form: Node<'a>) {
        if form.kind() != "list_lit" || form.has_error() {
            return;
        }
        let parts = namespace_forms(form);
        let Some("ns" | "clojure.core/ns") = parts.first().and_then(|n| self.symbol(*n)) else {
            return;
        };
        for clause in parts.get(2..).unwrap_or_default() {
            if clause.kind() != "list_lit" {
                continue;
            }
            let opts = namespace_forms(*clause);
            if opts.first().map(|n| self.text(*n)) != Some(":require") {
                continue;
            }
            let mut pending: Vec<(Option<&'a str>, Node<'a>)> =
                opts[1..].iter().map(|&n| (None, n)).collect();
            while let Some((prefix, spec)) = pending.pop() {
                if !matches!(spec.kind(), "vec_lit" | "list_lit") {
                    continue;
                }
                let spec_parts = namespace_forms(spec);
                let Some(ns_sym) = spec_parts.first().and_then(|n| self.symbol(*n)) else {
                    continue;
                };
                let args = spec_parts.get(1..).unwrap_or_default();
                if args.first().is_some_and(|n| n.kind() != "kwd_lit") {
                    for &child in args {
                        pending.push((Some(ns_sym), child));
                    }
                    continue;
                }
                let is_malli_core = match prefix {
                    Some(p) => p == "malli" && ns_sym == "core",
                    None => ns_sym == "malli.core",
                };
                let options = args.as_chunks::<2>().0;
                for pair in options {
                    match self.text(pair[0]) {
                        ":as" => {
                            if let Some(alias) = self.binding(pair[1]) {
                                let target = if is_malli_core { "malli.core" } else { ns_sym };
                                self.aliases.insert(alias, target);
                            }
                        }
                        ":refer" if is_malli_core => {
                            if self.text(pair[1]) == ":all" {
                                self.malli_refer_arrow = true;
                            } else {
                                for node in namespace_forms(pair[1]) {
                                    if self.symbol(node) == Some("=>") {
                                        self.malli_refer_arrow = true;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn scan_malli_arrow(&mut self, form: Node<'a>) {
        if form.kind() != "list_lit" || form.has_error() {
            return;
        }
        let parts = forms(form);
        if parts.len() != 3 {
            return;
        }
        let Some(head) = self.symbol(parts[0]) else {
            return;
        };
        let is_arrow = if let Some((ns, name)) = head.split_once('/') {
            name == "=>"
                && (ns == "malli.core"
                    || self.aliases.get(ns) == Some(&"malli.core")
                    || (ns == "m" && !self.aliases.contains_key("m")))
        } else {
            head == "=>" && self.malli_refer_arrow
        };
        if !is_arrow {
            return;
        }
        if let Some(fn_name) = self.binding(parts[1]) {
            self.malli_schemas.insert(fn_name, parts[2]);
        }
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

    fn binding_names(&self, n: Node<'_>, names: &mut Vec<&'a str>, depth: usize) -> Option<()> {
        if depth >= MAX_DEPTH || names.len() >= MAX_SEQUENCE {
            return None;
        }
        if let Some(name) = self.binding(n) {
            names.push(name);
            return Some(());
        }
        let entries = forms(n);
        if has_splice(&entries) {
            return None;
        }
        match n.kind() {
            "vec_lit" => {
                let mut iter = entries.into_iter();
                while let Some(entry) = iter.next() {
                    match self.text(entry) {
                        "&" => self.binding_names(iter.next()?, names, depth + 1)?,
                        ":as" => names.push(self.binding(iter.next()?)?),
                        _ => self.binding_names(entry, names, depth + 1)?,
                    }
                }
            }
            "map_lit" => {
                let (pairs, remainder) = entries.as_chunks::<2>();
                if !remainder.is_empty() {
                    return None;
                }
                for &[key, value] in pairs {
                    match self.text(key) {
                        ":or" if value.kind() == "map_lit" => (),
                        ":as" => names.push(self.binding(value)?),
                        keyword if key.kind() == "kwd_lit" => {
                            let directive = keyword.trim_start_matches(':').rsplit('/').next()?;
                            if !matches!(directive, "keys" | "syms" | "strs")
                                || value.kind() != "vec_lit"
                            {
                                return None;
                            }
                            for item in forms(value) {
                                if !matches!(item.kind(), "kwd_lit" | "sym_lit") {
                                    return None;
                                }
                                let name = item.child_by_field_name("name")?;
                                names.push(self.text(name));
                                if names.len() > MAX_SEQUENCE {
                                    return None;
                                }
                            }
                        }
                        _ => self.binding_names(key, names, depth + 1)?,
                    }
                }
            }
            _ => return None,
        }
        (names.len() <= MAX_SEQUENCE).then_some(())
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
                "vec_lit" if !n.has_error() => self.vector(n, env, depth + 1),
                "list_lit" if !n.has_error() => self.list(n, env, depth + 1),
                "map_lit" | "vec_lit" | "list_lit" => unchecked("syntax-error"),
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

    fn vector(&self, n: Node<'_>, env: &mut Vec<&'a str>, depth: usize) -> Expr {
        if n.child_by_field_name("meta").is_some() || n.child_by_field_name("old_meta").is_some() {
            return unchecked("unsupported-metadata");
        }
        let items = forms(n);
        if has_splice(&items) {
            return unchecked("reader-conditional");
        }
        if items.len() > MAX_SEQUENCE {
            return unchecked("vector-size-limit");
        }
        items
            .into_iter()
            .rev()
            .fold(Expr::EmptyVector, |rest, item| Expr::VectorCons {
                value: Box::new(self.lower(item, env, depth)),
                rest: Box::new(rest),
            })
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
        let op = if matches!(name, "if" | "do" | "def" | "recur") {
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
            ("first" | "rest" | "next" | "count", _, 1) => Expr::Collection {
                op: match op {
                    "first" => CollectionOp::First,
                    "rest" => CollectionOp::Rest,
                    "next" => CollectionOp::Next,
                    _ => CollectionOp::Count,
                },
                arg: Box::new(args.next().unwrap()),
            },
            ("get", _, 2 | 3) => Expr::Get {
                map: Box::new(args.next().unwrap()),
                key: Box::new(args.next().unwrap()),
                fallback: Box::new(args.next().unwrap_or(Expr::Nil)),
            },
            ("inc" | "some?" | "get" | "first" | "rest" | "next" | "count", _, n) => arity(op, n),
            ("+" | "-" | "*" | "<" | "<=" | ">" | ">=" | "==", _, _) => {
                self.numeric(op, span(head), &nodes[1..], env, depth)
            }
            ("conj", _, 0) => Expr::EmptyVector,
            ("conj", _, 1) => args.next().unwrap(),
            ("conj", _, 2) => conj(args.next().unwrap(), args.next().unwrap()),
            ("conj", _, _) => self.eager(&nodes[1..], env, depth, |mut vars| {
                let first = vars.next().unwrap();
                vars.fold(first, conj)
            }),
            ("assoc", _, 0..=2) => arity(op, nodes.len() - 1),
            ("assoc", _, 3) => assoc(
                args.next().unwrap(),
                args.next().unwrap(),
                args.next().unwrap(),
            ),
            ("assoc", _, n) if n % 2 == 1 => self.eager(&nodes[1..], env, depth, |mut vars| {
                let mut map = vars.next().unwrap();
                while let Some(key) = vars.next() {
                    map = assoc(map, key, vars.next().unwrap());
                }
                map
            }),
            ("assoc", _, _) => unchecked("assoc-unpaired-key"),
            ("let", _, _) => self.let_form(&nodes[1..], env, depth),
            ("when", _, 1..) => Expr::IfE {
                test: Box::new(self.lower(nodes[1], env, depth)),
                yes: Box::new(self.body(&nodes[2..], env, depth)),
                no: Box::new(Expr::Nil),
            },
            ("when", _, _) => unchecked("invalid-when"),
            ("when-not", _, 1..) => Expr::IfE {
                test: Box::new(self.lower(nodes[1], env, depth)),
                yes: Box::new(Expr::Nil),
                no: Box::new(self.body(&nodes[2..], env, depth)),
            },
            ("when-not", _, _) => unchecked("invalid-when-not"),
            ("if-not", _, 2 | 3) => Expr::IfE {
                test: Box::new(self.lower(nodes[1], env, depth)),
                yes: Box::new(
                    nodes
                        .get(3)
                        .map_or(Expr::Nil, |n| self.lower(*n, env, depth)),
                ),
                no: Box::new(self.lower(nodes[2], env, depth)),
            },
            ("if-not", _, _) => unchecked("invalid-if-not"),
            ("and", _, _) => self.logical(true, &nodes[1..], env, depth),
            ("or", _, _) => self.logical(false, &nodes[1..], env, depth),
            ("when-let" | "when-some" | "if-let" | "if-some", _, _) => {
                self.binding_conditional(op, &nodes[1..], env, depth)
            }
            ("loop", _, _) => self.loop_form(&nodes[1..], env, depth),
            ("cond", _, _) => self.cond(&nodes[1..], env, depth),
            ("recur", "recur", _) => Expr::Seq {
                first: Box::new(unchecked("recur")),
                rest: Box::new(self.body(&nodes[1..], env, depth)),
            },
            ("do", "do", _) => self.body(&nodes[1..], env, depth),
            ("def", "def", 2) if depth == 1 && self.binding(nodes[1]).is_some() => {
                inspect(self.lower(nodes[2], env, depth))
            }
            ("defn" | "defn-", _, _) if depth == 1 => self.defn(&nodes[1..], env, depth, n),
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

    fn cond(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let (pairs, remainder) = nodes.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_SEQUENCE {
            return unchecked("invalid-cond");
        }
        pairs.iter().rev().fold(Expr::Nil, |no, &[test, yes]| {
            let yes = self.lower(yes, env, depth);
            if self.keyword(test) == Some("else") {
                return yes;
            }
            Expr::IfE {
                test: Box::new(self.lower(test, env, depth)),
                yes: Box::new(yes),
                no: Box::new(no),
            }
        })
    }

    fn eager(
        &self,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
        body: impl FnOnce(std::vec::IntoIter<Expr>) -> Expr,
    ) -> Expr {
        if nodes.len() > MAX_SEQUENCE {
            return unchecked("argument-limit");
        }
        let start = env.len();
        let mut inits = Vec::with_capacity(nodes.len());
        for &node in nodes {
            inits.push(self.lower(node, env, depth));
            env.push("");
        }
        env.truncate(start);
        let contexts = inits
            .iter()
            .map(|init| context_arg(init.clone()))
            .collect::<Vec<_>>();
        let vars = (0..nodes.len())
            .rev()
            .zip(&contexts)
            .map(|(index, &contextual)| {
                with_source_context(
                    Expr::Var {
                        index: index.into(),
                    },
                    contextual,
                )
            })
            .collect::<Vec<_>>();
        let lowered = inits
            .into_iter()
            .rev()
            .fold(body(vars.into_iter()), |body, value| Expr::LetE {
                binder: synthetic_span(),
                value: Box::new(value),
                body: Box::new(body),
            });
        // Generated let bindings must not make a literal-only call contextual.
        with_source_context(lowered, contexts.into_iter().any(|contextual| contextual))
    }

    fn numeric(
        &self,
        name: &str,
        operator: Span,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let op = match name {
            "+" => NumericOp::Add,
            "-" => NumericOp::Sub,
            "*" => NumericOp::Mul,
            "<" => NumericOp::Lt,
            "<=" => NumericOp::Le,
            ">" => NumericOp::Gt,
            ">=" => NumericOp::Ge,
            _ => NumericOp::Eq,
        };
        let identity = Expr::Int64 {
            value: i64::from(name == "*"),
        };
        let arithmetic = matches!(name, "+" | "-" | "*");
        match nodes {
            [] if matches!(name, "+" | "*") => identity,
            [] => arity(name, 0),
            [arg] if name == "-" => number(op, identity, self.lower(*arg, env, depth)),
            [arg] if arithmetic => Expr::NumericIdentity {
                multiply: name == "*",
                arg: Box::new(self.lower(*arg, env, depth)),
            },
            [arg] => Expr::Seq {
                first: Box::new(self.lower(*arg, env, depth)),
                rest: Box::new(Expr::Bool { value: true }),
            },
            [left, right] => number(
                op,
                self.lower(*left, env, depth),
                self.lower(*right, env, depth),
            ),
            _ => self.eager(nodes, env, depth, |mut vars| {
                let checked = |left, right| Expr::At {
                    span: operator.clone(),
                    expr: Box::new(number(op, left, right)),
                };
                if arithmetic {
                    let first = vars.next().unwrap();
                    return vars.fold(first, checked);
                }
                let mut vars = vars.rev().peekable();
                let mut right = vars.next().unwrap();
                let mut result = Expr::Bool { value: true };
                while let Some(left) = vars.next() {
                    // Later comparisons are skipped if an earlier pair returns false.
                    let test = if vars.peek().is_none() {
                        checked(left.clone(), right)
                    } else {
                        number(op, left.clone(), right)
                    };
                    result = Expr::IfE {
                        test: Box::new(test),
                        yes: Box::new(result),
                        no: Box::new(Expr::Bool { value: false }),
                    };
                    right = left;
                }
                result
            }),
        }
    }

    fn logical(
        &self,
        is_and: bool,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        if nodes.len() > MAX_SEQUENCE {
            return unchecked("argument-limit");
        }
        match nodes {
            [] => {
                if is_and {
                    Expr::Bool { value: true }
                } else {
                    Expr::Nil
                }
            }
            [only] => self.lower(*only, env, depth),
            [head, rest @ ..] => {
                let first = self.lower(*head, env, depth);
                env.push("");
                let tail = self.logical(is_and, rest, env, depth);
                env.pop();
                let var0 = Expr::Var {
                    index: 0usize.into(),
                };
                let (yes, no) = if is_and { (tail, var0) } else { (var0, tail) };
                Expr::LetE {
                    binder: synthetic_span(),
                    value: Box::new(first),
                    body: Box::new(Expr::IfE {
                        test: Box::new(Expr::Var {
                            index: 0usize.into(),
                        }),
                        yes: Box::new(yes),
                        no: Box::new(no),
                    }),
                }
            }
        }
    }

    fn push_destructure(
        &self,
        pat: Node<'_>,
        init: Expr,
        env: &mut Vec<&'a str>,
        bindings: &mut Vec<(Span, Expr)>,
        depth: usize,
    ) -> bool {
        if depth >= MAX_DEPTH || bindings.len() >= MAX_DESTRUCTURED_BINDINGS {
            return false;
        }
        if let Some(name) = self.binding(pat) {
            bindings.push((span(pat), init));
            env.push(name);
            return true;
        }
        let entries = forms(pat);
        if has_splice(&entries) {
            return false;
        }
        match pat.kind() {
            "map_lit" => {
                let (pairs, remainder) = entries.as_chunks::<2>();
                if !remainder.is_empty() {
                    return false;
                }
                let mut or_defaults: HashMap<&'a str, Node<'_>> = HashMap::new();
                let mut as_binding: Option<(Span, &'a str)> = None;
                for &[key, value] in pairs {
                    match self.text(key) {
                        ":or" => {
                            if value.kind() != "map_lit" {
                                return false;
                            }
                            let or_entries = forms(value);
                            if has_splice(&or_entries) {
                                return false;
                            }
                            let (or_pairs, or_rem) = or_entries.as_chunks::<2>();
                            if !or_rem.is_empty() {
                                return false;
                            }
                            for &[or_k, or_v] in or_pairs {
                                let Some(name) = self.binding(or_k) else {
                                    return false;
                                };
                                or_defaults.insert(name, or_v);
                            }
                        }
                        ":as" => {
                            let Some(name) = self.binding(value) else {
                                return false;
                            };
                            as_binding = Some((span(value), name));
                        }
                        _ => {}
                    }
                }
                let tmp_idx = env.len();
                bindings.push((
                    synthetic_span(),
                    Expr::DestructMap {
                        arg: Box::new(init),
                    },
                ));
                env.push("");
                if let Some((as_span, as_name)) = as_binding {
                    bindings.push((as_span, var_at(env, tmp_idx)));
                    env.push(as_name);
                }
                for &[key, value] in pairs {
                    match self.text(key) {
                        ":or" | ":as" => continue,
                        raw if key.kind() == "kwd_lit" => {
                            let Some(stripped) = raw.strip_prefix(':') else {
                                return false;
                            };
                            let auto_resolved = stripped.starts_with(':');
                            let (dir_ns, directive) =
                                match stripped.trim_start_matches(':').rsplit_once('/') {
                                    Some((ns, d)) => (Some(ns), d),
                                    None => (None, stripped.trim_start_matches(':')),
                                };
                            if !matches!(directive, "keys" | "syms" | "strs")
                                || value.kind() != "vec_lit"
                            {
                                return false;
                            }
                            let items = forms(value);
                            if has_splice(&items) {
                                return false;
                            }
                            for item in items {
                                if bindings.len() >= MAX_DESTRUCTURED_BINDINGS {
                                    return false;
                                }
                                if !matches!(item.kind(), "kwd_lit" | "sym_lit") {
                                    return false;
                                }
                                let Some(name_node) = item.child_by_field_name("name") else {
                                    return false;
                                };
                                let local_name = self.text(name_node);
                                let val_expr = if directive == "keys" && !auto_resolved {
                                    let item_raw = self.text(item);
                                    if item.kind() == "kwd_lit" && item_raw.starts_with("::") {
                                        unchecked("auto-resolved-keyword")
                                    } else {
                                        let kw_name = if let Some(item_ns) =
                                            item.child_by_field_name("namespace")
                                        {
                                            format!("{}/{local_name}", self.text(item_ns))
                                        } else if let Some(ns) = dir_ns {
                                            format!("{ns}/{local_name}")
                                        } else {
                                            local_name.to_owned()
                                        };
                                        let fallback =
                                            or_defaults.get(local_name).map_or(Expr::Nil, |&def| {
                                                self.lower(def, env, depth + 1)
                                            });
                                        Expr::Get {
                                            map: Box::new(var_at(env, tmp_idx)),
                                            key: Box::new(Expr::Kw { name: kw_name }),
                                            fallback: Box::new(fallback),
                                        }
                                    }
                                } else {
                                    unchecked("destructured-local")
                                };
                                bindings.push((span(item), val_expr));
                                env.push(local_name);
                            }
                        }
                        _ => {
                            if let Some(kw_name) = self.keyword(value) {
                                if let Some(local_name) = self.binding(key) {
                                    let fallback = or_defaults
                                        .get(local_name)
                                        .map_or(Expr::Nil, |&def| self.lower(def, env, depth + 1));
                                    bindings.push((
                                        span(key),
                                        Expr::Get {
                                            map: Box::new(var_at(env, tmp_idx)),
                                            key: Box::new(Expr::Kw {
                                                name: kw_name.into(),
                                            }),
                                            fallback: Box::new(fallback),
                                        },
                                    ));
                                    env.push(local_name);
                                } else {
                                    let nested_init = Expr::Get {
                                        map: Box::new(var_at(env, tmp_idx)),
                                        key: Box::new(Expr::Kw {
                                            name: kw_name.into(),
                                        }),
                                        fallback: Box::new(Expr::Nil),
                                    };
                                    if !self.push_destructure(
                                        key,
                                        nested_init,
                                        env,
                                        bindings,
                                        depth + 1,
                                    ) {
                                        return false;
                                    }
                                }
                            } else {
                                let mut names = Vec::new();
                                if self.binding_names(key, &mut names, depth + 1).is_none() {
                                    return false;
                                }
                                for name in names {
                                    if bindings.len() >= MAX_DESTRUCTURED_BINDINGS {
                                        return false;
                                    }
                                    bindings
                                        .push((synthetic_span(), unchecked("destructured-local")));
                                    env.push(name);
                                }
                            }
                        }
                    }
                }
                true
            }
            "vec_lit" => {
                let tmp_idx = env.len();
                bindings.push((synthetic_span(), init));
                env.push("");
                let mut tail_idx = tmp_idx;
                let mut seen_positional = false;
                let mut iter = entries.into_iter().peekable();
                while let Some(entry) = iter.next() {
                    if bindings.len() >= MAX_DESTRUCTURED_BINDINGS {
                        return false;
                    }
                    match self.text(entry) {
                        "&" => {
                            let Some(rest_pat) = iter.next() else {
                                return false;
                            };
                            let rest_expr = if seen_positional {
                                Expr::Collection {
                                    op: CollectionOp::Next,
                                    arg: Box::new(var_at(env, tail_idx)),
                                }
                            } else {
                                unchecked("destructured-local")
                            };
                            if !self.push_destructure(rest_pat, rest_expr, env, bindings, depth + 1)
                            {
                                return false;
                            }
                        }
                        ":as" => {
                            let Some(as_node) = iter.next() else {
                                return false;
                            };
                            let Some(as_name) = self.binding(as_node) else {
                                return false;
                            };
                            bindings.push((span(as_node), var_at(env, tmp_idx)));
                            env.push(as_name);
                        }
                        _ => {
                            let elem_expr = Expr::Collection {
                                op: CollectionOp::First,
                                arg: Box::new(var_at(env, tail_idx)),
                            };
                            if !self.push_destructure(entry, elem_expr, env, bindings, depth + 1) {
                                return false;
                            }
                            if iter
                                .peek()
                                .is_some_and(|next| !matches!(self.text(*next), ":as" | "&"))
                            {
                                let next_tail_idx = env.len();
                                bindings.push((
                                    synthetic_span(),
                                    Expr::Collection {
                                        op: CollectionOp::Rest,
                                        arg: Box::new(var_at(env, tail_idx)),
                                    },
                                ));
                                env.push("");
                                tail_idx = next_tail_idx;
                            }
                            seen_positional = true;
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn binding_conditional(
        &self,
        op: &str,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let is_when = matches!(op, "when-let" | "when-some");
        let is_some = matches!(op, "if-some" | "when-some");
        let Some((&bindings, branches)) = nodes.split_first() else {
            return unchecked("invalid-binding-conditional");
        };
        if bindings.kind() != "vec_lit" || (!is_when && !matches!(branches.len(), 1 | 2)) {
            return unchecked("invalid-binding-conditional");
        }
        let nodes = forms(bindings);
        if has_splice(&nodes) {
            return unchecked("reader-conditional");
        }
        let [binder, init] = nodes.as_slice() else {
            return unchecked("invalid-binding-conditional");
        };
        let name = self.binding(*binder);
        let value = self.lower(*init, env, depth);
        let start = env.len();
        env.push(name.unwrap_or(""));
        let mut dest_bindings = Vec::new();
        if name.is_none() {
            let target = var_at(env, start);
            if !self.push_destructure(*binder, target, env, &mut dest_bindings, depth) {
                env.truncate(start + 1);
                dest_bindings.clear();
                let mut fallback_names = Vec::new();
                if self
                    .binding_names(*binder, &mut fallback_names, depth)
                    .is_none()
                {
                    env.truncate(start);
                    return unchecked("unsupported-destructuring");
                }
                for local in fallback_names {
                    dest_bindings.push((synthetic_span(), unchecked("destructured-local")));
                    env.push(local);
                }
            }
        }
        let yes = if is_when {
            self.body(branches, env, depth)
        } else {
            self.lower(branches[0], env, depth)
        };
        // The initializer still occupies a slot in the else branch, but its
        // name is not in scope there.
        env.truncate(start + 1);
        env[start] = "";
        let yes = fold_lets(dest_bindings, yes);
        let no = if is_when {
            Expr::Nil
        } else {
            branches
                .get(1)
                .map_or(Expr::Nil, |n| self.lower(*n, env, depth))
        };
        env.pop();
        let test = Expr::Var {
            index: 0usize.into(),
        };
        let test = if is_some {
            Expr::SomeQ {
                arg: Box::new(test),
            }
        } else {
            test
        };
        Expr::LetE {
            binder: if name.is_some() {
                span(*binder)
            } else {
                synthetic_span()
            },
            value: Box::new(value),
            body: Box::new(Expr::IfE {
                test: Box::new(test),
                yes: Box::new(yes),
                no: Box::new(no),
            }),
        }
    }

    fn loop_form(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let Some((&bindings, body)) = nodes.split_first() else {
            return unchecked("invalid-loop");
        };
        if bindings.kind() != "vec_lit" {
            return unchecked("invalid-loop");
        }
        let entries = forms(bindings);
        if has_splice(&entries) {
            return unchecked("reader-conditional");
        }
        let (pairs, remainder) = entries.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_SEQUENCE {
            return unchecked("invalid-loop");
        }
        let start = env.len();
        let mut init_bindings = Vec::new();
        for &[binder, init] in pairs {
            let lowered_init = self.lower(init, env, depth);
            let before_env = env.len();
            let before_bindings = init_bindings.len();
            if !self.push_destructure(binder, lowered_init, env, &mut init_bindings, depth) {
                env.truncate(before_env);
                init_bindings.truncate(before_bindings);
                let mut fallback_names = Vec::new();
                if self
                    .binding_names(binder, &mut fallback_names, depth)
                    .is_none()
                {
                    env.truncate(start);
                    return unchecked("unsupported-destructuring");
                }
                init_bindings.push((synthetic_span(), self.lower(init, env, depth)));
                env.push("");
                for local in fallback_names {
                    init_bindings.push((synthetic_span(), unchecked("destructured-local")));
                    env.push(local);
                }
            }
        }
        let names: Vec<_> = env[start..]
            .iter()
            .copied()
            .filter(|name| !name.is_empty())
            .collect();
        env.extend(&names);
        let body = self.body(body, env, depth);
        env.truncate(start);
        // Loop locals may change at every recur, so do not use initial types
        // as evidence about the body.
        let body = names.iter().fold(body, |body, _| Expr::LetE {
            binder: synthetic_span(),
            value: Box::new(unchecked("loop-local")),
            body: Box::new(body),
        });
        let body = fold_lets(init_bindings, body);
        Expr::Seq {
            first: Box::new(unchecked("loop")),
            rest: Box::new(body),
        }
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
        let mut lowered_bindings = Vec::new();
        for &[binder, init] in pairs {
            let lowered_init = self.lower(init, env, depth);
            let before_env = env.len();
            let before_bindings = lowered_bindings.len();
            if !self.push_destructure(binder, lowered_init, env, &mut lowered_bindings, depth) {
                env.truncate(before_env);
                lowered_bindings.truncate(before_bindings);
                let mut fallback_names = Vec::new();
                if self
                    .binding_names(binder, &mut fallback_names, depth)
                    .is_none()
                {
                    env.truncate(start);
                    return unchecked("unsupported-destructuring");
                }
                lowered_bindings.push((synthetic_span(), self.lower(init, env, depth)));
                env.push("");
                for local in fallback_names {
                    lowered_bindings.push((synthetic_span(), unchecked("destructured-local")));
                    env.push(local);
                }
            }
        }
        let body = self.body(body, env, depth);
        env.truncate(start);
        fold_lets(lowered_bindings, body)
    }

    fn defn(
        &self,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
        form: Node<'_>,
    ) -> Expr {
        let Some(&name_node) = nodes.first() else {
            return unchecked("unsupported-defn");
        };
        let fn_name = self.binding(name_node);
        let mut tail = nodes.get(1..).unwrap_or_default();
        if tail.first().is_some_and(|node| node.kind() == "str_lit") {
            tail = &tail[1..];
        }
        let mut attr_map = None;
        if tail.first().is_some_and(|node| node.kind() == "map_lit") {
            attr_map = Some(tail[0]);
            tail = &tail[1..];
        }
        let Some((&first, rest)) = tail.split_first() else {
            return unchecked("unsupported-defn");
        };
        if first.kind() == "vec_lit" {
            let contract = self.defn_contract(form, name_node, fn_name, attr_map, None);
            return self.lower_defn_arity(first, rest, contract.as_ref(), env, depth);
        }
        if first.kind() != "list_lit" {
            return unchecked("unsupported-defn");
        }
        let (clauses, trailing_attr) = if tail.last().is_some_and(|node| node.kind() == "map_lit") {
            (&tail[..tail.len() - 1], tail.last().copied())
        } else {
            (tail, None)
        };
        if clauses.is_empty()
            || clauses.len() > MAX_SEQUENCE
            || clauses.iter().any(|node| node.kind() != "list_lit")
        {
            return unchecked("unsupported-defn");
        }
        let contract = self.defn_contract(form, name_node, fn_name, attr_map, trailing_attr);
        let mut lowered = Vec::with_capacity(clauses.len());
        for &clause in clauses {
            let parts = forms(clause);
            let Some((&params, body)) = parts.split_first() else {
                return unchecked("unsupported-defn");
            };
            if params.kind() != "vec_lit" {
                return unchecked("unsupported-defn");
            }
            lowered.push(self.lower_defn_arity(params, body, contract.as_ref(), env, depth));
        }
        let mut iter = lowered.into_iter().rev();
        let last = iter.next().unwrap_or_else(|| unchecked("unsupported-defn"));
        iter.fold(last, |rest, first| Expr::Seq {
            first: Box::new(first),
            rest: Box::new(rest),
        })
    }

    fn lower_defn_arity(
        &self,
        params: Node<'_>,
        body: &[Node<'_>],
        contract: Option<&ContractSpec>,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let param_nodes = forms(params);
        if has_splice(&param_nodes) {
            return unchecked("reader-conditional");
        }
        let mut fixed_params = Vec::new();
        let mut rest_param = None;
        let mut iter = param_nodes.into_iter();
        while let Some(param) = iter.next() {
            if self.text(param) == "&" {
                let Some(rest) = iter.next() else {
                    return unchecked("unsupported-parameters");
                };
                if iter.next().is_some() {
                    return unchecked("unsupported-parameters");
                }
                rest_param = Some(rest);
                break;
            }
            fixed_params.push(param);
        }
        let start = env.len();
        let mut destructured_slots = Vec::new();
        for &param in &fixed_params {
            if let Some(name) = self.binding(param) {
                env.push(name);
            } else {
                let slot = env.len();
                env.push("");
                destructured_slots.push((param, slot));
            }
        }
        let mut bindings = Vec::new();
        for (param, slot) in destructured_slots {
            let before_env = env.len();
            let before_bindings = bindings.len();
            let target = var_at(env, slot);
            if !self.push_destructure(param, target, env, &mut bindings, depth) {
                env.truncate(before_env);
                bindings.truncate(before_bindings);
                let mut fallback_names = Vec::new();
                if self
                    .binding_names(param, &mut fallback_names, depth)
                    .is_none()
                {
                    env.truncate(start);
                    return unchecked("unsupported-parameters");
                }
                for local in fallback_names {
                    bindings.push((synthetic_span(), unchecked("destructured-local")));
                    env.push(local);
                }
            }
        }
        if let Some(rest) = rest_param {
            let mut rest_names = Vec::new();
            if self.binding_names(rest, &mut rest_names, depth).is_none() {
                env.truncate(start);
                return unchecked("unsupported-parameters");
            }
            for local in rest_names {
                bindings.push((synthetic_span(), unchecked("external-input")));
                env.push(local);
            }
        }
        let body_expr = self.body(body, env, depth);
        env.truncate(start);
        let expr = fold_lets(bindings, body_expr);
        if rest_param.is_none()
            && let Some(inputs) = contract.and_then(|c| c.for_arity(fixed_params.len()))
        {
            return Expr::AssumeInputs {
                inputs,
                body: Box::new(expr),
            };
        }
        inspect(expr)
    }

    fn defn_contract(
        &self,
        form: Node<'_>,
        name_node: Node<'_>,
        fn_name: Option<&'a str>,
        attr_map: Option<Node<'_>>,
        trailing_attr: Option<Node<'_>>,
    ) -> Option<ContractSpec> {
        if let Some(spec) = self.comment_contract(form) {
            return Some(spec);
        }
        for map_node in [attr_map, trailing_attr].into_iter().flatten() {
            if let Some(schema) = self.malli_schema_from_map(map_node)
                && let Some(spec) = parse_malli_fn_schema(self.source, schema)
            {
                return Some(spec);
            }
        }
        if let Some(schema) = self.malli_schema_from_meta(name_node)
            && let Some(spec) = parse_malli_fn_schema(self.source, schema)
        {
            return Some(spec);
        }
        if let Some(name) = fn_name
            && let Some(&schema) = self.malli_schemas.get(name)
            && let Some(spec) = parse_malli_fn_schema(self.source, schema)
        {
            return Some(spec);
        }
        None
    }

    fn malli_schema_from_map<'n>(&self, map_node: Node<'n>) -> Option<Node<'n>> {
        if map_node.kind() != "map_lit" || map_node.has_error() {
            return None;
        }
        let entries = forms(map_node);
        let (pairs, rem) = entries.as_chunks::<2>();
        if !rem.is_empty() {
            return None;
        }
        for &[k, v] in pairs {
            if self.text(k) == ":malli/schema" {
                return Some(v);
            }
        }
        None
    }

    fn malli_schema_from_meta<'n>(&self, node: Node<'n>) -> Option<Node<'n>> {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if !matches!(child.kind(), "meta_lit" | "old_meta_lit") {
                continue;
            }
            let value = child
                .child_by_field_name("value")
                .or_else(|| children(child).into_iter().next());
            if let Some(map) = value
                && let Some(schema) = self.malli_schema_from_map(map)
            {
                return Some(schema);
            }
        }
        None
    }

    fn comment_contract(&self, form: Node<'_>) -> Option<ContractSpec> {
        let comment = form.prev_named_sibling()?;
        let start = comment.start_position();
        if comment.kind() != "comment"
            || start.row + 1 != form.start_position().row
            || !self.source[comment.start_byte() - start.column..comment.start_byte()]
                .trim()
                .is_empty()
        {
            return None;
        }
        let data = self.text(comment).strip_prefix("; cljsound-input ")?.trim();
        if data.len() > 4096 {
            return None;
        }
        let mut parser = clojure_parser().ok()?;
        let parsed = ParsedSource::parse(&mut parser, data)?;
        if parsed.root().has_error() {
            return None;
        }
        let [schema] = children(parsed.root()).try_into().ok()?;
        parse_malli_fn_schema(data, schema)
    }
}

fn var_at(env: &[&str], env_idx: usize) -> Expr {
    Expr::Var {
        index: (env.len() - 1 - env_idx).into(),
    }
}

fn fold_lets(bindings: Vec<(Span, Expr)>, body: Expr) -> Expr {
    bindings
        .into_iter()
        .rev()
        .fold(body, |body, (binder, value)| Expr::LetE {
            binder,
            value: Box::new(value),
            body: Box::new(body),
        })
}

fn schema_vector(n: Node<'_>) -> Option<Vec<Node<'_>>> {
    (n.kind() == "vec_lit").then(|| forms(n))
}

fn parse_malli_fn_schema(text: &str, schema: Node<'_>) -> Option<ContractSpec> {
    let nodes = schema_vector(schema)?;
    let (&head, rest) = nodes.split_first()?;
    let mut spec = ContractSpec::default();
    match &text[head.byte_range()] {
        ":=>" => {
            let (arity, inputs) = parse_malli_arrow(text, rest)?;
            spec.arities.insert(arity, inputs);
            Some(spec)
        }
        ":function" => {
            let items = if rest.first().is_some_and(|n| n.kind() == "map_lit") {
                &rest[1..]
            } else {
                rest
            };
            for &clause in items {
                if let Some(clause_nodes) = schema_vector(clause)
                    && let Some((&c_head, c_rest)) = clause_nodes.split_first()
                    && &text[c_head.byte_range()] == ":=>"
                    && let Some((arity, inputs)) = parse_malli_arrow(text, c_rest)
                {
                    spec.arities.insert(arity, inputs);
                }
            }
            (!spec.arities.is_empty()).then_some(spec)
        }
        _ => None,
    }
}

fn parse_malli_arrow(text: &str, rest: &[Node<'_>]) -> Option<(usize, Vec<Option<Ty>>)> {
    let rest = if rest.first().is_some_and(|n| n.kind() == "map_lit") {
        &rest[1..]
    } else {
        rest
    };
    let [args, _output] = rest else {
        return None;
    };
    let args = schema_vector(*args)?;
    let (&cat, rest_args) = args.split_first()?;
    if &text[cat.byte_range()] != ":cat" {
        return None;
    }
    let schemas = if rest_args.first().is_some_and(|n| n.kind() == "map_lit") {
        &rest_args[1..]
    } else {
        rest_args
    };
    if schemas.len() > MAX_SEQUENCE {
        return None;
    }
    for &s in schemas {
        if let Some(v) = schema_vector(s)
            && let Some(h) = v.first()
            && matches!(
                &text[h.byte_range()],
                ":*" | ":+" | ":?" | ":alt" | ":repeat" | ":cat" | ":catn" | ":altn"
            )
        {
            return None;
        }
    }
    let inputs: Vec<Option<Ty>> = schemas
        .iter()
        .rev()
        .map(|n| schema_type(text, *n, 0))
        .collect();
    Some((schemas.len(), inputs))
}

fn join_ty(left: Ty, right: Ty) -> Ty {
    if matches!(left, Ty::Never) {
        right
    } else if matches!(right, Ty::Never) {
        left
    } else {
        Ty::Union {
            left: Box::new(left),
            right: Box::new(right),
        }
    }
}

fn schema_type(text: &str, n: Node<'_>, depth: usize) -> Option<Ty> {
    if depth >= 8 {
        return None;
    }
    match &text[n.byte_range()] {
        ":int" | "int?" | ":pos-int" | ":nat-int" | ":neg-int" => return Some(Ty::Int64),
        ":boolean" | "boolean?" => return Some(Ty::Bool),
        ":string" | "string?" => return Some(Ty::Str),
        ":keyword" | "keyword?" => return Some(Ty::Kw),
        ":nil" | "nil?" => return Some(Ty::Nil),
        ":any" | "any?" => return None,
        _ => {}
    }
    let nodes = schema_vector(n)?;
    let (&head, rest) = nodes.split_first()?;
    let (opts, body) = if rest.first().is_some_and(|n| n.kind() == "map_lit") {
        (Some(rest[0]), &rest[1..])
    } else {
        (None, rest)
    };
    match &text[head.byte_range()] {
        ":maybe" => {
            let [inner] = body else { return None };
            Some(join_ty(schema_type(text, *inner, depth + 1)?, Ty::Nil))
        }
        ":or" => {
            if body.is_empty() || body.len() > 8 {
                return None;
            }
            let mut iter = body.iter().map(|&item| schema_type(text, item, depth + 1));
            let first = iter.next()??;
            iter.try_fold(first, |acc, next| Some(join_ty(acc, next?)))
        }
        ":enum" => {
            if body.is_empty() || body.len() > 16 {
                return None;
            }
            let mut types = Vec::with_capacity(body.len());
            for &item in body {
                let raw = &text[item.byte_range()];
                let ty = match item.kind() {
                    "nil_lit" => Ty::Nil,
                    "bool_lit" => Ty::Bool,
                    "num_lit" => {
                        integer(raw)?;
                        Ty::Int64
                    }
                    "str_lit" => {
                        clojure_string(raw)?;
                        Ty::Str
                    }
                    "kwd_lit" => {
                        let key = raw.strip_prefix(':')?;
                        if key.is_empty() || key.starts_with(':') {
                            return None;
                        }
                        Ty::KwLit { name: key.into() }
                    }
                    _ => return None,
                };
                types.push(ty);
            }
            let mut iter = types.into_iter();
            let first = iter.next()?;
            Some(iter.fold(first, join_ty))
        }
        ":vector" => {
            let [inner] = body else { return None };
            Some(Ty::Vector {
                elem: Box::new(schema_type(text, *inner, depth + 1)?),
            })
        }
        ":sequential" => {
            let [inner] = body else { return None };
            let elem = schema_type(text, *inner, depth + 1)?;
            Some(join_ty(
                Ty::Vector {
                    elem: Box::new(elem.clone()),
                },
                Ty::Seq {
                    elem: Box::new(elem),
                },
            ))
        }
        ":map" => {
            if body.len() > 16 {
                return None;
            }
            let mut closed = false;
            if let Some(opts_node) = opts {
                let entries = forms(opts_node);
                let (pairs, rem) = entries.as_chunks::<2>();
                if !rem.is_empty() {
                    return None;
                }
                for &[k, v] in pairs {
                    if &text[k.byte_range()] == ":closed" && &text[v.byte_range()] == "true" {
                        closed = true;
                    }
                }
            }
            let mut keys = HashSet::new();
            let mut required: Vec<(String, Ty)> = Vec::new();
            let mut optional: Vec<(String, Ty)> = Vec::new();
            for &entry in body {
                let entry_nodes = schema_vector(entry)?;
                let (key_node, is_optional, value_node) = match entry_nodes.as_slice() {
                    [k, v] => (*k, false, *v),
                    [k, props, v] if props.kind() == "map_lit" => {
                        let prop_entries = forms(*props);
                        let (pairs, rem) = prop_entries.as_chunks::<2>();
                        if !rem.is_empty() {
                            return None;
                        }
                        let is_opt = pairs.iter().any(|&[pk, pv]| {
                            &text[pk.byte_range()] == ":optional"
                                && &text[pv.byte_range()] == "true"
                        });
                        (*k, is_opt, *v)
                    }
                    _ => return None,
                };
                if key_node.kind() != "kwd_lit" {
                    if closed {
                        return None;
                    }
                    continue;
                }
                let raw = &text[key_node.byte_range()];
                let key = raw.strip_prefix(':')?;
                if key.is_empty() || key.starts_with(':') || !keys.insert(key) {
                    return None;
                }
                match schema_type(text, value_node, depth + 1) {
                    Some(val_ty) => {
                        if is_optional {
                            optional.push((key.into(), val_ty));
                        } else {
                            required.push((key.into(), val_ty));
                        }
                    }
                    None => {
                        // An unknown field value means absent keys cannot be proven.
                        closed = false;
                    }
                }
            }
            if optional.len() > 3 {
                closed = false;
                optional.truncate(3);
            }
            let base = if closed { Ty::HmapNil } else { Ty::HmapOpen };
            let req_map = required
                .into_iter()
                .rev()
                .fold(base, |rest, (k, v)| Ty::HmapCons {
                    key: k,
                    value: Box::new(v),
                    rest: Box::new(rest),
                });
            let full = optional.into_iter().rev().fold(req_map, |acc, (k, v)| {
                let with_key = prepend_hmap_field(acc.clone(), &k, &v);
                join_ty(with_key, acc)
            });
            Some(full)
        }
        _ => None,
    }
}

fn prepend_hmap_field(ty: Ty, key: &str, value: &Ty) -> Ty {
    match ty {
        Ty::Union { left, right } => Ty::Union {
            left: Box::new(prepend_hmap_field(*left, key, value)),
            right: Box::new(prepend_hmap_field(*right, key, value)),
        },
        other => Ty::HmapCons {
            key: key.into(),
            value: Box::new(value.clone()),
            rest: Box::new(other),
        },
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

fn synthetic_span() -> Span {
    Span { start: 0, stop: 0 }
}

fn with_source_context(expr: Expr, contextual: bool) -> Expr {
    if contextual {
        expr
    } else {
        Expr::At {
            span: synthetic_span(),
            expr: Box::new(expr),
        }
    }
}

fn unchecked(reason: &str) -> Expr {
    Expr::Unchecked {
        reason: reason.into(),
    }
}

fn number(op: NumericOp, left: Expr, right: Expr) -> Expr {
    Expr::Numeric {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn conj(coll: Expr, item: Expr) -> Expr {
    Expr::Conj {
        coll: Box::new(coll),
        item: Box::new(item),
    }
}

fn assoc(map: Expr, key: Expr, value: Expr) -> Expr {
    Expr::Assoc {
        map: Box::new(map),
        key: Box::new(key),
        value: Box::new(value),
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
