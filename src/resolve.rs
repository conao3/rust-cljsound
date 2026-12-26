use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::checker::generated::{
    CljsoundCollectionOp as CollectionOp, CljsoundCoreExpr as Expr, CljsoundNumericOp as NumericOp,
    CljsoundPredicate as Predicate, CljsoundSpan as Span, CljsoundTy as Ty, context_arg,
};
use crate::parse::{ParsedSource, clojure_parser};

mod clantic;

const MAX_DEPTH: usize = 48;
const MAX_SEQUENCE: usize = 48;
const MAX_DESTRUCTURED_BINDINGS: usize = 128;
const UNARY: &[&str] = &[
    "inc",
    "first",
    "rest",
    "next",
    "count",
    "not",
    "some?",
    "nil?",
    "dec",
    "zero?",
    "pos?",
    "neg?",
    "identity",
    "second",
    "ffirst",
    "nfirst",
    "fnext",
    "nnext",
    "last",
    "seq",
    "vec",
    "empty?",
    "boolean?",
    "integer?",
    "int?",
    "number?",
    "string?",
    "keyword?",
    "vector?",
    "map?",
    "seq?",
    "coll?",
    "sequential?",
    "true?",
    "false?",
    "boolean",
];
// These functions evaluate arguments eagerly. Their result remains opaque.
const EAGER: &[&str] = &[
    "map",
    "filter",
    "remove",
    "keep",
    "concat",
    "=",
    "not=",
    "identical?",
    "str",
    "some",
    "every?",
    "apply",
    "partial",
    "comp",
    "complement",
    "constantly",
    "swap!",
    "update",
    "update-in",
    "assoc-in",
    "get-in",
    "dissoc",
    "merge",
    "keys",
    "vals",
    "select-keys",
    "set",
    "hash-set",
    "disj",
    "sort",
    "sort-by",
    "group-by",
    "mapcat",
    "keep-indexed",
    "map-indexed",
    "distinct",
    "take",
    "drop",
    "reverse",
    "min",
    "max",
    "nth",
];
const CORE: &[&str] = &[
    "vector",
    "list",
    "hash-map",
    "contains?",
    "mapv",
    "reduce",
    "into",
    "fn",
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
    "case",
    "->",
    "->>",
    "some->",
    "some->>",
    "cond->",
    "cond->>",
    "defmethod",
    "get",
    "defn",
    "defn-",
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceContracts {
    namespaces: HashMap<String, HashMap<String, Option<ContractSpec>>>,
}

impl WorkspaceContracts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.namespaces.is_empty()
    }

    pub fn merge_namespace(&mut self, ns: String, contracts: HashMap<String, ContractSpec>) {
        if contracts.is_empty() {
            return;
        }
        let slot = self.namespaces.entry(ns).or_default();
        for (var, spec) in contracts {
            match slot.get_mut(&var) {
                None => {
                    slot.insert(var, Some(spec));
                }
                Some(Some(existing)) if *existing == spec => {}
                Some(entry) => {
                    *entry = None;
                }
            }
        }
    }

    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = &'a (String, HashMap<String, ContractSpec>)>,
    ) -> Self {
        let mut workspace = Self::new();
        for (ns, contracts) in entries {
            workspace.merge_namespace(ns.clone(), contracts.clone());
        }
        workspace
    }

    pub fn lookup(&self, ns: &str, var: &str) -> Option<&ContractSpec> {
        self.namespaces.get(ns)?.get(var)?.as_ref()
    }
}

pub fn extract_namespace_contracts(
    parsed: &ParsedSource<'_>,
) -> Option<(String, HashMap<String, ContractSpec>)> {
    let empty = WorkspaceContracts::default();
    let top_level = children(parsed.root());
    let mut resolver = Resolver::new(parsed.source(), &empty);
    for &form in &top_level {
        resolver.scan_malli_ns(form);
    }
    let ns = resolver.declared_ns.clone()?;
    resolver.scan_contracts(&top_level);
    (!resolver.exported_contracts.is_empty()).then_some((ns, resolver.exported_contracts))
}

pub fn resolve(parsed: &ParsedSource<'_>) -> Vec<Expr> {
    resolve_with_contracts(parsed, &WorkspaceContracts::default())
}

pub fn resolve_with_contracts(
    parsed: &ParsedSource<'_>,
    workspace: &WorkspaceContracts,
) -> Vec<Expr> {
    let top_level = children(parsed.root());
    let mut resolver = Resolver::new(parsed.source(), workspace);
    for &form in &top_level {
        resolver.scan_malli_ns(form);
    }
    resolver.scan_contracts(&top_level);
    resolver.scan_clantic_defs(&top_level);
    top_level
        .into_iter()
        .map(|form| {
            resolver.namespace(&[form]);
            resolver.lower(form, &mut Vec::new(), 0)
        })
        .collect()
}

struct Resolver<'a, 'w> {
    source: &'a str,
    workspace: &'w WorkspaceContracts,
    declared_ns: Option<String>,
    ns_unstable: bool,
    excluded: HashSet<&'a str>,
    local_defs: HashSet<&'a str>,
    all_excluded: bool,
    aliases: HashMap<&'a str, String>,
    referred: HashMap<&'a str, (String, String)>,
    referred_all: Vec<String>,
    malli_refer_arrow: bool,
    malli_schemas: HashMap<&'a str, Option<Node<'a>>>,
    clantic_defs: HashMap<&'a str, Option<Node<'a>>>,
    clantic_ambiguous_aliases: HashSet<&'a str>,
    clantic_namespace_stable: bool,
    def_counts: HashMap<&'a str, usize>,
    arrow_declared: HashSet<&'a str>,
    fn_contracts: HashMap<&'a str, ContractSpec>,
    exported_contracts: HashMap<String, ContractSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ArityContract {
    inputs_rev: Vec<Option<Ty>>,
    params: Vec<Option<Ty>>,
    ret: Option<Ty>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContractSpec {
    arities: HashMap<usize, ArityContract>,
}

impl ContractSpec {
    fn for_arity(&self, arity: usize) -> Option<Vec<Option<Ty>>> {
        let ac = self.arities.get(&arity)?;
        ac.inputs_rev
            .iter()
            .any(Option::is_some)
            .then(|| ac.inputs_rev.clone())
    }
}

enum BindingFrame {
    Let { binder: Span, value: Expr },
    AssumeCall(CallAssumption),
}

struct CallAssumption {
    clantic: bool,
    call_span: Span,
    args: Expr,
    ret: Ty,
}

impl CallAssumption {
    fn wrap(self, body: Expr) -> Expr {
        Expr::AssumeCall {
            clantic: self.clantic,
            call_span: self.call_span,
            args: Box::new(self.args),
            ret: self.ret,
            body: Box::new(body),
        }
    }
}

#[derive(Clone, Copy)]
enum ThreadPos {
    First,
    Last,
}

impl<'a, 'w> Resolver<'a, 'w> {
    fn new(source: &'a str, workspace: &'w WorkspaceContracts) -> Self {
        Self {
            source,
            workspace,
            declared_ns: None,
            ns_unstable: false,
            excluded: HashSet::new(),
            local_defs: HashSet::new(),
            all_excluded: false,
            aliases: HashMap::new(),
            referred: HashMap::new(),
            referred_all: Vec::new(),
            malli_refer_arrow: false,
            malli_schemas: HashMap::new(),
            clantic_defs: HashMap::new(),
            clantic_ambiguous_aliases: HashSet::new(),
            clantic_namespace_stable: false,
            def_counts: HashMap::new(),
            arrow_declared: HashSet::new(),
            fn_contracts: HashMap::new(),
            exported_contracts: HashMap::new(),
        }
    }

    fn text(&self, n: Node<'_>) -> &'a str {
        &self.source[n.byte_range()]
    }

    fn lookup_contract(&self, name: &str, env: &[&'a str]) -> Option<&ContractSpec> {
        if env.contains(&name) {
            return None;
        }
        if let Some((ns_part, var_part)) = name.split_once('/') {
            if ns_part == "clojure.core" {
                return None;
            }
            let target_ns = self
                .aliases
                .get(ns_part)
                .map(String::as_str)
                .unwrap_or(ns_part);
            return self.workspace.lookup(target_ns, var_part);
        }
        if (self.local_defs.contains(name) || self.arrow_declared.contains(name))
            && let Some(spec) = self.fn_contracts.get(name)
        {
            return Some(spec);
        }
        if self.local_defs.contains(name) {
            return None;
        }
        if let Some((target_ns, orig)) = self.referred.get(name) {
            return self.workspace.lookup(target_ns, orig);
        }
        if !self.referred_all.is_empty() {
            let mut found = None;
            for target_ns in &self.referred_all {
                if let Some(spec) = self.workspace.lookup(target_ns, name) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(spec);
                }
            }
            return found;
        }
        None
    }

    fn scan_malli_ns(&mut self, form: Node<'a>) {
        if form.kind() != "list_lit" {
            return;
        }
        let parts = namespace_forms(form);
        let Some("ns" | "clojure.core/ns") = parts.first().and_then(|n| self.symbol(*n)) else {
            return;
        };
        if self.declared_ns.is_none()
            && let Some(ns_name) = parts.get(1).and_then(|n| self.symbol(*n))
        {
            self.declared_ns = Some(ns_name.to_owned());
        }
        let clauses = parts.get(2..).unwrap_or_default();
        if form.has_error() || has_reader_conditional(clauses) {
            self.ns_unstable = true;
            return;
        }
        for clause in clauses {
            if clause.kind() != "list_lit" {
                continue;
            }
            let opts = namespace_forms(*clause);
            if opts.first().map(|n| self.text(*n)) != Some(":require") {
                continue;
            }
            let mut pending: Vec<(Option<String>, Node<'a>)> =
                opts[1..].iter().map(|&n| (None, n)).collect();
            while let Some((prefix, spec)) = pending.pop() {
                if !matches!(spec.kind(), "vec_lit" | "list_lit") {
                    continue;
                }
                let spec_parts = namespace_forms(spec);
                let Some(ns_sym) = spec_parts.first().and_then(|n| self.symbol(*n)) else {
                    continue;
                };
                let full_ns = match &prefix {
                    Some(p) => format!("{p}.{ns_sym}"),
                    None => ns_sym.to_owned(),
                };
                let args = spec_parts.get(1..).unwrap_or_default();
                if args.first().is_some_and(|n| n.kind() != "kwd_lit") {
                    for &child in args {
                        pending.push((Some(full_ns.clone()), child));
                    }
                    continue;
                }
                let is_malli_core = full_ns == "malli.core";
                let options = args.as_chunks::<2>().0;
                let mut renamed: HashMap<&'a str, &'a str> = HashMap::new();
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
                    match self.text(pair[0]) {
                        ":as" => {
                            if let Some(alias) = self.symbol(pair[1]).filter(|a| !a.contains('/'))
                                && self
                                    .aliases
                                    .insert(alias, full_ns.clone())
                                    .is_some_and(|previous| previous != full_ns)
                            {
                                self.clantic_ambiguous_aliases.insert(alias);
                            }
                        }
                        ":as-alias" => {
                            if let Some(alias) = self.symbol(pair[1]) {
                                self.clantic_ambiguous_aliases.insert(alias);
                            }
                        }
                        ":refer" => {
                            if self.text(pair[1]) == ":all" {
                                if is_malli_core {
                                    self.malli_refer_arrow = true;
                                } else {
                                    self.referred_all.push(full_ns.clone());
                                }
                            } else {
                                for node in namespace_forms(pair[1]) {
                                    if is_malli_core && self.symbol(node) == Some("=>") {
                                        self.malli_refer_arrow = true;
                                    }
                                    if let Some(orig) = self.binding(node) {
                                        let local = renamed.get(orig).copied().unwrap_or(orig);
                                        self.referred
                                            .insert(local, (full_ns.clone(), orig.to_owned()));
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

    fn scan_contracts(&mut self, top_level: &[Node<'a>]) {
        for &form in top_level {
            self.scan_malli_arrow(form);
        }
        for &form in top_level {
            self.scan_top_level_def(form);
        }
        for (&name, &count) in &self.def_counts {
            if count > 1 {
                self.fn_contracts.remove(name);
                self.exported_contracts.remove(name);
            }
        }
    }

    fn is_malli_arrow_head(&self, head: &str) -> bool {
        if let Some((ns, name)) = head.split_once('/') {
            name == "=>"
                && (ns == "malli.core"
                    || self.aliases.get(ns).map(String::as_str) == Some("malli.core")
                    || (!self.ns_unstable
                        && self.declared_ns.is_none()
                        && ns == "m"
                        && !self.aliases.contains_key("m")))
        } else {
            head == "=>" && self.malli_refer_arrow
        }
    }

    fn scan_malli_arrow(&mut self, form: Node<'a>) {
        if form.kind() != "list_lit" || form.has_error() {
            return;
        }
        let parts = forms(form);
        if has_conditional_child(&parts) {
            return;
        }
        if let Some(head) = parts.first().and_then(|n| self.symbol(*n))
            && matches!(head, "do" | "clojure.core/do")
        {
            for &child in &parts[1..] {
                self.scan_malli_arrow(child);
            }
            return;
        }
        if parts.len() != 3 {
            return;
        }
        let Some(head) = self.symbol(parts[0]) else {
            return;
        };
        if !self.is_malli_arrow_head(head) {
            return;
        }
        if let Some(fn_name) = self.binding(parts[1]) {
            self.malli_schemas
                .entry(fn_name)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(parts[2]));
        }
    }

    fn is_private_defn(
        &self,
        head: &str,
        name_node: Node<'_>,
        attr_map: Option<Node<'_>>,
        trailing_attr: Option<Node<'_>>,
    ) -> bool {
        if matches!(head, "defn-" | "clojure.core/defn-") {
            return true;
        }
        let map_is_private = |map_node: Node<'_>| {
            if map_node.kind() != "map_lit" || map_node.has_error() {
                return false;
            }
            let entries = forms(map_node);
            let (pairs, rem) = entries.as_chunks::<2>();
            rem.is_empty()
                && pairs
                    .iter()
                    .any(|&[k, v]| self.text(k) == ":private" && self.text(v) == "true")
        };
        if attr_map.is_some_and(map_is_private) || trailing_attr.is_some_and(map_is_private) {
            return true;
        }
        let mut cursor = name_node.walk();
        for child in name_node.named_children(&mut cursor) {
            if !matches!(child.kind(), "meta_lit" | "old_meta_lit") {
                continue;
            }
            let value = child
                .child_by_field_name("value")
                .or_else(|| children(child).into_iter().next());
            if let Some(v) = value
                && (self.text(v) == ":private" || map_is_private(v))
            {
                return true;
            }
        }
        false
    }

    fn record_def(&mut self, name: &'a str) -> usize {
        let count = self.def_counts.entry(name).or_insert(0);
        *count += 1;
        if *count > 1 {
            self.fn_contracts.remove(name);
            self.exported_contracts.remove(name);
        }
        *count
    }

    fn scan_top_level_def(&mut self, form: Node<'a>) {
        if form.kind() != "list_lit" || form.has_error() {
            return;
        }
        let parts = forms(form);
        if has_conditional_child(&parts) {
            return;
        }
        let Some((&head, rest)) = parts.split_first() else {
            return;
        };
        let Some(head_name) = self.symbol(head) else {
            return;
        };
        match head_name {
            "do" | "clojure.core/do" => {
                for &child in rest {
                    self.scan_top_level_def(child);
                }
            }
            "defn" | "defn-" | "clojure.core/defn" | "clojure.core/defn-" => {
                let Some(&name_node) = rest.first() else {
                    return;
                };
                let Some(fn_name) = self.binding(name_node) else {
                    return;
                };
                if self.record_def(fn_name) > 1 {
                    return;
                }
                let mut tail = rest.get(1..).unwrap_or_default();
                if tail.first().is_some_and(|n| n.kind() == "str_lit") {
                    tail = &tail[1..];
                }
                let mut attr_map = None;
                if tail.first().is_some_and(|n| n.kind() == "map_lit") {
                    attr_map = Some(tail[0]);
                    tail = &tail[1..];
                }
                let trailing_attr = if tail.first().is_some_and(|n| n.kind() == "list_lit")
                    && tail.last().is_some_and(|n| n.kind() == "map_lit")
                {
                    tail.last().copied()
                } else {
                    None
                };
                if let Some(spec) =
                    self.defn_contract(form, name_node, Some(fn_name), attr_map, trailing_attr)
                {
                    if !self.is_private_defn(head_name, name_node, attr_map, trailing_attr) {
                        self.exported_contracts
                            .insert(fn_name.to_owned(), spec.clone());
                    }
                    self.fn_contracts.insert(fn_name, spec);
                } else {
                    self.fn_contracts.remove(fn_name);
                    self.exported_contracts.remove(fn_name);
                }
            }
            "def"
            | "defmacro"
            | "defonce"
            | "defmulti"
            | "definline"
            | "clojure.core/def"
            | "clojure.core/defmacro"
            | "clojure.core/defonce"
            | "clojure.core/defmulti"
            | "clojure.core/definline" => {
                if let Some(&name_node) = rest.first()
                    && let Some(name) = self.binding(name_node)
                {
                    self.record_def(name);
                    self.fn_contracts.remove(name);
                    self.exported_contracts.remove(name);
                }
            }
            "defprotocol" | "clojure.core/defprotocol" => {
                if let Some(&name_node) = rest.first()
                    && let Some(name) = self.binding(name_node)
                {
                    self.record_def(name);
                    self.fn_contracts.remove(name);
                    self.exported_contracts.remove(name);
                }
                for item in rest.get(1..).unwrap_or_default() {
                    if item.kind() == "list_lit"
                        && let Some(method) = namespace_forms(*item)
                            .first()
                            .and_then(|n| self.binding(*n))
                    {
                        self.record_def(method);
                        self.fn_contracts.remove(method);
                        self.exported_contracts.remove(method);
                    }
                }
            }
            _ => {}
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
                                                .chain(UNARY)
                                                .chain(EAGER)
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
                "do" | "clojure.core/do" => {
                    if form.has_error() || has_conditional_child(&parts) {
                        self.all_excluded = true;
                    } else {
                        self.namespace(&parts[1..]);
                    }
                }
                "declare" | "clojure.core/declare" => {
                    if form.has_error() || has_conditional_child(&parts) {
                        self.all_excluded = true;
                    } else {
                        for name in &parts[1..] {
                            if let Some(name) = self.binding(*name) {
                                self.excluded.insert(name);
                                self.local_defs.insert(name);
                            } else {
                                self.all_excluded = true;
                            }
                        }
                    }
                }
                "def"
                | "defn"
                | "defn-"
                | "defmacro"
                | "defonce"
                | "defmulti"
                | "definline"
                | "clojure.core/def"
                | "clojure.core/defn"
                | "clojure.core/defn-"
                | "clojure.core/defmacro"
                | "clojure.core/defonce"
                | "clojure.core/defmulti"
                | "clojure.core/definline" => {
                    if form.has_error() || has_conditional_child(&parts) {
                        self.all_excluded = true;
                    } else if let Some(name) = parts.get(1) {
                        if let Some(name) = self.binding(*name) {
                            self.excluded.insert(name);
                            self.local_defs.insert(name);
                        } else {
                            self.all_excluded = true;
                        }
                    }
                }
                "defprotocol" | "clojure.core/defprotocol" => {
                    if form.has_error() || has_reader_conditional(&parts) {
                        self.all_excluded = true;
                    } else {
                        if let Some(name) = parts.get(1) {
                            if let Some(name) = self.binding(*name) {
                                self.excluded.insert(name);
                                self.local_defs.insert(name);
                            } else {
                                self.all_excluded = true;
                            }
                        }
                        for item in parts.get(2..).unwrap_or_default() {
                            if item.kind() == "list_lit" {
                                if let Some(method) = namespace_forms(*item)
                                    .first()
                                    .and_then(|n| self.binding(*n))
                                {
                                    self.excluded.insert(method);
                                    self.local_defs.insert(method);
                                } else {
                                    self.all_excluded = true;
                                }
                            }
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
                other if self.is_malli_arrow_head(other) => {
                    if !form.has_error()
                        && !has_conditional_child(&parts)
                        && parts.len() == 3
                        && let Some(fn_name) = self.binding(parts[1])
                    {
                        self.arrow_declared.insert(fn_name);
                    }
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
        if has_conditional_child(&entries) {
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
        if depth < MAX_DEPTH
            && let Some((raw, ret)) = self.clantic_call(n, env)
        {
            return self
                .clantic_assumption(n, raw, ret, env, depth)
                .wrap(Expr::Nil);
        }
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
        if has_conditional_child(&nodes) {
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
        if has_conditional_child(&items) {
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

    fn core_symbol(&self, node: Node<'_>, env: &[&str]) -> Option<&'a str> {
        let name = self.symbol(node)?;
        if let Some(core) = name.strip_prefix("clojure.core/") {
            return Some(core);
        }
        (!self.all_excluded && !self.excluded.contains(name) && !env.contains(&name))
            .then_some(name)
    }

    fn callback(&self, node: Node<'_>, env: &[&str]) -> Option<&'a str> {
        self.core_symbol(node, env).filter(|op| UNARY.contains(op))
    }

    fn list(&self, n: Node<'_>, env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let nodes = forms(n);
        if has_conditional_child(&nodes) {
            return unchecked("reader-conditional");
        }
        let Some((&head, args)) = nodes.split_first() else {
            return unchecked("unsupported-empty-list");
        };
        if let Some(key) = self.keyword(head) {
            return match args {
                [_] | [_, _] => {
                    self.with_contract_args(span(n), args, env, depth, |exprs| Expr::Get {
                        map: Box::new(exprs[0].clone()),
                        key: Box::new(Expr::At {
                            span: span(head),
                            expr: Box::new(Expr::Kw { name: key.into() }),
                        }),
                        fallback: Box::new(exprs.get(1).cloned().unwrap_or(Expr::Nil)),
                    })
                }
                _ => arity("keyword lookup", args.len()),
            };
        }
        let Some(name) = self.symbol(head) else {
            return unchecked("unresolved-call");
        };
        if let Some(spec) = self.lookup_contract(name, env)
            && let Some(ac) = spec.arities.get(&args.len()).cloned()
        {
            let checked = self.check_contract_args(name, args, &ac, env, depth);
            return Expr::ContractCall {
                args: Box::new(checked),
            };
        }
        let op = if matches!(name, "if" | "do" | "def" | "recur") {
            name
        } else if let Some(core) = name.strip_prefix("clojure.core/") {
            core
        } else if !self.all_excluded && !self.excluded.contains(name) && !env.contains(&name) {
            name
        } else {
            return unchecked("shadowed-or-unresolved-call");
        };
        let arg_nodes = &nodes[1..];
        match (op, name, arg_nodes.len()) {
            ("if", "if", 2 | 3) => {
                let mut lowered = arg_nodes.iter().map(|n| self.lower(*n, env, depth));
                Expr::IfE {
                    test: Box::new(lowered.next().unwrap()),
                    yes: Box::new(lowered.next().unwrap()),
                    no: Box::new(lowered.next().unwrap_or(Expr::Nil)),
                }
            }
            (_, _, 1) if UNARY.contains(&op) => {
                self.with_contract_args(span(n), args, env, depth, |xs| unary(op, xs[0].clone()))
            }
            (_, _, n) if UNARY.contains(&op) => arity(op, n),
            ("contains?", _, 2) if self.keyword(args[1]).is_some() => {
                let key = self.keyword(args[1]).unwrap().into();
                let coll = if args[0].kind() == "set_lit" {
                    // A literal keyword set has the same membership as its key map.
                    let keys = forms(args[0]);
                    if keys.len() > MAX_SEQUENCE {
                        return unchecked("set-size-limit");
                    }
                    let mut map = Expr::EmptyMap;
                    for k in keys.into_iter().rev() {
                        let Some(name) = self.keyword(k) else {
                            return unchecked("non-keyword-set");
                        };
                        map = Expr::Entry {
                            key: name.into(),
                            value: Box::new(Expr::Nil),
                            rest: Box::new(map),
                        };
                    }
                    map
                } else {
                    self.lower(args[0], env, depth)
                };
                collection(CollectionOp::ContainsKey { key }, coll)
            }
            ("contains?", _, n) if n != 2 => arity(op, n),
            ("vector" | "list" | "hash-map", _, len) if len <= MAX_SEQUENCE => {
                self.with_contract_args(span(n), args, env, depth, |xs| constructor(op, xs))
            }
            ("mapv", _, 2)
                if args[1].kind() == "vec_lit" && self.callback(args[0], env).is_some() =>
            {
                let f = self.callback(args[0], env).unwrap();
                let items = forms(args[1]);
                if has_conditional_child(&items) {
                    return unchecked("reader-conditional");
                }
                self.eager(&items, env, depth, |vars| {
                    vars.rev()
                        .fold(Expr::EmptyVector, |rest, v| Expr::VectorCons {
                            value: Box::new(Expr::At {
                                span: span(args[0]),
                                expr: Box::new(unary(f, v)),
                            }),
                            rest: Box::new(rest),
                        })
                })
            }
            ("into", _, 2) if args[0].kind() == "vec_lit" && forms(args[0]).is_empty() => {
                collection(CollectionOp::Vec, self.lower(args[1], env, depth))
            }
            ("reduce", _, 3)
                if args[2].kind() == "vec_lit"
                    && self.core_symbol(args[0], env) == Some("conj") =>
            {
                let mut values = vec![args[1]];
                values.extend(forms(args[2]));
                if has_conditional_child(&values) {
                    return unchecked("reader-conditional");
                }
                self.eager(&values, env, depth, |mut vars| {
                    let first = vars.next().unwrap();
                    vars.fold(first, conj)
                })
            }
            (_, _, _) if inspect_arguments(op) => {
                if args.len() > MAX_SEQUENCE {
                    return unchecked("argument-limit");
                }
                opaque_call(args.iter().map(|&arg| self.lower(arg, env, depth)))
            }
            ("get", _, 2 | 3) => {
                self.with_contract_args(span(n), arg_nodes, env, depth, |exprs| Expr::Get {
                    map: Box::new(exprs[0].clone()),
                    key: Box::new(exprs[1].clone()),
                    fallback: Box::new(exprs.get(2).cloned().unwrap_or(Expr::Nil)),
                })
            }
            ("get", _, n) => arity(op, n),
            ("+" | "-" | "*" | "<" | "<=" | ">" | ">=" | "==", _, _) => {
                self.numeric(op, span(n), span(head), arg_nodes, env, depth)
            }
            ("conj", _, 0) => Expr::EmptyVector,
            ("conj", _, 1) => self.lower(arg_nodes[0], env, depth),
            ("conj", _, 2) => self.with_contract_args(span(n), arg_nodes, env, depth, |exprs| {
                conj(exprs[0].clone(), exprs[1].clone())
            }),
            ("conj", _, _) => self.eager(arg_nodes, env, depth, |mut vars| {
                let first = vars.next().unwrap();
                vars.fold(first, conj)
            }),
            ("assoc", _, 0..=2) => arity(op, arg_nodes.len()),
            ("assoc", _, 3) => self.with_contract_args(span(n), arg_nodes, env, depth, |exprs| {
                assoc(exprs[0].clone(), exprs[1].clone(), exprs[2].clone())
            }),
            ("assoc", _, n) if n % 2 == 1 => self.eager(arg_nodes, env, depth, |mut vars| {
                let mut map = vars.next().unwrap();
                while let Some(key) = vars.next() {
                    map = assoc(map, key, vars.next().unwrap());
                }
                map
            }),
            ("assoc", _, _) => unchecked("assoc-unpaired-key"),
            ("->", _, _) => self.thread(arg_nodes, ThreadPos::First, env, depth),
            ("->>", _, _) => self.thread(arg_nodes, ThreadPos::Last, env, depth),
            ("some->", _, _) => self.some_thread(arg_nodes, ThreadPos::First, env, depth),
            ("some->>", _, _) => self.some_thread(arg_nodes, ThreadPos::Last, env, depth),
            ("cond->", _, _) => self.cond_thread(arg_nodes, ThreadPos::First, env, depth),
            ("cond->>", _, _) => self.cond_thread(arg_nodes, ThreadPos::Last, env, depth),
            ("case", _, _) => self.case_form(arg_nodes, env, depth),
            ("fn", _, 1..) if args[0].kind() == "vec_lit" => {
                // Reserve slots for the unknown arguments before looking up captures.
                let params = forms(args[0]);
                let fixed = params.iter().take_while(|&&p| self.text(p) != "&").count();
                if fixed > MAX_SEQUENCE {
                    return unchecked("parameter-limit");
                }
                let body = self.lower_defn_arity(args[0], &args[1..], None, env, depth);
                fold_lets(
                    vec![(synthetic_span(), unchecked("external-input")); fixed],
                    body,
                )
            }
            ("let", _, _) => self.let_form(arg_nodes, env, depth),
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
            ("and", _, _) => self.logical(true, arg_nodes, env, depth),
            ("or", _, _) => self.logical(false, arg_nodes, env, depth),
            ("when-let" | "when-some" | "if-let" | "if-some", _, _) => {
                self.binding_conditional(op, arg_nodes, env, depth)
            }
            ("loop", _, _) => self.loop_form(arg_nodes, env, depth),
            ("cond", _, _) => self.cond(arg_nodes, env, depth),
            ("recur", "recur", _) => Expr::Seq {
                first: Box::new(unchecked("recur")),
                rest: Box::new(self.body(arg_nodes, env, depth)),
            },
            ("do", "do", _) => self.body(arg_nodes, env, depth),
            ("def", "def", 1) if depth == 1 && self.binding(nodes[1]).is_some() => {
                unchecked("definition")
            }
            ("def", "def", 2) if depth == 1 && self.binding(nodes[1]).is_some() => {
                inspect(self.lower(nodes[2], env, depth))
            }
            ("def", "def", 3)
                if depth == 1
                    && self.binding(nodes[1]).is_some()
                    && nodes[2].kind() == "str_lit" =>
            {
                Expr::Seq {
                    first: Box::new(self.lower(nodes[2], env, depth)),
                    rest: Box::new(inspect(self.lower(nodes[3], env, depth))),
                }
            }
            ("defn" | "defn-", _, _) if depth == 1 => self.defn(arg_nodes, env, depth, n),
            ("defmethod", _, _) if depth == 1 => self.defmethod(arg_nodes, env, depth),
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

    fn is_truthy_literal(&self, n: Node<'_>) -> bool {
        if n.is_error() || n.is_missing() || n.has_error() {
            return false;
        }
        match n.kind() {
            "kwd_lit" | "str_lit" | "num_lit" => true,
            "bool_lit" => self.text(n) == "true",
            _ => false,
        }
    }

    fn cond(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let (pairs, remainder) = nodes.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_SEQUENCE {
            return unchecked("invalid-cond");
        }
        pairs.iter().rev().fold(Expr::Nil, |no, &[test, yes]| {
            let yes = self.lower(yes, env, depth);
            if self.is_truthy_literal(test) {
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
        call_span: Span,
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
            [_] if name == "-" => self.with_contract_args(call_span, nodes, env, depth, |exprs| {
                number(op, identity.clone(), exprs[0].clone())
            }),
            [_] if arithmetic => self.with_contract_args(call_span, nodes, env, depth, |exprs| {
                Expr::NumericIdentity {
                    multiply: name == "*",
                    arg: Box::new(exprs[0].clone()),
                }
            }),
            [arg] => Expr::Seq {
                first: Box::new(self.lower(*arg, env, depth)),
                rest: Box::new(Expr::Bool { value: true }),
            },
            [_, _] => self.with_contract_args(call_span, nodes, env, depth, |exprs| {
                number(op, exprs[0].clone(), exprs[1].clone())
            }),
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

    fn check_contract_args(
        &self,
        callee: &str,
        arg_nodes: &[Node<'_>],
        ac: &ArityContract,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let mut checked = Vec::with_capacity(arg_nodes.len());
        for (&arg_node, expected_opt) in arg_nodes.iter().zip(&ac.params) {
            let lowered = self.lower(arg_node, env, depth);
            let expr = if let Some(expected) = expected_opt {
                Expr::At {
                    span: span(arg_node),
                    expr: Box::new(Expr::CheckArg {
                        callee: callee.into(),
                        expected: expected.clone(),
                        arg: Box::new(lowered),
                    }),
                }
            } else {
                lowered
            };
            checked.push(expr);
        }
        seq_exprs(checked)
    }

    fn try_lower_contract_call(
        &self,
        node: Node<'_>,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Option<CallAssumption> {
        if depth >= MAX_DEPTH || node.kind() != "list_lit" || node.has_error() {
            return None;
        }
        if let Some((raw, ret)) = self.clantic_call(node, env) {
            return Some(self.clantic_assumption(node, raw, ret, env, depth));
        }
        let nodes = forms(node);
        if has_conditional_child(&nodes) {
            return None;
        }
        let (&head, args) = nodes.split_first()?;
        let name = self.symbol(head)?;
        let spec = self.lookup_contract(name, env)?;
        let ac = spec.arities.get(&args.len())?.clone();
        let ret = ac.ret.clone()?;
        let checked = self.check_contract_args(name, args, &ac, env, depth + 1);
        Some(CallAssumption {
            clantic: false,
            call_span: span(node),
            args: checked,
            ret,
        })
    }

    fn bind_assumed_value(
        &self,
        node: Node<'_>,
        frames: &mut Vec<BindingFrame>,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Option<usize> {
        if let Some(value) = self.clantic_value(node, env, depth) {
            return Some(self.bind_clantic_value(value, frames, env, depth));
        }
        let call = self.try_lower_contract_call(node, env, depth)?;
        let slot = env.len();
        frames.push(BindingFrame::AssumeCall(call));
        env.push("");
        Some(slot)
    }

    fn is_contract_call_with_ret(&self, node: Node<'_>, env: &[&'a str]) -> bool {
        if node.kind() != "list_lit" || node.has_error() {
            return false;
        }
        let nodes = forms(node);
        if has_conditional_child(&nodes) {
            return false;
        }
        let Some((&head, args)) = nodes.split_first() else {
            return false;
        };
        let Some(name) = self.symbol(head) else {
            return false;
        };
        self.lookup_contract(name, env)
            .and_then(|spec| spec.arities.get(&args.len()))
            .is_some_and(|ac| ac.ret.is_some())
    }

    fn with_contract_args(
        &self,
        call_span: Span,
        arg_nodes: &[Node<'_>],
        env: &mut Vec<&'a str>,
        depth: usize,
        build: impl FnOnce(&[Expr]) -> Expr,
    ) -> Expr {
        let clantic_values = if self.clantic_namespace_stable {
            arg_nodes
                .iter()
                .map(|&node| self.clantic_value(node, env, depth))
                .collect()
        } else {
            Vec::new()
        };
        if clantic_values.iter().all(Option::is_none)
            && !arg_nodes
                .iter()
                .any(|&node| self.is_contract_call_with_ret(node, env))
        {
            let exprs: Vec<_> = arg_nodes
                .iter()
                .map(|&n| self.lower(n, env, depth))
                .collect();
            return build(&exprs);
        }
        let start = env.len();
        let mut frames = Vec::with_capacity(arg_nodes.len());
        let mut slots = Vec::with_capacity(arg_nodes.len());
        let mut clantic_values = clantic_values.into_iter();
        for &node in arg_nodes {
            if let Some(Some(value)) = clantic_values.next() {
                let slot = self.bind_clantic_value(value, &mut frames, env, depth);
                slots.push((slot, true));
            } else if let Some(call) = self.try_lower_contract_call(node, env, depth) {
                let slot = env.len();
                frames.push(BindingFrame::AssumeCall(call));
                env.push("");
                slots.push((slot, true));
            } else {
                let lowered = self.lower(node, env, depth);
                let contextual = context_arg(lowered.clone());
                let slot = env.len();
                frames.push(BindingFrame::Let {
                    binder: synthetic_span(),
                    value: lowered,
                });
                env.push("");
                slots.push((slot, contextual));
            }
        }
        let vars: Vec<_> = slots
            .into_iter()
            .map(|(slot, contextual)| with_source_context(var_at(env, slot), contextual))
            .collect();
        let expr = Expr::At {
            span: call_span,
            expr: Box::new(build(&vars)),
        };
        env.truncate(start);
        fold_frames(frames, expr)
    }

    fn lower_threaded_step(
        &self,
        step: Node<'_>,
        acc_idx: usize,
        acc_contextual: bool,
        pos: ThreadPos,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> (Expr, Option<CallAssumption>) {
        let acc = with_source_context(var_at(env, acc_idx), acc_contextual);
        let (head, extra): (Node<'_>, Vec<Node<'_>>) =
            if step.kind() == "list_lit" && !step.has_error() {
                let parts = forms(step);
                if has_conditional_child(&parts) {
                    return (
                        Expr::At {
                            span: span(step),
                            expr: Box::new(unchecked("reader-conditional")),
                        },
                        None,
                    );
                }
                let Some((&h, rest)) = parts.split_first() else {
                    return (
                        Expr::At {
                            span: span(step),
                            expr: Box::new(unchecked("unsupported-empty-list")),
                        },
                        None,
                    );
                };
                (h, rest.to_vec())
            } else {
                (step, Vec::new())
            };
        if let Some(key) = self.keyword(head) {
            let expr = match extra.as_slice() {
                [] => Expr::Get {
                    map: Box::new(acc),
                    key: Box::new(Expr::At {
                        span: span(head),
                        expr: Box::new(Expr::Kw { name: key.into() }),
                    }),
                    fallback: Box::new(Expr::Nil),
                },
                [other] => {
                    let (map, fallback) = match pos {
                        ThreadPos::First => (acc, self.lower(*other, env, depth)),
                        ThreadPos::Last => (self.lower(*other, env, depth), acc),
                    };
                    Expr::Get {
                        map: Box::new(map),
                        key: Box::new(Expr::At {
                            span: span(head),
                            expr: Box::new(Expr::Kw { name: key.into() }),
                        }),
                        fallback: Box::new(fallback),
                    }
                }
                _ => arity("keyword lookup", extra.len() + 1),
            };
            return (
                Expr::At {
                    span: span(step),
                    expr: Box::new(expr),
                },
                None,
            );
        }
        let Some(name) = self.symbol(head) else {
            return (
                Expr::At {
                    span: span(step),
                    expr: Box::new(unchecked("unresolved-call")),
                },
                None,
            );
        };
        let total_args = extra.len() + 1;
        if let Some(spec) = self.lookup_contract(name, env)
            && let Some(ac) = spec.arities.get(&total_args).cloned()
        {
            let mut arg_exprs: Vec<(Span, Expr)> = Vec::with_capacity(total_args);
            if matches!(pos, ThreadPos::First) {
                arg_exprs.push((span(step), acc.clone()));
            }
            for &node in &extra {
                arg_exprs.push((span(node), self.lower(node, env, depth)));
            }
            if matches!(pos, ThreadPos::Last) {
                arg_exprs.push((span(step), acc));
            }
            let checked = seq_exprs(
                arg_exprs
                    .into_iter()
                    .zip(&ac.params)
                    .map(|((arg_span, arg_expr), expected_opt)| {
                        if let Some(expected) = expected_opt {
                            Expr::At {
                                span: arg_span,
                                expr: Box::new(Expr::CheckArg {
                                    callee: name.into(),
                                    expected: expected.clone(),
                                    arg: Box::new(arg_expr),
                                }),
                            }
                        } else {
                            arg_expr
                        }
                    })
                    .collect(),
            );
            let call_span = span(step);
            if let Some(ret) = ac.ret.clone() {
                return (
                    Expr::At {
                        span: call_span.clone(),
                        expr: Box::new(Expr::ContractCall {
                            args: Box::new(checked.clone()),
                        }),
                    },
                    Some(CallAssumption {
                        clantic: false,
                        call_span,
                        args: checked,
                        ret,
                    }),
                );
            }
            return (
                Expr::At {
                    span: call_span,
                    expr: Box::new(Expr::ContractCall {
                        args: Box::new(checked),
                    }),
                },
                None,
            );
        }
        let op = if let Some(core) = name.strip_prefix("clojure.core/") {
            core
        } else if !self.all_excluded && !self.excluded.contains(name) && !env.contains(&name) {
            name
        } else {
            return (
                Expr::At {
                    span: span(step),
                    expr: Box::new(unchecked("shadowed-or-unresolved-call")),
                },
                None,
            );
        };
        let mut all_exprs = Vec::with_capacity(total_args);
        if matches!(pos, ThreadPos::First) {
            all_exprs.push(acc.clone());
        }
        for &node in &extra {
            all_exprs.push(self.lower(node, env, depth));
        }
        if matches!(pos, ThreadPos::Last) {
            all_exprs.push(acc);
        }
        let body = match (op, all_exprs.len()) {
            (_, 1) if UNARY.contains(&op) => unary(op, all_exprs.pop().unwrap()),
            (_, n) if UNARY.contains(&op) => arity(op, n),
            ("vector" | "list" | "hash-map", len) if len <= MAX_SEQUENCE => {
                constructor(op, &all_exprs)
            }
            ("contains?", 2)
                if matches!(pos, ThreadPos::First) && self.keyword(extra[0]).is_some() =>
            {
                let key = self.keyword(extra[0]).unwrap().into();
                collection(CollectionOp::ContainsKey { key }, all_exprs.remove(0))
            }
            ("contains?", n) if n != 2 => arity(op, n),
            ("into", 2)
                if matches!(pos, ThreadPos::Last)
                    && extra[0].kind() == "vec_lit"
                    && forms(extra[0]).is_empty() =>
            {
                collection(CollectionOp::Vec, all_exprs.pop().unwrap())
            }
            (_, len) if len <= MAX_SEQUENCE && inspect_arguments(op) => {
                opaque_call(all_exprs.into_iter())
            }
            ("get", 2 | 3) => {
                let mut iter = all_exprs.into_iter();
                Expr::Get {
                    map: Box::new(iter.next().unwrap()),
                    key: Box::new(iter.next().unwrap()),
                    fallback: Box::new(iter.next().unwrap_or(Expr::Nil)),
                }
            }
            ("get", n) => arity(op, n),
            ("conj", 1) => all_exprs.pop().unwrap(),
            ("conj", _) => {
                let mut iter = all_exprs.into_iter();
                let first = iter.next().unwrap();
                iter.fold(first, conj)
            }
            ("assoc", 0..=2) => arity(op, all_exprs.len()),
            ("assoc", n) if n % 2 == 1 => {
                let mut iter = all_exprs.into_iter();
                let mut map = iter.next().unwrap();
                while let Some(key) = iter.next() {
                    map = assoc(map, key, iter.next().unwrap());
                }
                map
            }
            ("assoc", _) => unchecked("assoc-unpaired-key"),
            ("+" | "-" | "*" | "<" | "<=" | ">" | ">=" | "==", _) => {
                lower_numeric_exprs(op, span(head), all_exprs)
            }
            _ => unchecked("unsupported-call"),
        };
        (
            Expr::At {
                span: span(step),
                expr: Box::new(body),
            },
            None,
        )
    }

    fn thread(
        &self,
        nodes: &[Node<'_>],
        pos: ThreadPos,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let Some((&init, steps)) = nodes.split_first() else {
            return unchecked("invalid-threading");
        };
        if steps.len() > MAX_SEQUENCE {
            return unchecked("argument-limit");
        }
        if steps.is_empty() {
            return self.lower(init, env, depth);
        }
        let start = env.len();
        let mut frames = Vec::with_capacity(steps.len());
        let mut acc_idx = env.len();
        let mut acc_contextual;
        if let Some(call) = self.try_lower_contract_call(init, env, depth) {
            frames.push(BindingFrame::AssumeCall(call));
            env.push("");
            acc_contextual = true;
        } else {
            let init_expr = self.lower(init, env, depth);
            acc_contextual = context_arg(init_expr.clone());
            frames.push(BindingFrame::Let {
                binder: synthetic_span(),
                value: init_expr,
            });
            env.push("");
        }
        let last_i = steps.len() - 1;
        let mut final_expr = Expr::Nil;
        for (i, &step) in steps.iter().enumerate() {
            let (step_expr, contract_info) =
                self.lower_threaded_step(step, acc_idx, acc_contextual, pos, env, depth);
            if i == last_i {
                final_expr = step_expr;
            } else if let Some(call) = contract_info {
                acc_idx = env.len();
                frames.push(BindingFrame::AssumeCall(call));
                env.push("");
                acc_contextual = true;
            } else {
                acc_contextual = acc_contextual || context_arg(step_expr.clone());
                acc_idx = env.len();
                frames.push(BindingFrame::Let {
                    binder: synthetic_span(),
                    value: step_expr,
                });
                env.push("");
            }
        }
        env.truncate(start);
        fold_frames(frames, final_expr)
    }

    fn some_thread(
        &self,
        nodes: &[Node<'_>],
        pos: ThreadPos,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let Some((&init, steps)) = nodes.split_first() else {
            return unchecked("invalid-threading");
        };
        if steps.len() > MAX_SEQUENCE {
            return unchecked("argument-limit");
        }
        if steps.is_empty() {
            return self.lower(init, env, depth);
        }
        let start = env.len();
        let mut frames = Vec::with_capacity(steps.len());
        let mut acc_idx = env.len();
        if let Some(call) = self.try_lower_contract_call(init, env, depth) {
            frames.push(BindingFrame::AssumeCall(call));
            env.push("");
        } else {
            let init_expr = self.lower(init, env, depth);
            frames.push(BindingFrame::Let {
                binder: synthetic_span(),
                value: init_expr,
            });
            env.push("");
        }
        let last_i = steps.len() - 1;
        let mut final_expr = Expr::Nil;
        for (i, &step) in steps.iter().enumerate() {
            let (step_expr, contract_info) =
                self.lower_threaded_step(step, acc_idx, true, pos, env, depth);
            let guarded = Expr::IfE {
                test: Box::new(Expr::SomeQ {
                    arg: Box::new(var_at(env, acc_idx)),
                }),
                yes: Box::new(step_expr),
                no: Box::new(Expr::Nil),
            };
            if i == last_i {
                final_expr = guarded;
            } else if let Some(mut call) = contract_info {
                call.args = Expr::IfE {
                    test: Box::new(Expr::SomeQ {
                        arg: Box::new(var_at(env, acc_idx)),
                    }),
                    yes: Box::new(call.args),
                    no: Box::new(Expr::Nil),
                };
                call.ret = join_ty(call.ret, Ty::Nil);
                acc_idx = env.len();
                frames.push(BindingFrame::AssumeCall(call));
                env.push("");
            } else {
                acc_idx = env.len();
                frames.push(BindingFrame::Let {
                    binder: synthetic_span(),
                    value: guarded,
                });
                env.push("");
            }
        }
        env.truncate(start);
        fold_frames(frames, final_expr)
    }

    fn cond_thread(
        &self,
        nodes: &[Node<'_>],
        pos: ThreadPos,
        env: &mut Vec<&'a str>,
        depth: usize,
    ) -> Expr {
        let Some((&init, rest)) = nodes.split_first() else {
            return unchecked("invalid-threading");
        };
        let (pairs, remainder) = rest.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_SEQUENCE {
            return unchecked("invalid-threading");
        }
        if pairs.is_empty() {
            return self.lower(init, env, depth);
        }
        let start = env.len();
        let mut frames = Vec::with_capacity(pairs.len());
        let mut acc_idx = env.len();
        if let Some(call) = self.try_lower_contract_call(init, env, depth) {
            frames.push(BindingFrame::AssumeCall(call));
            env.push("");
        } else {
            let init_expr = self.lower(init, env, depth);
            frames.push(BindingFrame::Let {
                binder: synthetic_span(),
                value: init_expr,
            });
            env.push("");
        }
        let last_i = pairs.len() - 1;
        let mut final_expr = Expr::Nil;
        for (i, &[test, step]) in pairs.iter().enumerate() {
            let test_expr = self.lower(test, env, depth);
            let (step_expr, _) = self.lower_threaded_step(step, acc_idx, true, pos, env, depth);
            let branched = Expr::IfE {
                test: Box::new(test_expr),
                yes: Box::new(step_expr),
                no: Box::new(var_at(env, acc_idx)),
            };
            if i == last_i {
                final_expr = branched;
            } else {
                acc_idx = env.len();
                frames.push(BindingFrame::Let {
                    binder: synthetic_span(),
                    value: branched,
                });
                env.push("");
            }
        }
        env.truncate(start);
        fold_frames(frames, final_expr)
    }

    fn case_form(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let Some((&target, clauses)) = nodes.split_first() else {
            return unchecked("invalid-case");
        };
        if clauses.is_empty() || clauses.len() > 2 * MAX_SEQUENCE {
            return unchecked("invalid-case");
        }
        let (pairs, remainder) = clauses.as_chunks::<2>();
        let mut exprs = Vec::with_capacity(pairs.len() + remainder.len() + 2);
        exprs.push(unchecked("case"));
        exprs.push(self.lower(target, env, depth));
        for &[_, result] in pairs {
            exprs.push(self.lower(result, env, depth));
        }
        if let Some(&default) = remainder.first() {
            exprs.push(self.lower(default, env, depth));
        }
        seq_exprs(exprs)
    }

    fn defmethod(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let mut tail = nodes.get(2..).unwrap_or_default();
        if tail.first().is_some_and(|node| node.kind() == "sym_lit") {
            tail = &tail[1..];
        }
        let Some((&first, rest)) = tail.split_first() else {
            return unchecked("unsupported-defmethod");
        };
        if first.kind() == "vec_lit" {
            return self.lower_defn_arity(first, rest, None, env, depth);
        }
        if first.kind() != "list_lit" || tail.len() > MAX_SEQUENCE {
            return unchecked("unsupported-defmethod");
        }
        if tail.iter().any(|node| node.kind() != "list_lit") {
            return unchecked("unsupported-defmethod");
        }
        let mut lowered = Vec::with_capacity(tail.len());
        for &clause in tail {
            let parts = forms(clause);
            let Some((&params, body)) = parts.split_first() else {
                return unchecked("unsupported-defmethod");
            };
            if params.kind() != "vec_lit" {
                return unchecked("unsupported-defmethod");
            }
            lowered.push(self.lower_defn_arity(params, body, None, env, depth));
        }
        seq_exprs(lowered)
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
                let left = Box::new(self.lower(*head, env, depth));
                let right = Box::new(self.logical(is_and, rest, env, depth));
                if is_and {
                    Expr::AndE { left, right }
                } else {
                    Expr::OrE { left, right }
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
        if has_conditional_child(&entries) {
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
                            if has_conditional_child(&or_entries) {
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
                            if has_conditional_child(&items) {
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
        if has_conditional_child(&nodes) {
            return unchecked("reader-conditional");
        }
        let [binder, init] = nodes.as_slice() else {
            return unchecked("invalid-binding-conditional");
        };
        let name = self.binding(*binder);
        let start = env.len();
        let mut frames = Vec::new();
        let slot = if let Some(slot) = self.bind_assumed_value(*init, &mut frames, env, depth) {
            slot
        } else {
            frames.push(BindingFrame::Let {
                binder: if name.is_some() {
                    span(*binder)
                } else {
                    synthetic_span()
                },
                value: self.lower(*init, env, depth),
            });
            env.push("");
            start
        };
        env[slot] = name.unwrap_or("");
        let mut dest_bindings = Vec::new();
        if name.is_none() {
            let target = var_at(env, slot);
            if !self.push_destructure(*binder, target, env, &mut dest_bindings, depth) {
                env.truncate(slot + 1);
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
        env.truncate(slot + 1);
        env[slot] = "";
        let yes = fold_lets(dest_bindings, yes);
        let no = if is_when {
            Expr::Nil
        } else {
            branches
                .get(1)
                .map_or(Expr::Nil, |n| self.lower(*n, env, depth))
        };
        env.truncate(start);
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
        let body = Expr::IfE {
            test: Box::new(test),
            yes: Box::new(yes),
            no: Box::new(no),
        };
        fold_frames(frames, body)
    }

    fn loop_form(&self, nodes: &[Node<'_>], env: &mut Vec<&'a str>, depth: usize) -> Expr {
        let Some((&bindings, body)) = nodes.split_first() else {
            return unchecked("invalid-loop");
        };
        if bindings.kind() != "vec_lit" {
            return unchecked("invalid-loop");
        }
        let entries = forms(bindings);
        if has_conditional_child(&entries) {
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
        if has_conditional_child(&entries) {
            return unchecked("reader-conditional");
        }
        let (pairs, remainder) = entries.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_SEQUENCE {
            return unchecked("invalid-let-bindings");
        }
        let start = env.len();
        let mut frames = Vec::new();
        for &[binder, init] in pairs {
            if let Some(slot) = self.bind_assumed_value(init, &mut frames, env, depth) {
                let mut dest = Vec::new();
                let before_env = env.len();
                if !self.push_destructure(binder, var_at(env, slot), env, &mut dest, depth) {
                    env.truncate(before_env);
                    dest.clear();
                    let mut fallback_names = Vec::new();
                    if self
                        .binding_names(binder, &mut fallback_names, depth)
                        .is_none()
                    {
                        env.truncate(start);
                        return unchecked("unsupported-destructuring");
                    }
                    for local in fallback_names {
                        dest.push((synthetic_span(), unchecked("destructured-local")));
                        env.push(local);
                    }
                }
                for (b, v) in dest {
                    frames.push(BindingFrame::Let {
                        binder: b,
                        value: v,
                    });
                }
                continue;
            }
            let lowered_init = self.lower(init, env, depth);
            let before_env = env.len();
            let mut dest = Vec::new();
            if !self.push_destructure(binder, lowered_init, env, &mut dest, depth) {
                env.truncate(before_env);
                dest.clear();
                let mut fallback_names = Vec::new();
                if self
                    .binding_names(binder, &mut fallback_names, depth)
                    .is_none()
                {
                    env.truncate(start);
                    return unchecked("unsupported-destructuring");
                }
                frames.push(BindingFrame::Let {
                    binder: synthetic_span(),
                    value: self.lower(init, env, depth),
                });
                env.push("");
                for local in fallback_names {
                    frames.push(BindingFrame::Let {
                        binder: synthetic_span(),
                        value: unchecked("destructured-local"),
                    });
                    env.push(local);
                }
            } else {
                for (b, v) in dest {
                    frames.push(BindingFrame::Let {
                        binder: b,
                        value: v,
                    });
                }
            }
        }
        let body = self.body(body, env, depth);
        env.truncate(start);
        fold_frames(frames, body)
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
        if has_conditional_child(&param_nodes) {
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
            && let Some(Some(schema)) = self.malli_schemas.get(name).copied()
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
        if !rem.is_empty() || has_conditional_child(&entries) {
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

fn fold_frames(frames: Vec<BindingFrame>, body: Expr) -> Expr {
    frames
        .into_iter()
        .rev()
        .fold(body, |body, frame| match frame {
            BindingFrame::Let { binder, value } => Expr::LetE {
                binder,
                value: Box::new(value),
                body: Box::new(body),
            },
            BindingFrame::AssumeCall(call) => call.wrap(body),
        })
}

fn seq_exprs(exprs: Vec<Expr>) -> Expr {
    let mut iter = exprs.into_iter().rev();
    let tail = iter.next().unwrap_or(Expr::Nil);
    iter.fold(tail, |rest, first| Expr::Seq {
        first: Box::new(first),
        rest: Box::new(rest),
    })
}

fn lower_numeric_exprs(name: &str, operator: Span, mut exprs: Vec<Expr>) -> Expr {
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
    match exprs.len() {
        0 if matches!(name, "+" | "*") => identity,
        0 => arity(name, 0),
        1 if name == "-" => number(op, identity, exprs.pop().unwrap()),
        1 if arithmetic => Expr::NumericIdentity {
            multiply: name == "*",
            arg: Box::new(exprs.pop().unwrap()),
        },
        1 => Expr::Seq {
            first: Box::new(exprs.pop().unwrap()),
            rest: Box::new(Expr::Bool { value: true }),
        },
        2 => {
            let right = exprs.pop().unwrap();
            let left = exprs.pop().unwrap();
            number(op, left, right)
        }
        _ => {
            if arithmetic {
                let mut iter = exprs.into_iter();
                let first = iter.next().unwrap();
                return iter.fold(first, |left, right| Expr::At {
                    span: operator.clone(),
                    expr: Box::new(number(op, left, right)),
                });
            }
            let mut iter = exprs.into_iter().rev().peekable();
            let mut right = iter.next().unwrap();
            let mut result = Expr::Bool { value: true };
            while let Some(left) = iter.next() {
                let test = if iter.peek().is_none() {
                    Expr::At {
                        span: operator.clone(),
                        expr: Box::new(number(op, left.clone(), right)),
                    }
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
        }
    }
}

fn schema_vector(n: Node<'_>) -> Option<Vec<Node<'_>>> {
    (n.kind() == "vec_lit").then(|| forms(n))
}

fn parse_malli_fn_schema(text: &str, schema: Node<'_>) -> Option<ContractSpec> {
    if has_reader_conditional(&[schema]) {
        return None;
    }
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

fn parse_malli_arrow(text: &str, rest: &[Node<'_>]) -> Option<(usize, ArityContract)> {
    let rest = if rest.first().is_some_and(|n| n.kind() == "map_lit") {
        &rest[1..]
    } else {
        rest
    };
    let [args, output] = rest else {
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
    let params: Vec<Option<Ty>> = schemas.iter().map(|n| schema_type(text, *n, 0)).collect();
    let mut inputs_rev = params.clone();
    inputs_rev.reverse();
    let ret = schema_type(text, *output, 0);
    Some((
        schemas.len(),
        ArityContract {
            inputs_rev,
            params,
            ret,
        },
    ))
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
            let mut fields = Vec::with_capacity(body.len());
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
                    Some(value) => fields.push((key, is_optional, value)),
                    None => {
                        // An unknown field value means absent keys cannot be proven.
                        closed = false;
                    }
                }
            }
            let base = if closed { Ty::HmapNil } else { Ty::HmapOpen };
            Some(
                fields
                    .into_iter()
                    .rev()
                    .fold(base, |rest, (key, is_optional, value)| {
                        hmap_field(key, is_optional, value, rest)
                    }),
            )
        }
        _ => None,
    }
}

fn hmap_field(key: &str, optional: bool, value: Ty, rest: Ty) -> Ty {
    let key = key.into();
    let value = Box::new(value);
    let rest = Box::new(rest);
    if optional {
        Ty::HmapOpt { key, value, rest }
    } else {
        Ty::HmapCons { key, value, rest }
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

fn has_conditional_child(nodes: &[Node<'_>]) -> bool {
    // Even non-splicing conditionals contribute no form when no feature matches.
    // Do not assume child positions, pairing, or arity before selecting a branch.
    nodes
        .iter()
        .any(|n| matches!(n.kind(), "read_cond_lit" | "splicing_read_cond_lit"))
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

fn inspect_arguments(name: &str) -> bool {
    matches!(name, "mapv" | "reduce" | "into" | "contains?") || EAGER.contains(&name)
}

fn opaque_call(args: impl DoubleEndedIterator<Item = Expr>) -> Expr {
    args.rfold(unchecked("unsupported-call"), |rest, first| Expr::Seq {
        first: Box::new(first),
        rest: Box::new(rest),
    })
}

fn collection(op: CollectionOp, arg: Expr) -> Expr {
    Expr::Collection {
        op,
        arg: Box::new(arg),
    }
}

fn unary(name: &str, arg: Expr) -> Expr {
    use CollectionOp as C;
    use Predicate as P;
    let op = match name {
        "identity" => return arg,
        "inc" => return Expr::Inc { arg: Box::new(arg) },
        "some?" => return Expr::SomeQ { arg: Box::new(arg) },
        "nil?" => return unary("not", unary("some?", arg)),
        "not" => return Expr::NotE { arg: Box::new(arg) },
        "dec" => return number(NumericOp::Sub, arg, Expr::Int64 { value: 1 }),
        "zero?" | "pos?" | "neg?" | "empty?" => {
            let op = match name {
                "pos?" => NumericOp::Gt,
                "neg?" => NumericOp::Lt,
                _ => NumericOp::Eq,
            };
            let input = if name == "empty?" {
                collection(C::Count, arg)
            } else {
                arg
            };
            return number(op, input, Expr::Int64 { value: 0 });
        }
        "second" | "fnext" => return collection(C::First, collection(C::Next, arg)),
        "ffirst" => return collection(C::First, collection(C::First, arg)),
        "nfirst" => return collection(C::Next, collection(C::First, arg)),
        "nnext" => return collection(C::Next, collection(C::Next, arg)),
        "first" => C::First,
        "next" => C::Next,
        "rest" => C::Rest,
        "count" => C::Count,
        "last" => C::Last,
        "seq" => C::Seq,
        "vec" => C::Vec,
        _ => C::Test {
            pred: match name {
                "boolean?" => P::Boolean,
                "integer?" | "int?" | "number?" => P::Integer,
                "string?" => P::String,
                "keyword?" => P::Keyword,
                "vector?" => P::Vector,
                "map?" => P::Map,
                "seq?" => P::Seq,
                "coll?" => P::Coll,
                "sequential?" => P::Sequential,
                "true?" => P::TrueQ,
                "false?" => P::FalseQ,
                "boolean" => P::Truthy,
                _ => unreachable!(),
            },
        },
    };
    collection(op, arg)
}

fn constructor(name: &str, args: &[Expr]) -> Expr {
    if name == "hash-map" {
        let (pairs, rest) = args.as_chunks::<2>();
        if !rest.is_empty() {
            return unchecked("unpaired-map-key");
        }
        return pairs.iter().fold(Expr::EmptyMap, |map, [k, v]| {
            assoc(map, k.clone(), v.clone())
        });
    }
    if name == "list" {
        return collection(
            CollectionOp::Rest,
            Expr::VectorCons {
                value: Box::new(Expr::Nil),
                rest: Box::new(constructor("vector", args)),
            },
        );
    }
    args.iter()
        .rev()
        .fold(Expr::EmptyVector, |tail, item| Expr::VectorCons {
            value: Box::new(item.clone()),
            rest: Box::new(tail),
        })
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

pub(crate) fn clojure_string(text: &str) -> Option<String> {
    let mut inside = text
        .strip_prefix('"')?
        .strip_suffix('"')?
        .chars()
        .peekable();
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
                first @ '0'..='7' => {
                    let max_extra = if first <= '3' { 2 } else { 1 };
                    let mut code = first.to_digit(8)?;
                    for _ in 0..max_extra {
                        if let Some(&next) = inside.peek()
                            && let Some(digit) = next.to_digit(8)
                        {
                            inside.next();
                            code = code * 8 + digit;
                        } else {
                            break;
                        }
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
