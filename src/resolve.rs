use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::checker::generated::{
    CljsoundCollectionOp as CollectionOp, CljsoundCoreExpr as Expr, CljsoundNumericOp as NumericOp,
    CljsoundSpan as Span, CljsoundTy as Ty, context_arg,
};
use crate::parse::{ParsedSource, clojure_parser};

const MAX_DEPTH: usize = 48;
const MAX_SEQUENCE: usize = 48;
const CORE: &[&str] = &[
    "let", "when-let", "if-let", "if-some", "loop", "cond", "inc", "get", "some?", "defn", "defn-",
    "first", "rest", "next", "count", "assoc", "conj", "+", "-", "*", "<", "<=", ">", ">=", "==",
];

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
            ("when-let" | "if-let" | "if-some", _, _) => {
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

    fn binding_conditional(
        &self,
        op: &str,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let Some((&bindings, branches)) = nodes.split_first() else {
            return unchecked("invalid-binding-conditional");
        };
        if bindings.kind() != "vec_lit" || (op != "when-let" && !matches!(branches.len(), 1 | 2)) {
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
        let mut bindings = Vec::new();
        if name.is_none() && self.binding_names(*binder, &mut bindings, depth).is_none() {
            return unchecked("unsupported-destructuring");
        }
        let value = self.lower(*init, env, depth);
        let start = env.len();
        env.push(name.unwrap_or(""));
        env.extend(&bindings);
        let yes = if op == "when-let" {
            self.body(branches, env, depth)
        } else {
            self.lower(branches[0], env, depth)
        };
        // The initializer still occupies a slot in the else branch, but its
        // name is not in scope there.
        env.truncate(start + 1);
        env[start] = "";
        let yes = bindings.iter().fold(yes, |body, _| Expr::LetE {
            binder: synthetic_span(),
            value: Box::new(unchecked("destructured-local")),
            body: Box::new(body),
        });
        let no = if op == "when-let" {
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
        let test = if op == "if-some" {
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
        let mut initializers = Vec::new();
        for &[binder, init] in pairs {
            let Some(name) = self.binding(binder) else {
                env.truncate(start);
                return unchecked("unsupported-destructuring");
            };
            initializers.push(self.lower(init, env, depth));
            env.push(name);
        }
        let names = env[start..].to_vec();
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
        let body = pairs.iter().rev().zip(initializers.into_iter().rev()).fold(
            body,
            |body, (&[binder, _], init)| Expr::LetE {
                binder: span(binder),
                value: Box::new(init),
                body: Box::new(body),
            },
        );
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

    fn defn(
        &self,
        nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
        form: Node<'_>,
    ) -> Expr {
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
        let mut names = Vec::new();
        if self.binding_names(params, &mut names, depth).is_none() {
            return unchecked("unsupported-parameters");
        }
        let start = env.len();
        env.extend(names);
        let expr = self.body(body, env, depth);
        env.truncate(start);
        if let Some(inputs) = self.contract(form, params) {
            return Expr::AssumeInputs {
                inputs,
                body: Box::new(expr),
            };
        }
        inspect(expr)
    }

    fn contract(&self, form: Node<'_>, params: Node<'_>) -> Option<Vec<Ty>> {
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
        let mut names = HashSet::new();
        let params = forms(params);
        for param in &params {
            if !names.insert(self.binding(*param)?) {
                return None;
            }
        }
        let mut parser = clojure_parser().ok()?;
        let parsed = ParsedSource::parse(&mut parser, data)?;
        if parsed.root().has_error() {
            return None;
        }
        let [schema] = children(parsed.root()).try_into().ok()?;
        let [function, args, output] = schema_vector(schema)?.try_into().ok()?;
        let args = schema_vector(args)?;
        let (cat, schemas) = args.split_first()?;
        if &data[function.byte_range()] != ":=>"
            || &data[cat.byte_range()] != ":cat"
            || &data[output.byte_range()] != ":any"
            || schemas.len() != params.len()
            || schemas.is_empty()
        {
            return None;
        }
        schemas
            .iter()
            .rev()
            .map(|n| schema_type(data, *n, 0))
            .collect()
    }
}

fn schema_vector(n: Node<'_>) -> Option<Vec<Node<'_>>> {
    (n.kind() == "vec_lit").then(|| children(n))
}

fn schema_type(text: &str, n: Node<'_>, depth: usize) -> Option<Ty> {
    if depth >= 8 {
        return None;
    }
    match &text[n.byte_range()] {
        ":int" => return Some(Ty::Int64),
        ":boolean" => return Some(Ty::Bool),
        ":string" => return Some(Ty::Str),
        ":keyword" => return Some(Ty::Kw),
        _ => {}
    }
    let nodes = schema_vector(n)?;
    let [head, opts, fields @ ..] = nodes.as_slice() else {
        return None;
    };
    if &text[head.byte_range()] != ":map" || opts.kind() != "map_lit" || fields.len() > 16 {
        return None;
    }
    let [closed, value] = children(*opts).try_into().ok()?;
    if &text[closed.byte_range()] != ":closed" || &text[value.byte_range()] != "true" {
        return None;
    }
    let mut keys = HashSet::new();
    fields.iter().rev().try_fold(Ty::HmapNil, |rest, entry| {
        let [key, value] = schema_vector(*entry)?.try_into().ok()?;
        if key.kind() != "kwd_lit" {
            return None;
        }
        let raw = &text[key.byte_range()];
        let key = raw.strip_prefix(':')?;
        if key.is_empty() || key.starts_with(':') || !keys.insert(key) {
            return None;
        }
        Some(Ty::HmapCons {
            key: key.into(),
            value: Box::new(schema_type(text, value, depth + 1)?),
            rest: Box::new(rest),
        })
    })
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
