use super::*;

pub(super) const CLANTIC_NS: &str = "conao3.clantic";

pub(super) struct ClanticValue<'n> {
    call: Node<'n>,
    raw: Node<'n>,
    ret: Ty,
    lookups: Vec<Lookup<'n>>,
}

struct Lookup<'n> {
    node: Node<'n>,
    key: Node<'n>,
    fallback: Option<Node<'n>>,
}

impl<'a> Resolver<'a, '_> {
    pub(super) fn scan_clantic_defs(&mut self, top_level: &[Node<'a>]) {
        self.clantic_namespace_stable = self.source.contains(CLANTIC_NS)
            || self.aliases.values().any(|target| target == CLANTIC_NS);
        if !self.clantic_namespace_stable {
            return;
        }
        let first_form = top_level
            .iter()
            .copied()
            .find(|node| node.kind() != "dis_expr");
        let mut var_mutation = false;
        let mut pending: Vec<_> = top_level.iter().map(|&node| (node, true)).collect();
        while let Some((node, top_level)) = pending.pop() {
            if matches!(
                node.kind(),
                "quoting_lit" | "syn_quoting_lit" | "var_quoting_lit" | "dis_expr"
            ) {
                continue;
            }
            let parts = forms(node);
            if node.kind() == "list_lit"
                && let Some(head) = parts.first().and_then(|&n| self.symbol(n))
            {
                match head {
                    "ns" | "clojure.core/ns" => {
                        if Some(node) != first_form
                            || node.has_error()
                            || has_reader_conditional(&parts)
                        {
                            self.clantic_namespace_stable = false;
                        }
                        continue;
                    }
                    "in-ns"
                    | "clojure.core/in-ns"
                    | "alias"
                    | "clojure.core/alias"
                    | "ns-unalias"
                    | "clojure.core/ns-unalias"
                    | "require"
                    | "clojure.core/require" => {
                        self.clantic_namespace_stable = false;
                    }
                    "set!"
                    | "alter-var-root"
                    | "clojure.core/alter-var-root"
                    | "intern"
                    | "clojure.core/intern"
                    | "ns-unmap"
                    | "clojure.core/ns-unmap" => {
                        var_mutation = true;
                    }
                    "def"
                    | "defonce"
                    | "defn"
                    | "defn-"
                    | "defmacro"
                    | "defmulti"
                    | "clojure.core/def"
                    | "clojure.core/defonce"
                    | "clojure.core/defn"
                    | "clojure.core/defn-"
                    | "clojure.core/defmacro"
                    | "clojure.core/defmulti" => {
                        if let Some(&name) = parts.get(1)
                            && let Some(name_symbol) = self.binding(name)
                        {
                            if !top_level && CORE.contains(&name_symbol) {
                                self.clantic_namespace_stable = false;
                            }
                            let literal = match parts.as_slice() {
                                [_, _, schema]
                                    if matches!(head, "def" | "clojure.core/def")
                                        && top_level
                                        && self.text(name) == name_symbol
                                        && !node.has_error()
                                        && matches!(schema.kind(), "map_lit" | "list_lit") =>
                                {
                                    Some(*schema)
                                }
                                [_, _, doc, schema]
                                    if matches!(head, "def" | "clojure.core/def")
                                        && top_level
                                        && self.text(name) == name_symbol
                                        && !node.has_error()
                                        && doc.kind() == "str_lit"
                                        && clojure_string(self.text(*doc)).is_some()
                                        && matches!(schema.kind(), "map_lit" | "list_lit") =>
                                {
                                    Some(*schema)
                                }
                                _ => None,
                            };
                            self.clantic_defs
                                .entry(name_symbol)
                                .and_modify(|value| *value = None)
                                .or_insert(literal);
                        }
                    }
                    _ => {}
                }
            }
            pending.extend(parts.into_iter().map(|child| (child, false)));
        }
        if var_mutation {
            self.clantic_defs.clear();
        }
    }

    pub(super) fn clantic_call<'n>(
        &self,
        node: Node<'n>,
        env: &[&'a str],
    ) -> Option<(Node<'n>, Ty)> {
        if !self.clantic_namespace_stable || node.kind() != "list_lit" || node.has_error() {
            return None;
        }
        let parts = forms(node);
        if has_conditional_child(&parts) {
            return None;
        }
        let mut budget = SchemaBudget { nodes: 48 };
        let (binding, raw, decoder) = match parts.as_slice() {
            [head, schema, raw, opts @ ..]
                if self.clantic_function(*head, env)? == "validate" && self.coercion_opts(opts) =>
            {
                let ret = self.clantic_schema(*schema, node.start_byte(), env, &mut budget)?;
                return Some((*raw, ret));
            }
            [head, decoder, raw] if self.clantic_function(*head, env)? == "decode-result" => {
                (*decoder, *raw, true)
            }
            [validator, raw] => (*validator, *raw, false),
            _ => return None,
        };
        let init = self.clantic_def(binding, node.start_byte(), env)?;
        if init.kind() != "list_lit" || !plain(init) {
            return None;
        }
        let parts = forms(init);
        let [compile, schema, opts @ ..] = parts.as_slice() else {
            return None;
        };
        let expected = if decoder {
            "compile-decoder"
        } else {
            "compile-validator"
        };
        if self.clantic_function(*compile, &[])? != expected || !self.coercion_opts(opts) {
            return None;
        }
        let ty = self.clantic_schema(*schema, init.start_byte(), &[], &mut budget)?;
        Some((raw, if decoder { decode_result(ty) } else { ty }))
    }

    fn coercion_opts(&self, opts: &[Node<'_>]) -> bool {
        match opts {
            [] => true,
            [opts] if opts.kind() == "map_lit" && plain(*opts) => {
                matches!(forms(*opts).as_slice(), [key, value]
                    if self.text(*key) == ":coercion" && matches!(self.text(*value), ":strict" | ":lax"))
            }
            _ => false,
        }
    }

    fn clantic_function(&self, head: Node<'_>, env: &[&'a str]) -> Option<&'a str> {
        let name = self.symbol(head)?;
        let (ns, function) = name.split_once('/')?;
        (!env.contains(&name)
            && !self.clantic_ambiguous_aliases.contains(ns)
            && self.aliases.get(ns).map_or(ns, String::as_str) == CLANTIC_NS
            && self.declared_ns.as_deref() != Some(CLANTIC_NS))
        .then_some(function)
    }

    fn clantic_def(&self, name: Node<'_>, before: usize, env: &[&'a str]) -> Option<Node<'a>> {
        let name = self.binding(name)?;
        let value = self.clantic_defs.get(name).copied().flatten()?;
        (!env.contains(&name) && value.end_byte() <= before).then_some(value)
    }

    fn clantic_schema(
        &self,
        schema: Node<'_>,
        before: usize,
        env: &[&'a str],
        budget: &mut SchemaBudget,
    ) -> Option<Ty> {
        if schema.kind() == "map_lit" {
            return self.clantic_type(schema, budget, 0);
        }
        let literal = self.clantic_def(schema, before, env)?;
        (literal.kind() == "map_lit").then_some(())?;
        self.clantic_type(literal, budget, 0)
    }

    pub(super) fn clantic_assumption(
        &self,
        node: Node<'_>,
        raw: Node<'_>,
        ret: Ty,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> CallAssumption {
        CallAssumption {
            clantic: true,
            call_span: span(node),
            args: self.lower(raw, env, depth + 1),
            ret,
        }
    }

    pub(super) fn clantic_value<'n>(
        &self,
        mut node: Node<'n>,
        env: &[&'a str],
        depth: usize,
    ) -> Option<ClanticValue<'n>> {
        if !self.clantic_namespace_stable {
            return None;
        }
        let mut lookups = Vec::new();
        for _ in depth..MAX_DEPTH {
            if let Some((raw, ret)) = self.clantic_call(node, env) {
                return Some(ClanticValue {
                    call: node,
                    raw,
                    ret,
                    lookups,
                });
            }
            if node.kind() != "list_lit" || node.has_error() {
                return None;
            }
            let parts = forms(node);
            if has_conditional_child(&parts) {
                return None;
            }
            let (&head, args) = parts.split_first()?;
            let (map, key, fallback) = if self.keyword(head).is_some() {
                let ([map] | [map, _]) = args else {
                    return None;
                };
                (*map, head, args.get(1).copied())
            } else {
                let name = self.symbol(head)?;
                let core_get = name == "clojure.core/get"
                    || (name == "get"
                        && !self.all_excluded
                        && !self.excluded.contains(name)
                        && !env.contains(&name));
                if !core_get || self.lookup_contract(name, env).is_some() {
                    return None;
                }
                let ([map, key] | [map, key, _]) = args else {
                    return None;
                };
                (*map, *key, args.get(2).copied())
            };
            lookups.push(Lookup {
                node,
                key,
                fallback,
            });
            node = map;
        }
        None
    }

    pub(super) fn bind_clantic_value(
        &self,
        value: ClanticValue<'_>,
        frames: &mut Vec<BindingFrame>,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> usize {
        let mut slot = env.len();
        frames.push(BindingFrame::AssumeCall(self.clantic_assumption(
            value.call,
            value.raw,
            value.ret,
            env,
            depth + value.lookups.len(),
        )));
        env.push("");
        // Each lookup evaluates its receiver before its key and optional fallback.
        for (step, lookup) in value.lookups.into_iter().enumerate().rev() {
            let key = self.lower(lookup.key, env, depth + step + 1);
            let fallback = lookup
                .fallback
                .map_or(Expr::Nil, |n| self.lower(n, env, depth + step + 1));
            let expr = Expr::At {
                span: span(lookup.node),
                expr: Box::new(Expr::Get {
                    map: Box::new(var_at(env, slot)),
                    key: Box::new(key),
                    fallback: Box::new(fallback),
                }),
            };
            slot = env.len();
            frames.push(BindingFrame::Let {
                binder: synthetic_span(),
                value: expr,
            });
            env.push("");
        }
        slot
    }

    fn clantic_type(&self, node: Node<'_>, budget: &mut SchemaBudget, depth: usize) -> Option<Ty> {
        if depth >= 8 || !plain(node) {
            return None;
        }
        budget.nodes = budget.nodes.checked_sub(1)?;
        if let Some(ty) = match self.text(node) {
            ":int" => Some(Ty::Int64),
            ":boolean" => Some(Ty::Bool),
            ":string" => Some(Ty::Str),
            ":keyword" => Some(Ty::Kw),
            ":nil" | "nil" => Some(Ty::Nil),
            _ => None,
        } {
            return Some(ty);
        }
        match node.kind() {
            "map_lit" => self.clantic_map(node, budget, depth + 1),
            "vec_lit" => {
                let parts = forms(node);
                let elem = match parts.as_slice() {
                    [elem] => *elem,
                    [tag, elem] if self.text(*tag) == ":vector" => *elem,
                    [tag, inner] if self.text(*tag) == ":nullable" => {
                        return Some(join_ty(
                            self.clantic_type(*inner, budget, depth + 1)?,
                            Ty::Nil,
                        ));
                    }
                    [tag, first, rest @ ..] if self.text(*tag) == ":or" && rest.len() < 8 => {
                        let ty = self.clantic_type(*first, budget, depth + 1)?;
                        return rest.iter().try_fold(ty, |acc, &branch| {
                            Some(join_ty(acc, self.clantic_type(branch, budget, depth + 1)?))
                        });
                    }
                    [tag, ..] if matches!(self.text(*tag), ":map" | ":enum") => {
                        // Malli forms share the schema budget with Clantic shorthand.
                        budget.nodes = budget.nodes.checked_sub(node.descendant_count() - 1)?;
                        return schema_type(self.source, node, depth);
                    }
                    _ => return None,
                };
                Some(Ty::Vector {
                    elem: Box::new(self.clantic_type(elem, budget, depth + 1)?),
                })
            }
            _ => None,
        }
    }

    fn clantic_map(&self, node: Node<'_>, budget: &mut SchemaBudget, depth: usize) -> Option<Ty> {
        let entries = forms(node);
        let (pairs, rest) = entries.as_chunks::<2>();
        if !rest.is_empty() || pairs.len() > 16 {
            return None;
        }
        let mut keys = HashSet::new();
        let mut map = Ty::HmapNil;
        for &[key, schema] in pairs.iter().rev() {
            let key = self.keyword(key)?;
            if key == "malli.core/default" || !keys.insert(key) || !plain(schema) {
                return None;
            }
            let mut optional = false;
            let mut default_nil = false;
            let field = if schema.kind() == "vec_lit" {
                match forms(schema).as_slice() {
                    [tag, field] if self.text(*tag) == ":optional" => {
                        optional = true;
                        *field
                    }
                    [tag, field, value] if self.text(*tag) == ":default" => {
                        if !self.clantic_scalar(*value) {
                            return None;
                        }
                        default_nil = value.kind() == "nil_lit";
                        *field
                    }
                    _ => schema,
                }
            } else {
                schema
            };
            let mut ty = self.clantic_type(field, budget, depth)?;
            if default_nil && !accepts_nil(&ty) {
                return None;
            }
            if optional {
                ty = join_ty(ty, Ty::Nil);
            }
            map = hmap_field(key, optional, ty, map);
        }
        Some(map)
    }

    fn clantic_scalar(&self, node: Node<'_>) -> bool {
        plain(node)
            && match node.kind() {
                "nil_lit" | "bool_lit" => true,
                "num_lit" => integer(self.text(node)).is_some(),
                "str_lit" => clojure_string(self.text(node)).is_some(),
                "kwd_lit" => self.keyword(node).is_some(),
                _ => false,
            }
    }
}

struct SchemaBudget {
    nodes: usize,
}

fn accepts_nil(ty: &Ty) -> bool {
    match ty {
        Ty::Nil => true,
        Ty::Union { left, right } => accepts_nil(left) || accepts_nil(right),
        _ => false,
    }
}

fn decode_result(ok: Ty) -> Ty {
    // Supported schema paths contain explicit map keywords and vector indices.
    let path = Ty::Vector {
        elem: Box::new(join_ty(Ty::Kw, Ty::Int64)),
    };
    let issue = hmap_field(
        "path",
        false,
        path,
        hmap_field("code", false, Ty::Kw, Ty::HmapNil),
    );
    let errors = Ty::Vector {
        elem: Box::new(issue),
    };
    join_ty(
        hmap_field("ok", false, ok, Ty::HmapNil),
        hmap_field("error", false, errors, Ty::HmapNil),
    )
}

fn plain(node: Node<'_>) -> bool {
    !node.has_error()
        && node.child_by_field_name("meta").is_none()
        && node.child_by_field_name("old_meta").is_none()
}

#[cfg(test)]
mod tests {
    use crate::document::{Document, Mode};

    #[test]
    fn validators_coerce_defaults_and_preserve_nullable_fields() {
        let source = r#"(ns app (:require [conao3.clantic :as c]))
(def schema {:n [:default :int "0"] :rank [:nullable :int] :opt [:default [:nullable :int] nil]})
(def invalid-default {:n [:default :int nil]})
(def validate-row (c/compile-validator schema {:coercion :lax}))
(defn direct [raw] (inc (:n (c/validate schema raw))))
(defn compiled [raw] (inc (:n (validate-row raw))))
(defn missing [raw] (inc (:unknown (validate-row raw))))
(defn nullable [raw] (inc (:rank (c/validate schema raw))))
(defn nullable-default [raw] (inc (:opt (c/validate schema raw))))
(defn unmodeled-nil-default [raw] (inc (:unknown (c/validate invalid-default raw))))
(defn shadowed [raw validate-row] (inc (:unknown (validate-row raw))))
"#;
        let document = Document::check(source.into(), 1).unwrap();
        let diagnostics = document.diagnostics(Mode::Parallel);
        let actual: Vec<_> = diagnostics
            .iter()
            .map(|d| (d.range.start.line, d.code))
            .collect();
        assert_eq!(
            actual,
            [
                (6, "definite-type-error"),
                (7, "possible-type-error"),
                (8, "possible-type-error"),
            ]
        );
    }
}
