//! Projection of ClojureScript forms to virtual TypeScript.
//!
//! Forms with a TypeScript counterpart keep their types. Every other form
//! becomes `__cljs_use(...)` over its subforms, which has type `any` but still
//! checks interop nested inside it.

use std::collections::HashSet;
use std::ops::Range;

use tree_sitter::Node;

use super::cljs::{self, Facts, Library, Macros, Symbol, simple_keyword, symbol, values};
use super::emit::{
    ANY, Code, JSX_PRAGMA, PRELUDE, attribute_name, binding_name, is_reserved, munge, number,
    object_key, prop_name, quote, var_name,
};
use super::protocol::SpanMapKind::{Alias, Atom};

/// Forms nested deeper than this only mark the imports they mention as used.
const MAX_DEPTH: usize = 100;

#[derive(Clone, Copy)]
pub struct Settings {
    /// Emit JSX rather than direct component calls.
    pub jsx: bool,
    pub reagent: bool,
    pub uix: bool,
    pub helix: bool,
    pub js_globals: bool,
}

/// Whether TypeScript can infer the parameters of a function in this position.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Contextual,
    Standalone,
}
use Position::{Contextual, Standalone};

/// A list element: a source form, or a value inserted by a threading macro.
enum Item<'a> {
    Form(Node<'a>),
    Threaded(Code),
}

struct Binding {
    name: String,
    ident: String,
    import: bool,
}

#[derive(Clone, Copy)]
enum BindingStyle {
    /// `let`: the name has the type of its value.
    Inferred,
    /// `loop`: `recur` may rebind the name to any value.
    Rebound,
    /// `for`: the value is a collection of the bound elements.
    Elements,
}

enum Parameter<'a> {
    Pattern(Node<'a>),
    /// `%1` and up in `#(...)`, or `%&` for zero.
    Argument(usize),
}

struct Parameters<'a> {
    fixed: Vec<Parameter<'a>>,
    rest: Option<Parameter<'a>>,
}

/// Props collected for one component element.
struct Props {
    library: Library,
    /// Some props come from a value the projection cannot see.
    partial: bool,
    names: Vec<String>,
    entries: Vec<Code>,
    /// Expressions to check that do not become props.
    uses: Vec<Code>,
}

impl Props {
    fn new(library: Library) -> Self {
        Self {
            library,
            partial: false,
            names: Vec::new(),
            entries: Vec::new(),
            uses: Vec::new(),
        }
    }
}

pub fn project(source: &str, root: Node<'_>, settings: Settings) -> Code {
    let (namespaces, forms): (Vec<_>, Vec<_>) = cljs::top_forms(source, root)
        .into_iter()
        .partition(|form| cljs::head(source, *form).is_some_and(|head| head.name == "ns"));
    let macros = Macros::collect(source, &namespaces, settings.uix, settings.helix);
    let mut projector = Projector {
        source,
        settings,
        facts: Facts::collect(source, root, &macros),
        macros,
        bindings: Vec::new(),
        exports: HashSet::new(),
        depth: 0,
    };
    let mut out = Code::default();
    if settings.jsx {
        out.push(JSX_PRAGMA);
    }
    out.push_ignored(PRELUDE);
    for namespace in namespaces {
        projector.imports(namespace, &mut out);
    }
    for form in &forms {
        if let Some(code) = projector.export(*form) {
            out.append(code);
            out.push("\n");
        }
    }
    for form in forms {
        projector.top_level(form, &mut out);
    }
    out
}

struct Projector<'a> {
    source: &'a str,
    settings: Settings,
    facts: Facts<'a>,
    macros: Macros<'a>,
    /// Names in scope, innermost last.
    bindings: Vec<Binding>,
    /// Module exports. Forms never refer to them, since a var has type `any`.
    exports: HashSet<String>,
    depth: usize,
}

impl<'a> Projector<'a> {
    // Names

    fn lookup(&self, name: &str) -> Option<&Binding> {
        let name = if name == "%" { "%1" } else { name };
        self.bindings
            .iter()
            .rev()
            .find(|binding| binding.name == name)
    }

    fn is_visible(&self, ident: &str) -> bool {
        self.exports.contains(ident) || self.bindings.iter().any(|binding| binding.ident == ident)
    }

    /// Declares a name under an identifier no visible binding uses. Shadowing
    /// and rebinding therefore never capture or redeclare a virtual name.
    fn declare(&mut self, name: &str, base: &str, import: bool) -> String {
        let mut ident = base.to_owned();
        let mut suffix = 1;
        while self.is_visible(&ident) {
            ident = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.bindings.push(Binding {
            name: name.to_owned(),
            ident: ident.clone(),
            import,
        });
        ident
    }

    fn scoped<T>(&mut self, build: impl FnOnce(&mut Self) -> T) -> T {
        let mark = self.bindings.len();
        let result = build(self);
        self.bindings.truncate(mark);
        result
    }

    /// Appends `.a.b` for a dotted path starting at source offset `start`.
    fn push_path(&self, code: &mut Code, path: &str, mut start: usize) -> Option<()> {
        for part in path.split('.') {
            let member = munge(part);
            if member.is_empty() || member.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            code.push(".");
            code.push_mapped(self.source, &member, start..start + part.len(), Alias);
            start += part.len() + 1;
        }
        Some(())
    }

    /// A reference to an import, a local, or an enabled JavaScript global.
    fn reference(&self, sym: &Symbol<'_>) -> Option<Code> {
        if let Some((namespace, range)) = &sym.namespace {
            if let Some(alias) = self.lookup(namespace).filter(|binding| binding.import) {
                let mut code = Code::mapped(self.source, &alias.ident, range.clone(), Alias);
                self.push_path(&mut code, sym.name, sym.range.start)?;
                return Some(code);
            }
            return (*namespace == "js" && self.settings.js_globals)
                .then(|| self.global(sym))
                .flatten();
        }
        if let Some(binding) = self.lookup(sym.name) {
            return Some(Code::mapped(
                self.source,
                &binding.ident,
                sym.range.clone(),
                Alias,
            ));
        }
        let (first, path) = sym.name.split_once('.')?;
        let binding = self.lookup(first)?;
        let start = sym.range.start;
        let mut code = Code::mapped(
            self.source,
            &binding.ident,
            start..start + first.len(),
            Alias,
        );
        self.push_path(&mut code, path, start + first.len() + 1)?;
        Some(code)
    }

    fn global(&self, sym: &Symbol<'_>) -> Option<Code> {
        let first = sym.name.split('.').next()?;
        let ident = munge(first);
        let is_operator = first.is_empty() || first.starts_with('-');
        // Every ClojureScript runtime defines these without TypeScript types.
        let is_runtime = matches!(first, "cljs" | "goog" | "COMPILED");
        if is_operator || is_runtime || (is_reserved(&ident) && ident != "undefined") {
            return None;
        }
        let start = sym.range.start;
        let mut code = Code::default();
        if self.is_visible(&ident) {
            code.push("globalThis.");
        }
        code.push_mapped(self.source, &ident, start..start + first.len(), Alias);
        if let Some((_, path)) = sym.name.split_once('.') {
            self.push_path(&mut code, path, start + first.len() + 1)?;
        }
        Some(code)
    }

    fn head(&self, form: Node<'a>) -> Option<Symbol<'a>> {
        cljs::head(self.source, form)
    }

    /// The UIx or Helix macro a symbol means, unless something in scope hides it.
    fn element_macro(&self, sym: &Symbol<'a>) -> Option<(Library, &'a str)> {
        let hidden = match &sym.namespace {
            Some((alias, _)) => self.lookup(alias).is_some(),
            None => self.lookup(sym.name).is_some() || self.facts.definitions.contains(sym.name),
        };
        self.macros.resolve(sym).filter(|_| !hidden)
    }

    /// The name of a core macro or function, unless something in scope hides it.
    /// The flag is false for a same-named binding macro of another library.
    fn core(&self, sym: &Symbol<'a>) -> Option<(&'a str, bool)> {
        match &sym.namespace {
            None => (self.lookup(sym.name).is_none() && !self.facts.definitions.contains(sym.name))
                .then_some((sym.name, true)),
            Some(("clojure.core" | "cljs.core", _)) => Some((sym.name, true)),
            Some(_) => match sym.name {
                "with-let" => Some((sym.name, true)),
                "let" | "loop" | "go-loop" | "for" | "doseq" | "fn" | "if-let" | "when-let" => {
                    Some((sym.name, false))
                }
                _ => None,
            },
        }
    }

    fn core_head(&self, form: Node<'a>) -> Option<&'a str> {
        self.core(&self.head(form)?).map(|(name, _)| name)
    }

    // Imports

    fn imports(&mut self, namespace: Node<'a>, out: &mut Code) {
        for clause in values(self.source, namespace) {
            if clause.kind() != "list_lit" {
                continue;
            }
            let specs = values(self.source, clause);
            if specs
                .first()
                .and_then(|head| simple_keyword(self.source, *head))
                != Some("require")
            {
                continue;
            }
            for spec in &specs[1..] {
                if let Some(code) = self.import(*spec) {
                    out.append(self.suppressed(*spec, code));
                    out.push("\n");
                }
            }
        }
    }

    fn import(&mut self, spec: Node<'a>) -> Option<Code> {
        let source = self.source;
        let items = match spec.kind() {
            "str_lit" => vec![spec],
            "vec_lit" => values(source, spec),
            _ => return None,
        };
        let (module, options) = items.split_first()?;
        if module.kind() != "str_lit" {
            return None;
        }
        let specifier = cljs::string(source, *module)?;
        let (path, export) = match specifier.split_once('$') {
            Some((path, export)) => (path, Some(export)),
            None => (specifier.as_str(), None),
        };
        let option = |name| {
            options
                .as_chunks::<2>()
                .0
                .iter()
                .find(|pair| simple_keyword(source, pair[0]) == Some(name))
                .map(|pair| pair[1])
        };

        let mut default = None;
        let mut star = None;
        let mut named = Vec::new();
        match export {
            None => {
                default = option("default").and_then(|name| self.import_name(name));
                let renames: Vec<_> = option("rename")
                    .map(|map| values(source, map))
                    .unwrap_or_default();
                for exported in option("refer")
                    .filter(|names| names.kind() == "vec_lit")
                    .map(|names| values(source, names))
                    .unwrap_or_default()
                {
                    let Some(sym) = symbol(source, exported) else {
                        continue;
                    };
                    let local = renames
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .find(|pair| {
                            symbol(source, pair[0]).is_some_and(|from| from.name == sym.name)
                        })
                        .map_or(exported, |pair| pair[1]);
                    if let Some(code) = self.named_import(sym.name, &sym, local) {
                        named.push(self.suppressed(exported, code));
                    }
                }
                star = option("as").and_then(|name| self.import_name(name));
            }
            Some("default") => {
                default = option("as")
                    .or_else(|| option("default"))
                    .and_then(|name| self.import_name(name));
            }
            Some(export) if !export.contains('.') => {
                if let Some(local) = option("as")
                    && let Some(sym) = symbol(source, local)
                {
                    named.extend(self.named_import(export, &sym, local));
                }
            }
            Some(_) => {}
        }

        let mut code = Code::raw("import ");
        let mut clauses = Vec::new();
        clauses.extend(default);
        let separate_star = if named.is_empty() {
            clauses.extend(star.map(|name| {
                let mut code = Code::raw("* as ");
                code.append(name);
                code
            }));
            None
        } else {
            let mut list = Code::raw("{ ");
            list.append_joined(named);
            list.push(" }");
            clauses.push(list);
            star
        };
        if !clauses.is_empty() {
            code.append_joined(clauses);
            code.push(" from ");
        }
        code.push_mapped(source, &quote(path), module.byte_range(), Atom);
        code.push(";");
        if let Some(star) = separate_star {
            // The first statement already reports an unresolved module.
            code.push(" import * as ");
            code.append(star);
            code.push(" from ");
            code.push_ignored(&quote(path));
            code.push(";");
        }
        Some(code)
    }

    fn import_name(&mut self, local: Node<'a>) -> Option<Code> {
        let sym = symbol(self.source, local)?;
        let ident = self.declare_import(sym.name);
        Some(Code::mapped(self.source, &ident, sym.range, Alias))
    }

    fn named_import(
        &mut self,
        export: &str,
        original: &Symbol<'a>,
        local: Node<'a>,
    ) -> Option<Code> {
        let local = symbol(self.source, local)?;
        let export = munge(export);
        let ident = self.declare_import(local.name);
        let mut code = Code::mapped(self.source, &export, original.range.clone(), Alias);
        if ident != export {
            code.push(" as ");
            code.push_mapped(self.source, &ident, local.range, Alias);
        }
        Some(code)
    }

    /// JSX reads a lowercase tag as an intrinsic element, so an import used as
    /// a component gets a capitalized local name.
    fn declare_import(&mut self, name: &str) -> String {
        let mut base = binding_name(name);
        if self.settings.jsx
            && self.facts.components.contains(name)
            && !base.starts_with(char::is_uppercase)
        {
            base.insert_str(0, "Cljs_");
        }
        self.declare(name, &base, true)
    }

    // Exports

    /// Declares the var a top-level form exports with `^:export`. Forms that
    /// export the same name again are skipped, as TypeScript rejects them.
    fn export(&mut self, form: Node<'a>) -> Option<Code> {
        let source = self.source;
        let head = self.head(form)?;
        if !is_definition(head.name) || head.name.ends_with("defn-") || head.name == "defmethod" {
            return None;
        }
        let items = values(source, form);
        let [_, name, tail @ ..] = &items[..] else {
            return None;
        };
        let sym = symbol(source, *name).filter(|sym| sym.namespace.is_none())?;
        let is_defn = self.core(&head) == Some(("defn", true));
        // `defn` merges attribute maps before or after its arities into the
        // metadata of the name.
        let flag = tail
            .split(|form| form.kind() == "vec_lit")
            .next()
            .unwrap_or_default()
            .iter()
            .rev()
            .filter(|form| is_defn && form.kind() == "map_lit")
            .find_map(|form| cljs::flag(source, *form, "export"))
            .or_else(|| cljs::metadata_flag(source, *name, "export"))
            .or_else(|| cljs::metadata_flag(source, form, "export"));
        if flag != Some(true) || sym.name.contains('.') {
            return None;
        }

        let external = var_name(sym.name);
        // An import may hold the name, and TypeScript cannot declare some names
        // that ClojureScript can. Exporting a renamed declaration allows both.
        let renamed =
            is_reserved(&external) || external.starts_with("__cljs_") || self.is_visible(&external);
        if !self.exports.insert(external.clone()) {
            return None;
        }
        let ident = if renamed {
            format!("__cljs_export_{external}")
        } else {
            external.clone()
        };
        let keyword = if renamed { "declare" } else { "export declare" };
        let signatures = if is_defn { self.signatures(tail) } else { None };
        let mut code = Code::default();
        for signature in signatures.unwrap_or_default() {
            code.push(if code.text.is_empty() { "" } else { "\n" });
            code.push(&format!("{keyword} function "));
            code.push_mapped(source, &ident, sym.range.clone(), Alias);
            code.append(signature);
        }
        if code.text.is_empty() {
            let value = match (head.name, tail) {
                ("def", [doc, value]) if doc.kind() == "str_lit" => Some(value),
                ("def" | "defonce", [value]) => Some(value),
                _ => None,
            };
            let ty = match value.map(Node::kind) {
                Some("str_lit" | "char_lit") => "string",
                Some("num_lit") => "number",
                Some("bool_lit") => "boolean",
                _ => "any",
            };
            code.push(&format!("{keyword} const "));
            code.push_mapped(source, &ident, sym.range.clone(), Alias);
            code.push(&format!(": {ty};"));
        }
        if renamed {
            code.push(&format!(" export {{ {ident} as "));
            code.push_mapped(source, &external, sym.range, Alias);
            code.push(" };");
        }
        Some(code)
    }

    /// One signature per arity of a `defn` tail, or `None` for other syntax.
    fn signatures(&self, tail: &[Node<'a>]) -> Option<Vec<Code>> {
        if let Some(params) = tail.iter().find(|form| form.kind() == "vec_lit") {
            return Some(vec![self.signature(*params)?]);
        }
        tail.iter()
            .filter(|form| !matches!(form.kind(), "str_lit" | "map_lit"))
            .map(|form| self.signature(self.arity_parts(*form)?.0))
            .collect()
    }

    /// `(a: any, ...rest: any[]): any;` for a parameter vector. The names only
    /// document the call and locate its diagnostics.
    fn signature(&self, params: Node<'a>) -> Option<Code> {
        let mut names: Vec<String> = Vec::new();
        let mut code = Code::raw("(");
        let mut rest = false;
        for param in values(self.source, params) {
            let sym = symbol(self.source, param);
            match (&sym, param.kind()) {
                (Some(sym), _) if sym.name == "&" => {
                    rest = true;
                    continue;
                }
                (Some(_), _) | (_, "vec_lit" | "map_lit") => {}
                _ => return None,
            }
            let (base, range) = match sym {
                Some(sym) => (binding_name(sym.name), sym.range),
                None => (format!("p{}", names.len()), delimiters(param).0),
            };
            let mut name = base.clone();
            let mut suffix = 1;
            while names.contains(&name) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            code.push(if names.is_empty() { "" } else { ", " });
            code.push(if rest { "..." } else { "" });
            code.push_anchor(self.source, &name, range);
            code.push(if rest { ": any[]" } else { ": any" });
            names.push(name);
            if rest {
                break;
            }
        }
        code.push("): any;");
        Some(code)
    }

    // Statements

    fn top_level(&mut self, form: Node<'a>, out: &mut Code) {
        let mut body = Code::default();
        let definition = self.guarded(form, |this| {
            let items = values(this.source, form);
            let mut code = Code::default();
            if let Some(head) = this.head(form)
                && is_definition(head.name)
            {
                this.definition(head.name, &items[1..], &mut code);
            } else {
                let value = this.project(form, Standalone);
                code.push_statement(value);
            }
            code
        });
        body.append(definition);
        if !body.text.is_empty() || !body.directives.is_empty() {
            out.push("{ ");
            out.append(body);
            out.push("}\n");
        }
    }

    fn definition(&mut self, head: &str, args: &[Node<'a>], out: &mut Code) {
        let Some((_, rest)) = args.split_first() else {
            return;
        };
        match head {
            "defprotocol" | "definterface" => {}
            "deftype" | "defrecord" => {
                if let Some((fields, methods)) = rest.split_first() {
                    self.scoped(|this| {
                        this.destructure(*fields, out);
                        this.methods(methods, out);
                    });
                }
            }
            "defmethod" => {
                if let Some((dispatch, rest)) = rest.split_first() {
                    let dispatch = self.form(*dispatch, Standalone);
                    out.push_statement(dispatch);
                    self.arities(rest, out);
                }
            }
            "def" | "defonce" | "defmulti" => self.statements(rest, out),
            _ => self.arities(rest, out),
        }
    }

    /// Projects `docstring? attr-map? [params] body...` or a list of arities.
    fn arities(&mut self, tail: &[Node<'a>], out: &mut Code) {
        for (index, form) in tail.iter().enumerate() {
            if form.kind() == "vec_lit" {
                self.arity(*form, &tail[index + 1..], out);
                return;
            }
            if let Some((params, body)) = self.arity_parts(*form) {
                self.arity(params, &body, out);
            } else {
                let code = self.form(*form, Standalone);
                out.push_statement(code);
            }
        }
    }

    /// Splits `([params] body...)`.
    fn arity_parts(&self, form: Node<'a>) -> Option<(Node<'a>, Vec<Node<'a>>)> {
        if form.kind() != "list_lit" {
            return None;
        }
        let items = values(self.source, form);
        let (params, body) = items.split_first()?;
        (params.kind() == "vec_lit").then(|| (*params, body.to_vec()))
    }

    fn arity(&mut self, params: Node<'a>, body: &[Node<'a>], out: &mut Code) {
        self.scoped(|this| {
            out.push("{ ");
            this.destructure(params, out);
            this.statements(body, out);
            out.push("} ");
        });
    }

    /// Projects the `(name [params] body...)` forms of `reify`, `deftype` and others.
    fn methods(&mut self, forms: &[Node<'a>], out: &mut Code) {
        for form in forms {
            let items = values(self.source, *form);
            if self.head(*form).is_some()
                && items[1..].first().is_some_and(|next| {
                    next.kind() == "vec_lit" || self.arity_parts(*next).is_some()
                })
            {
                self.arities(&items[1..], out);
            } else {
                let code = self.form(*form, Standalone);
                out.push_statement(code);
            }
        }
    }

    fn statements(&mut self, forms: &[Node<'a>], out: &mut Code) {
        for form in forms {
            let code = self.form(*form, Standalone);
            out.push_statement(code);
        }
    }

    // Bindings

    fn bindings(&mut self, pairs: &[Node<'a>], style: BindingStyle, out: &mut Code) {
        for pair in pairs.as_chunks::<2>().0 {
            let (pattern, value) = (pair[0], pair[1]);
            let mut code = Code::default();
            match (style, simple_keyword(self.source, pattern)) {
                (BindingStyle::Elements, Some("let")) => {
                    let pairs = values(self.source, value);
                    self.bindings(&pairs, BindingStyle::Inferred, &mut code);
                }
                (BindingStyle::Inferred, None) if !self.is_extensible(value) => {
                    let value = self.form(value, Standalone);
                    self.bind(pattern, Some(value), &mut code);
                }
                (_, modifier) => {
                    let value = self.form(value, Standalone);
                    code.push_statement(value);
                    if modifier.is_none() {
                        self.bind(pattern, None, &mut code);
                    }
                }
            }
            let code = self.suppressed(pattern, code);
            out.append(code);
        }
    }

    /// Whether a `let` initializer says too little about the bound value: nil is
    /// a placeholder, and `set!` may add properties to new objects and functions.
    fn is_extensible(&self, value: Node<'a>) -> bool {
        matches!(value.kind(), "nil_lit" | "tagged_or_ctor_lit")
            || is_function(self.core_head(value), value)
    }

    /// Declares a binding pattern. Destructured names have type `any` because
    /// ClojureScript collections have no TypeScript type.
    fn bind(&mut self, pattern: Node<'a>, value: Option<Code>, out: &mut Code) {
        if let Some(sym) = symbol(self.source, pattern) {
            self.bind_name(sym.name, sym.range, value, out);
        } else {
            if let Some(value) = value {
                out.push_statement(value);
            }
            self.destructure(pattern, out);
        }
    }

    fn bind_name(&mut self, name: &str, range: Range<usize>, value: Option<Code>, out: &mut Code) {
        let ident = self.declare(name, &binding_name(name), false);
        out.push("const ");
        out.push_mapped(self.source, &ident, range, Alias);
        match value {
            Some(value) => {
                out.push(" = ");
                out.append(value);
            }
            None => out.push(&format!(": any = {ANY}")),
        }
        out.push(&format!("; __cljs_use({ident}); "));
    }

    fn destructure(&mut self, pattern: Node<'a>, out: &mut Code) {
        let source = self.source;
        let mut pending = vec![pattern];
        let mut expressions = Vec::new();
        while let Some(node) = pending.pop() {
            match node.kind() {
                "sym_lit" => {
                    if let Some(sym) = symbol(source, node).filter(|sym| sym.name != "&") {
                        self.bind_name(sym.name, sym.range, None, out);
                    }
                }
                "vec_lit" => pending.extend(values(source, node).into_iter().rev()),
                "map_lit" => {
                    for pair in values(source, node).as_chunks::<2>().0 {
                        match cljs::keyword(source, pair[0]) {
                            Some("keys" | "syms" | "strs") => {
                                for name in values(source, pair[1]) {
                                    if let Some(name) = name.child_by_field_name("name") {
                                        let text = cljs::text(source, name);
                                        self.bind_name(text, name.byte_range(), None, out);
                                    }
                                }
                            }
                            Some("or") => expressions.extend(
                                values(source, pair[1])
                                    .as_chunks::<2>()
                                    .0
                                    .iter()
                                    .map(|default| default[1]),
                            ),
                            Some(_) => pending.push(pair[1]),
                            None => {
                                pending.push(pair[0]);
                                expressions.push(pair[1]);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self.statements(&expressions, out);
    }

    // Expressions

    fn suppressed(&self, node: Node<'a>, mut code: Code) -> Code {
        if let Some(suppression) = self.facts.suppressions.get(&node.id()) {
            code.cover(suppression.policy, suppression.range.clone());
        }
        code
    }

    /// Bounds recursion and applies the suppression comment of `node`.
    fn guarded(&mut self, node: Node<'a>, build: impl FnOnce(&mut Self) -> Code) -> Code {
        let code = if self.depth < MAX_DEPTH {
            self.depth += 1;
            let code = build(self);
            self.depth -= 1;
            code
        } else {
            self.mentions(node)
        };
        self.suppressed(node, code)
    }

    /// Marks the bindings a form mentions as used without checking the form.
    fn mentions(&self, node: Node<'a>) -> Code {
        let mut names = Vec::new();
        cljs::walk(node, |node| {
            names.extend(
                symbol(self.source, node)
                    .and_then(|sym| self.root(&sym))
                    .map(|binding| Code::raw(&binding.ident)),
            );
        });
        Code::used(names)
    }

    /// The binding a possibly qualified or dotted symbol starts from.
    fn root(&self, sym: &Symbol<'_>) -> Option<&Binding> {
        match &sym.namespace {
            Some((namespace, _)) => self.lookup(namespace).filter(|binding| binding.import),
            None => self
                .lookup(sym.name)
                .or_else(|| self.lookup(sym.name.split('.').next()?)),
        }
    }

    fn form(&mut self, node: Node<'a>, position: Position) -> Code {
        self.guarded(node, |this| this.project(node, position))
    }

    fn item(&mut self, item: Item<'a>, position: Position) -> Code {
        match item {
            Item::Form(node) => self.form(node, position),
            Item::Threaded(code) => code,
        }
    }

    fn used(&mut self, forms: &[Node<'a>]) -> Code {
        let codes: Vec<_> = forms
            .iter()
            .map(|form| self.form(*form, Standalone))
            .collect();
        Code::used(codes)
    }

    fn project(&mut self, node: Node<'a>, position: Position) -> Code {
        if let Some(code) = self.literal(node) {
            return code;
        }
        match node.kind() {
            "nil_lit" => Code::literal(self.source, "null", node.byte_range()),
            "sym_lit" => symbol(self.source, node)
                .and_then(|sym| self.reference(&sym))
                .unwrap_or_else(Code::any),
            "list_lit" => {
                let items = values(self.source, node).into_iter().map(Item::Form);
                self.list(items.collect(), position, node)
            }
            "vec_lit" => self
                .element(node, false)
                .unwrap_or_else(|| self.used(&values(self.source, node))),
            "map_lit" | "set_lit" | "ns_map_lit" => self.used(&values(self.source, node)),
            "anon_fn_lit" => self.anonymous(node, position),
            "tagged_or_ctor_lit" => self.tagged(node),
            "derefing_lit" => {
                let value: Vec<_> = values(self.source, node);
                self.used(&value)
            }
            "syn_quoting_lit" => self.mentions(node),
            _ => Code::any(),
        }
    }

    fn literal(&self, node: Node<'a>) -> Option<Code> {
        let text = match node.kind() {
            "str_lit" | "char_lit" => quote(&cljs::string(self.source, node)?),
            "num_lit" => number(cljs::text(self.source, node))?,
            "bool_lit" => cljs::text(self.source, node).to_owned(),
            _ => return None,
        };
        Some(Code::literal(self.source, &text, node.byte_range()))
    }

    /// `#js {...}` and `#js [...]`. Other tagged literals are opaque.
    fn tagged(&mut self, node: Node<'a>) -> Code {
        let source = self.source;
        let Some(value) = values(source, node).first().copied() else {
            return Code::any();
        };
        let is_js = node
            .child_by_field_name("tag")
            .and_then(|tag| cljs::simple_symbol(source, tag))
            == Some("js");
        match value.kind() {
            "map_lit" if is_js => {
                let mut members = Vec::new();
                for pair in values(source, value).as_chunks::<2>().0 {
                    let member = if let Some(key) = cljs::static_key(source, pair[0]) {
                        let mut member = Code::default();
                        self.push_key(&mut member, &key, &object_key(&key), pair[0]);
                        member.push(": ");
                        member.append(self.form(pair[1], Contextual));
                        member
                    } else {
                        discarded_spread(self.used(pair))
                    };
                    members.push(self.suppressed(pair[0], member));
                }
                self.braced(value, ["{", "}"], members)
            }
            "vec_lit" if is_js => {
                let members: Vec<_> = values(source, value)
                    .into_iter()
                    .map(|member| self.form(member, Contextual))
                    .collect();
                let is_empty = members.is_empty();
                let mut code = self.braced(value, ["[", "]"], members);
                if is_empty {
                    // A bare `[]` receiver has the element type `never`.
                    code.push(" as any[]");
                }
                code
            }
            _ => self.used(&[value]),
        }
    }

    fn braced(&self, node: Node<'a>, [open, close]: [&str; 2], members: Vec<Code>) -> Code {
        let (start, end) = delimiters(node);
        let mut code = Code::default();
        code.push_anchor(self.source, open, start);
        code.append_joined(members);
        code.push_anchor(self.source, close, end);
        code
    }

    /// Maps an unchanged key to its name and a converted key to the whole token.
    fn push_key(&self, code: &mut Code, key: &str, emitted: &str, node: Node<'a>) {
        let name = node
            .child_by_field_name("name")
            .filter(|_| emitted == key)
            .unwrap_or(node);
        code.push_mapped(self.source, emitted, name.byte_range(), Atom);
    }

    // Lists

    fn list(&mut self, items: Vec<Item<'a>>, position: Position, node: Node<'a>) -> Code {
        let Some(Item::Form(head)) = items.first() else {
            return self.used_items(items);
        };
        let Some(sym) = symbol(self.source, *head) else {
            return self.used_items(items);
        };
        match self.element_macro(&sym) {
            Some((library, "$")) => return self.macro_element(library, items),
            // The parameters of Helix's anonymous component macro hide imports.
            Some((Library::Helix, "fnc")) => {
                let args = values(self.source, node);
                if args.len() == items.len()
                    && let Some(code) = self.function(&args[1..], Standalone, node)
                {
                    return code;
                }
            }
            _ => {}
        }
        if let Some(code) = self.interop(&sym, &items) {
            return code.build(self, items);
        }
        let Some((name, trusted)) = self.core(&sym) else {
            return self.used_items(items);
        };
        if let Some(threading) = Threading::named(name) {
            return self.thread(threading, items);
        }
        let args: Option<Vec<_>> = items[1..]
            .iter()
            .map(|item| match item {
                Item::Form(node) => Some(*node),
                Item::Threaded(_) => None,
            })
            .collect();
        if let Some(args) = args
            && let Some(code) = self.special(name, trusted, &args, position, node)
        {
            return code;
        }
        self.used_items(items)
    }

    fn used_items(&mut self, items: Vec<Item<'a>>) -> Code {
        let codes: Vec<_> = items
            .into_iter()
            .map(|item| self.item(item, Standalone))
            .collect();
        Code::used(codes)
    }

    fn interop(&self, sym: &Symbol<'a>, items: &[Item<'a>]) -> Option<Interop<'a>> {
        let name = sym.name;
        if sym.namespace.is_none() {
            match name {
                "." | ".." if items.len() > 2 => return Some(Interop::Chain(name == "..")),
                "new" => {
                    let Some(Item::Form(class)) = items.get(1) else {
                        return None;
                    };
                    let class = self.reference(&symbol(self.source, *class)?)?;
                    return Some(Interop::Construct(class, 2));
                }
                _ => {}
            }
            if name.starts_with('.') && name.len() > 1 && !name.starts_with("..") {
                if items.len() < 2 {
                    return None;
                }
                return Some(match name.strip_prefix(".-") {
                    Some(_) => Interop::Property(sym.trim(2, 0)),
                    None => Interop::Method(sym.trim(1, 0)),
                });
            }
        }
        if name.ends_with('.') && name.len() > 1 {
            return Some(Interop::Construct(self.reference(&sym.trim(0, 1))?, 1));
        }
        let callable = sym.namespace.is_some() || self.root(sym).is_some_and(|root| root.import);
        callable
            .then(|| self.reference(sym))
            .flatten()
            .map(Interop::Call)
    }

    fn arguments(&mut self, items: impl Iterator<Item = Item<'a>>) -> Code {
        let args: Vec<_> = items
            .map(|item| match item {
                // `null` alone makes generic calls such as `(useRef nil)`
                // infer a type that admits no other value.
                Item::Form(node) if node.kind() == "nil_lit" => {
                    let mut code = self.form(node, Contextual);
                    code.push(" as any");
                    code
                }
                item => self.item(item, Contextual),
            })
            .collect();
        let mut code = Code::raw("(");
        code.append_joined(args);
        code.push(")");
        code
    }

    /// `(object).name`, or nothing to check when the name has no JavaScript form.
    fn member(&self, object: Code, name: &Symbol<'_>) -> Code {
        let mut code = Code::raw("(");
        code.append(object.clone());
        code.push(")");
        match self.push_path(&mut code, name.name, name.range.start) {
            Some(()) => code,
            None => Code::used([object]),
        }
    }

    fn method(
        &mut self,
        object: Code,
        name: &Symbol<'_>,
        args: impl Iterator<Item = Item<'a>>,
    ) -> Code {
        let mut code = self.member(object, name);
        code.append(self.arguments(args));
        code
    }

    /// `(. object member args...)` and `(.. object step...)`.
    fn chain(&mut self, items: Vec<Item<'a>>, nested: bool) -> Code {
        let mut items = items.into_iter().skip(1);
        let mut code = match items.next() {
            Some(object) => self.item(object, Standalone),
            None => return Code::any(),
        };
        while let Some(step) = items.next() {
            let Item::Form(node) = step else {
                return Code::used([code, self.item(step, Standalone)]);
            };
            if let Some(sym) = cljs::symbol(self.source, node) {
                code = if sym.name.starts_with('-') && sym.name.len() > 1 {
                    self.member(code, &sym.trim(1, 0))
                } else if nested {
                    self.method(code, &sym, std::iter::empty())
                } else {
                    let args: Vec<_> = items.by_ref().collect();
                    self.method(code, &sym, args.into_iter())
                };
            } else if let Some(name) = self.head(node) {
                let args = values(self.source, node).into_iter().skip(1);
                code = self.method(code, &name, args.map(Item::Form));
            } else {
                code = Code::used([code, self.form(node, Standalone)]);
            }
            code = self.suppressed(node, code);
        }
        code
    }

    fn special(
        &mut self,
        name: &str,
        trusted: bool,
        args: &[Node<'a>],
        position: Position,
        node: Node<'a>,
    ) -> Option<Code> {
        Some(match name {
            "quote" | "var" => Code::any(),
            "comment" => {
                let codes: Vec<_> = args.iter().map(|arg| self.mentions(*arg)).collect();
                Code::used(codes)
            }
            "fn" | "fn*" => self.function(args, position, node)?,
            "let" | "let*" | "with-let" | "loop" | "loop*" | "go-loop" | "for" | "doseq"
            | "dotimes" | "when-first" => {
                let (pairs, body) = args.split_first()?;
                let style = match name {
                    "let" | "let*" | "with-let" if trusted => BindingStyle::Inferred,
                    "for" | "doseq" => BindingStyle::Elements,
                    _ => BindingStyle::Rebound,
                };
                let pairs = binding_pairs(self.source, *pairs)?;
                self.block(|this, out| {
                    this.bindings(&pairs, style, out);
                    this.used(body)
                })
            }
            "if-let" | "when-let" | "if-some" | "when-some" => {
                let (pairs, body) = args.split_first()?;
                let pairs = binding_pairs(self.source, *pairs)?;
                let [pattern, value] = pairs[..] else {
                    return None;
                };
                let (then, other) = if name.starts_with("if") {
                    body.split_at(body.len().min(1))
                } else {
                    (body, &body[..0])
                };
                let other = self.used(other);
                self.block(|this, out| {
                    let value = this.form(value, Standalone);
                    this.bind(pattern, trusted.then_some(value), out);
                    let test =
                        match symbol(this.source, pattern).and_then(|sym| this.reference(&sym)) {
                            Some(reference) if name.ends_with("some") => not_null(reference),
                            Some(reference) => truthy(reference),
                            None => Code::any(),
                        };
                    conditional(test, this.used(then), other)
                })
            }
            "if" | "if-not" | "when" | "when-not" => {
                let (test, body) = args.split_first()?;
                let (then, other) = if name.starts_with("if") {
                    body.split_at(body.len().min(1))
                } else {
                    (body, &body[..0])
                };
                let test = self.test(*test);
                let (then, other) = (self.used(then), self.used(other));
                if name.ends_with("not") {
                    conditional(test, other, then)
                } else {
                    conditional(test, then, other)
                }
            }
            "cond" => {
                let clauses: Vec<_> = args
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|clause| (self.test(clause[0]), self.used(&clause[1..])))
                    .collect();
                clauses
                    .into_iter()
                    .rev()
                    .fold(Code::any(), |other, (test, then)| {
                        conditional(test, then, other)
                    })
            }
            "and" | "or" => {
                let (last, tests) = args.split_last()?;
                let mut code = Code::default();
                for test in tests {
                    code.append(self.test(*test));
                    code.push(if name == "and" { " && " } else { " || " });
                }
                code.append(self.used(&[*last]));
                Code::used([code])
            }
            "case" => {
                let (value, clauses) = args.split_first()?;
                // Test constants are data. An odd trailing form is the default.
                let mut checked = vec![*value];
                for clause in clauses.chunks(2) {
                    checked.extend(clause.last());
                }
                self.used(&checked)
            }
            "letfn" => {
                let (functions, body) = args.split_first()?;
                let functions = binding_pairs(self.source, *functions)?;
                self.block(|this, out| {
                    for function in &functions {
                        if let Some(sym) = this.head(*function) {
                            this.bind_name(sym.name, sym.range, None, out);
                        }
                    }
                    this.methods(&functions, out);
                    this.used(body)
                })
            }
            "catch" => {
                let [_, error, body @ ..] = args else {
                    return None;
                };
                self.block(|this, out| {
                    this.bind(*error, None, out);
                    this.used(body)
                })
            }
            "reify" | "extend-type" | "extend-protocol" | "specify" | "specify!" => {
                self.block(|this, out| {
                    this.methods(args, out);
                    Code::any()
                })
            }
            "into" | "conj" | "concat" | "cons" | "apply" | "reduce" => {
                let codes: Vec<_> = args.iter().map(|arg| self.extended(*arg)).collect();
                Code::used(codes)
            }
            _ if is_definition(name) && args.first().is_some_and(|n| n.kind() == "sym_lit") => self
                .block(|this, out| {
                    this.definition(name, args, out);
                    Code::any()
                }),
            _ => return None,
        })
    }

    /// An immediately called function holding bindings. TypeScript keeps
    /// narrowing from the enclosing scope inside it.
    fn block(&mut self, build: impl FnOnce(&mut Self, &mut Code) -> Code) -> Code {
        self.scoped(|this| {
            let mut code = Code::raw("((): any => { ");
            let result = build(this, &mut code);
            code.push("return ");
            code.append(result);
            code.push("; })()");
            code
        })
    }

    /// A condition that narrows references the way Clojure truthiness does.
    fn test(&mut self, node: Node<'a>) -> Code {
        self.guarded(node, |this| {
            let args: Vec<_> = values(this.source, node).into_iter().skip(1).collect();
            match (this.core_head(node), &args[..]) {
                (Some(name @ ("and" | "or")), [first, rest @ ..]) => {
                    let mut code = Code::raw("(");
                    code.append(this.test(*first));
                    for operand in rest {
                        code.push(if name == "and" { " && " } else { " || " });
                        code.append(this.test(*operand));
                    }
                    code.push(")");
                    code
                }
                (Some("not"), [value]) => negated(this.test(*value)),
                (Some("boolean"), [value]) => this.test(*value),
                (Some("some?"), [value]) => not_null(this.form(*value, Standalone)),
                (Some("instance?"), [class, value]) => {
                    let class = this.form(*class, Standalone);
                    let value = this.form(*value, Standalone);
                    narrowed([value, class])
                }
                (
                    Some(
                        "string?" | "number?" | "boolean?" | "array?" | "object?" | "fn?" | "ifn?",
                    ),
                    [value],
                ) => narrowed([this.form(*value, Standalone)]),
                (Some("nil?"), [value]) => negated(not_null(this.form(*value, Standalone))),
                _ => truthy(this.project(node, Standalone)),
            }
        })
    }

    // Threading

    fn thread(&mut self, threading: Threading, items: Vec<Item<'a>>) -> Code {
        let mut items = items.into_iter().skip(1);
        let Some(first) = items.next() else {
            return Code::any();
        };
        let mut value = match first {
            Item::Form(node) => self.extended(node),
            Item::Threaded(code) => code,
        };
        let steps: Vec<_> = items
            .filter_map(|item| match item {
                Item::Form(node) => Some(node),
                Item::Threaded(_) => None,
            })
            .collect();
        let last = threading.last;
        match threading.kind {
            ThreadingKind::Plain => {
                for step in steps {
                    value = self.step(value, step, last);
                }
                value
            }
            ThreadingKind::Some => {
                for step in steps {
                    if value.has_effect() {
                        let mut present = Code::raw("__cljs_some(");
                        present.append(value);
                        present.push(")");
                        value = present;
                    }
                    value = self.step(value, step, last);
                }
                Code::used([value])
            }
            ThreadingKind::Cond => {
                let mut codes = vec![value];
                for clause in steps.as_chunks::<2>().0 {
                    let test = self.test(clause[0]);
                    let step = self.step(Code::any(), clause[1], last);
                    codes.push(conditional(test, step, Code::any()));
                }
                Code::used(codes)
            }
            ThreadingKind::Doto => self.block(|this, out| {
                let ident = this.declare("", "__cljs_target", false);
                out.push(&format!("const {ident} = "));
                out.append(value);
                out.push(&format!("; __cljs_use({ident}); "));
                for step in steps {
                    let code = this.step(Code::raw(&ident), step, false);
                    out.push_statement(code);
                }
                Code::raw(&ident)
            }),
            ThreadingKind::As => {
                let Some((name, steps)) = steps.split_first() else {
                    return value;
                };
                self.block(|this, out| {
                    let mut value = value;
                    for step in steps {
                        this.bind(*name, Some(value), out);
                        value = this.form(*step, Standalone);
                    }
                    Code::used([value])
                })
            }
        }
    }

    /// Inserts `value` into a threading step as its first or last argument.
    fn step(&mut self, value: Code, step: Node<'a>, last: bool) -> Code {
        if self.depth >= MAX_DEPTH {
            return Code::used([value, self.mentions(step)]);
        }
        self.guarded(step, |this| {
            let mut items: Vec<_> = if step.kind() == "list_lit" {
                values(this.source, step)
                    .into_iter()
                    .map(Item::Form)
                    .collect()
            } else {
                vec![Item::Form(step)]
            };
            let index = if last {
                items.len()
            } else {
                items.len().min(1)
            };
            items.insert(index, Item::Threaded(value));
            this.list(items, Standalone, step)
        })
    }

    // Functions

    fn function(&mut self, args: &[Node<'a>], position: Position, node: Node<'a>) -> Option<Code> {
        let (name, tail) = match args.split_first()? {
            (first, rest) if first.kind() == "sym_lit" => (Some(*first), rest),
            _ => (None, args),
        };
        let first = tail.first()?;
        if first.kind() == "vec_lit" {
            return Some(self.arrow(name, *first, &tail[1..], position, node));
        }
        let arities: Vec<_> = tail
            .iter()
            .filter_map(|form| self.arity_parts(*form))
            .collect();
        if let [(params, body)] = &arities[..] {
            return Some(self.arrow(name, *params, body, position, node));
        }
        let arrows: Vec<_> = arities
            .iter()
            .map(|(params, body)| self.arrow(name, *params, body, Standalone, node))
            .collect();
        let (open, close) = delimiters(node);
        let mut code = Code::default();
        code.push_anchor(self.source, "(", open);
        code.push("(...__cljs_args: any[]): any => ");
        code.append(Code::used(
            std::iter::once(Code::raw("__cljs_args")).chain(arrows),
        ));
        code.push_anchor(self.source, ")", close);
        Some(code)
    }

    fn arrow(
        &mut self,
        name: Option<Node<'a>>,
        params: Node<'a>,
        body: &[Node<'a>],
        position: Position,
        node: Node<'a>,
    ) -> Code {
        let mut fixed = Vec::new();
        let mut rest = None;
        let mut patterns = values(self.source, params).into_iter();
        while let Some(pattern) = patterns.next() {
            if cljs::simple_symbol(self.source, pattern) == Some("&") {
                rest = patterns.next().map(Parameter::Pattern);
                break;
            }
            fixed.push(Parameter::Pattern(pattern));
        }
        let literal = body.last().filter(|last| {
            position == Contextual
                && matches!(last.kind(), "str_lit" | "char_lit" | "num_lit" | "bool_lit")
        });
        let returns = if literal.is_some() { "" } else { ": any" };
        self.arrow_with(
            name,
            Parameters { fixed, rest },
            returns,
            position,
            node,
            |this, out| {
                let Some((last, statements)) = body.split_last() else {
                    return Code::any();
                };
                this.statements(statements, out);
                if literal.is_some() {
                    this.form(*last, Standalone)
                } else {
                    this.used(&[*last])
                }
            },
        )
    }

    fn anonymous(&mut self, node: Node<'a>, position: Position) -> Code {
        let mut count = 0;
        let mut rest = None;
        let mut pending = vec![(node, 0usize)];
        while let Some((current, syntax_quote_depth)) = pending.pop() {
            match current.kind() {
                "dis_expr" | "quoting_lit" | "var_quoting_lit" => continue,
                "anon_fn_lit" if current != node => continue,
                "syn_quoting_lit" => {
                    let children: Vec<_> = current.named_children(&mut current.walk()).collect();
                    for child in children.into_iter().rev() {
                        pending.push((child, syntax_quote_depth + 1));
                    }
                    continue;
                }
                "unquoting_lit" | "unquote_splicing_lit" => {
                    let next_depth = syntax_quote_depth.saturating_sub(1);
                    let children: Vec<_> = current.named_children(&mut current.walk()).collect();
                    for child in children.into_iter().rev() {
                        pending.push((child, next_depth));
                    }
                    continue;
                }
                "list_lit" if syntax_quote_depth == 0 => {
                    if let Some(head) = cljs::head(self.source, current)
                        && head.name == "quote"
                        && matches!(
                            head.namespace.map(|(ns, _)| ns),
                            None | Some("cljs.core" | "clojure.core")
                        )
                    {
                        continue;
                    }
                }
                _ => {}
            }
            if syntax_quote_depth == 0 {
                match cljs::simple_symbol(self.source, current) {
                    Some("%") => count = count.max(1),
                    Some("%&") => rest = Some(Parameter::Argument(0)),
                    Some(name) => {
                        if let Some(index) = name.strip_prefix('%').and_then(|n| n.parse().ok())
                            && (1..=20).contains(&index)
                        {
                            count = count.max(index);
                        }
                    }
                    None => {}
                }
            }
            let children: Vec<_> = current.named_children(&mut current.walk()).collect();
            for child in children.into_iter().rev() {
                pending.push((child, syntax_quote_depth));
            }
        }
        let params = Parameters {
            fixed: (1..=count).map(Parameter::Argument).collect(),
            rest,
        };
        self.arrow_with(None, params, ": any", position, node, |this, _| {
            let items = values(this.source, node).into_iter().map(Item::Form);
            Code::used([this.list(items.collect(), Standalone, node)])
        })
    }

    fn arrow_with(
        &mut self,
        name: Option<Node<'a>>,
        params: Parameters<'a>,
        returns: &str,
        position: Position,
        node: Node<'a>,
        body: impl FnOnce(&mut Self, &mut Code) -> Code,
    ) -> Code {
        let (open, close) = delimiters(node);
        self.scoped(|this| {
            let mut head = Code::default();
            head.push_anchor(this.source, "(", open);
            head.push("(");
            let mut block = Code::raw(" => { ");
            if let Some(name) = name {
                this.bind(name, None, &mut block);
            }
            let fixed = params.fixed.into_iter().map(|param| (param, false));
            let rest = params.rest.into_iter().map(|param| (param, true));
            for (index, (param, is_rest)) in fixed.chain(rest).enumerate() {
                if index > 0 {
                    head.push(", ");
                }
                let dots = if is_rest { "..." } else { "" };
                let ident = this.declare("", "__cljs_param", false);
                let value = if position == Contextual {
                    // An `any` callee gives the parameter no contextual type.
                    // That is not an error in the source, so ignore TS7006.
                    head.push_ignored(&format!("{dots}{ident}"));
                    format!("__cljs_known({ident})")
                } else {
                    let suffix = if is_rest { "[]" } else { "" };
                    head.push(&format!("{dots}{ident}: any{suffix}"));
                    ident
                };
                let value = Code::raw(&value);
                let value = if is_rest {
                    // A rest parameter binds a ClojureScript sequence.
                    block.push_statement(value);
                    None
                } else {
                    Some(value)
                };
                match param {
                    Parameter::Pattern(pattern) => this.bind(pattern, value, &mut block),
                    Parameter::Argument(index) => {
                        let (name, ident) = match index {
                            0 => ("%&".to_owned(), "args".to_owned()),
                            _ => (format!("%{index}"), format!("arg{index}")),
                        };
                        let ident = this.declare(&name, &ident, false);
                        block.push(&format!("const {ident} = "));
                        block.append(value.unwrap_or_else(Code::any));
                        block.push(&format!("; __cljs_use({ident}); "));
                    }
                }
            }
            head.push(")");
            head.push(returns);
            let result = body(this, &mut block);
            head.append(block);
            head.push("return ");
            head.append(result);
            head.push("; }");
            head.push_anchor(this.source, ")", close);
            head
        })
    }

    // React elements

    /// Projects a form whose collection receives more items at runtime.
    fn extended(&mut self, node: Node<'a>) -> Code {
        self.guarded(node, |this| {
            this.element(node, true)
                .unwrap_or_else(|| this.project(node, Standalone))
        })
    }

    /// `[:> Comp props? ...children]` where `Comp` is an imported component.
    fn element(&mut self, node: Node<'a>, extended: bool) -> Option<Code> {
        if !self.settings.reagent || node.kind() != "vec_lit" {
            return None;
        }
        let items = values(self.source, node);
        let [marker, component, rest @ ..] = &items[..] else {
            return None;
        };
        if simple_keyword(self.source, *marker) != Some(">") {
            return None;
        }
        let tag = self.component(*component)?;
        let extended = extended
            || cljs::has_metadata(node)
                && match rest {
                    [] => true,
                    [first] => !self.is_child(*first),
                    _ => false,
                };
        Some(self.element_with(Library::Reagent, tag, *component, rest, extended))
    }

    /// The tag of an element whose props TypeScript declares.
    fn component(&self, node: Node<'a>) -> Option<Code> {
        let sym = symbol(self.source, node)?;
        self.root(&sym)
            .filter(|binding| binding.import)
            .and_then(|_| self.reference(&sym))
    }

    /// `($ Comp props? ...children)` of UIx or Helix. DOM tags and components
    /// written in ClojureScript have no declared props, so only the forms inside
    /// their elements are checked.
    fn macro_element(&mut self, library: Library, items: Vec<Item<'a>>) -> Code {
        let Some((component, tag)) = items.get(1).and_then(|item| match item {
            Item::Form(node) => Some((*node, self.component(*node)?)),
            Item::Threaded(_) => None,
        }) else {
            return self.used_items(items);
        };
        let mut args = Vec::new();
        let mut threaded = Vec::new();
        for item in items.into_iter().skip(2) {
            match item {
                Item::Form(node) => args.push(node),
                Item::Threaded(code) => threaded.push(code),
            }
        }
        if threaded.is_empty() {
            return self.element_with(library, tag, component, &args, false);
        }
        // `->>` inserts the last child, or possibly the props of a bare element.
        threaded.push(if args.is_empty() {
            tag
        } else {
            self.element_with(library, tag, component, &args, true)
        });
        Code::used(threaded)
    }

    fn element_with(
        &mut self,
        library: Library,
        tag: Code,
        component: Node<'a>,
        args: &[Node<'a>],
        open_children: bool,
    ) -> Code {
        let mut props = Props::new(library);
        let mut children = args;
        let mut braces = (component.byte_range(), component.byte_range());
        if let Some((first, rest)) = args.split_first() {
            if first.kind() == "nil_lit" {
                children = rest;
            } else if first.kind() == "map_lit" {
                braces = delimiters(*first);
                self.props(*first, &mut props);
                children = rest;
            } else if self.is_props(library, *first) {
                props.partial = true;
                self.props(*first, &mut props);
                children = rest;
            }
        }
        let children: Vec<_> = match children {
            [render] if !open_children && is_function(self.core_head(*render), *render) => {
                vec![self.form(*render, Contextual)]
            }
            _ => children.iter().map(|child| self.child(*child)).collect(),
        };
        if self.settings.jsx {
            jsx_element(tag, props, children, open_children)
        } else {
            self.component_call(tag, props, children, open_children, braces)
        }
    }

    fn component_call(
        &self,
        tag: Code,
        props: Props,
        children: Vec<Code>,
        open_children: bool,
        braces: (Range<usize>, Range<usize>),
    ) -> Code {
        let mut members = Vec::new();
        if props.partial {
            members.push(component_props(&tag));
        }
        members.extend(props.entries);
        if props.uses.iter().any(Code::has_effect) {
            members.push(discarded_spread(Code::used(props.uses)));
        }
        if open_children {
            let mut spread = Code::raw("...");
            spread.append(unknown_children(children));
            members.push(spread);
        } else if !children.is_empty() {
            let single = children.len() == 1;
            let mut member = Code::raw(if single { "children: " } else { "children: [" });
            member.append_joined(children);
            member.push(if single { "" } else { "]" });
            members.push(member);
        }
        let mut code = tag;
        code.push("(");
        code.push_anchor(self.source, "{", braces.0);
        code.append_joined(members);
        code.push_anchor(self.source, "}", braces.1);
        code.push(")");
        code
    }

    fn child(&mut self, node: Node<'a>) -> Code {
        let code = self.form(node, Standalone);
        match node.kind() {
            "str_lit" | "char_lit" | "num_lit" | "nil_lit" => code,
            _ => Code::used([code]),
        }
    }

    /// Whether a form after the component other than a map literal may be props.
    /// The Helix macro reads only literals as props, so a call that visibly
    /// builds a map is a mistake there and still worth checking.
    fn is_props(&self, library: Library, node: Node<'a>) -> bool {
        match library {
            Library::Helix => self.builds_map(node),
            Library::Reagent | Library::Uix => !self.is_child(node),
        }
    }

    fn builds_map(&self, node: Node<'a>) -> bool {
        matches!(
            self.core_head(node),
            Some("assoc" | "dissoc" | "merge" | "cond->" | "select-keys")
        )
    }

    /// Whether the form after the component can only be a child, not props.
    fn is_child(&self, node: Node<'a>) -> bool {
        match node.kind() {
            "vec_lit" | "str_lit" | "char_lit" | "num_lit" | "bool_lit" | "kwd_lit"
            | "anon_fn_lit" => true,
            "list_lit" => {
                if let Some((_, "$")) = self.head(node).and_then(|sym| self.element_macro(&sym)) {
                    return true;
                }
                let branches_to_props = || {
                    values(self.source, node)
                        .into_iter()
                        .any(|arg| arg.kind() == "map_lit" || self.builds_map(arg))
                };
                matches!(
                    self.core_head(node),
                    Some(
                        "fn" | "fn*"
                            | "for"
                            | "when"
                            | "when-not"
                            | "when-let"
                            | "when-some"
                            | "when-first"
                            | "if"
                            | "if-not"
                            | "if-let"
                            | "if-some"
                            | "cond"
                            | "case"
                            | "str"
                            | "doall"
                            | "map"
                            | "mapv"
                            | "map-indexed"
                    )
                ) && !branches_to_props()
            }
            _ => false,
        }
    }

    /// Collects static props from a map or from a call that builds one.
    fn props(&mut self, node: Node<'a>, props: &mut Props) {
        let first_entry = props.entries.len();
        let mut unmodeled = false;
        let rest = self.guarded(node, |this| {
            let args: Vec<_> = values(this.source, node).into_iter().skip(1).collect();
            match (node.kind(), this.core_head(node), args.split_first()) {
                ("map_lit", ..) => {
                    let pairs = values(this.source, node);
                    this.prop_pairs(&pairs, props);
                }
                (_, Some("assoc"), Some((base, pairs))) => {
                    this.props(*base, props);
                    this.prop_pairs(pairs, props);
                }
                (_, Some("merge"), Some(_)) => {
                    for arg in args {
                        this.props(arg, props);
                    }
                }
                (_, Some("->"), Some((base, steps))) => {
                    this.props(*base, props);
                    for step in steps {
                        this.prop_step(*step, props);
                    }
                }
                (_, Some("cond->"), Some((base, clauses))) => {
                    this.props(*base, props);
                    for clause in clauses.as_chunks::<2>().0 {
                        let test = this.form(clause[0], Standalone);
                        props.uses.push(test);
                        this.prop_step(clause[1], props);
                    }
                }
                _ => {
                    unmodeled = true;
                    return this.project(node, Standalone);
                }
            }
            Code::default()
        });
        if unmodeled || rest.has_effect() && !rest.text.is_empty() {
            props.uses.push(rest);
        } else {
            self.suppress_entries(node, first_entry, props);
        }
    }

    /// One `assoc`, `merge` or other step of a threaded props builder.
    fn prop_step(&mut self, step: Node<'a>, props: &mut Props) {
        let first_entry = props.entries.len();
        let args: Vec<_> = values(self.source, step).into_iter().skip(1).collect();
        match self.core_head(step) {
            Some("assoc") => self.prop_pairs(&args, props),
            Some("merge") => {
                for arg in args {
                    self.props(arg, props);
                }
            }
            _ => {
                let code = self.step(Code::any(), step, false);
                props.uses.push(code);
                return;
            }
        }
        self.suppress_entries(step, first_entry, props);
    }

    /// Joins the entries added for `node` under its suppression comment.
    fn suppress_entries(&self, node: Node<'a>, first: usize, props: &mut Props) {
        if self.facts.suppressions.contains_key(&node.id()) && first < props.entries.len() {
            let separator = if self.settings.jsx { "" } else { ", " };
            let mut joined = Code::default();
            for (index, entry) in props.entries.split_off(first).into_iter().enumerate() {
                if index > 0 {
                    joined.push(separator);
                }
                joined.append(entry);
            }
            props.entries.push(self.suppressed(node, joined));
        }
    }

    fn prop_pairs(&mut self, pairs: &[Node<'a>], props: &mut Props) {
        for pair in pairs.as_chunks::<2>().0 {
            let (key_node, value) = (pair[0], pair[1]);
            if self.is_spread(props.library, key_node) {
                self.spread(key_node, value, props);
                continue;
            }
            let Some(key) = cljs::static_key(self.source, key_node) else {
                props.partial = true;
                props.uses.push(self.used(pair));
                continue;
            };
            let name = match (props.library, key.as_str()) {
                _ if key_node.kind() != "kwd_lit" => key.clone(),
                (Library::Uix, "class-id") => "classID".to_owned(),
                (Library::Uix, "item-id") => "itemID".to_owned(),
                _ => prop_name(&key),
            };
            // Only Reagent converts maps other than styles to JavaScript objects.
            let converted = props.library == Library::Reagent || name == "style";
            let Some(value) = self.prop_value(value, converted) else {
                continue;
            };
            let emitted = if self.settings.jsx {
                attribute_name(&name)
            } else {
                object_key(&name)
            };
            // A later `assoc` may legitimately replace an earlier value, which
            // JSX rejects as a duplicate. React's own `key` is not a prop.
            let is_prop = !props.names.contains(&name)
                && !emitted.is_empty()
                && !key.starts_with('-')
                && !(self.settings.jsx && emitted.starts_with(|c: char| c.is_ascii_digit()))
                && (self.settings.jsx || name != "key");
            if !is_prop {
                props.uses.push(value);
                continue;
            }
            props.names.push(name);
            let mut entry = Code::default();
            if self.settings.jsx {
                entry.push(" ");
            }
            self.push_key(&mut entry, &key, &emitted, key_node);
            entry.push(if self.settings.jsx { "={" } else { ": " });
            entry.append(value);
            if self.settings.jsx {
                entry.push("}");
            } else if key.starts_with("data-") {
                // JSX accepts undeclared `data-*` attributes. A spread gives
                // object literals the same exemption.
                let mut spread = Code::raw("...({ ");
                spread.append(entry);
                spread.push(" })");
                entry = spread;
            }
            props.entries.push(self.suppressed(key_node, entry));
        }
    }

    /// `{:& props}` in UIx, and also `{& props}` in Helix.
    fn is_spread(&self, library: Library, key: Node<'a>) -> bool {
        match library {
            Library::Reagent => false,
            Library::Uix => simple_keyword(self.source, key) == Some("&"),
            Library::Helix => {
                simple_keyword(self.source, key) == Some("&")
                    || cljs::simple_symbol(self.source, key) == Some("&")
            }
        }
    }

    /// Props spread into a map literal. UIx also takes a vector of them.
    fn spread(&mut self, key: Node<'a>, value: Node<'a>, props: &mut Props) {
        props.partial = true;
        if self.facts.suppressions.contains_key(&key.id()) {
            let code = self.used(&[value]);
            props.uses.push(self.suppressed(key, code));
        } else if props.library == Library::Uix && value.kind() == "vec_lit" {
            for value in values(self.source, value) {
                self.props(value, props);
            }
        } else {
            self.props(value, props);
        }
    }

    /// A value after its conversion to JavaScript, or `None` for nil. A map
    /// that is not `converted` reaches the component as a ClojureScript map.
    fn prop_value(&mut self, node: Node<'a>, converted: bool) -> Option<Code> {
        let source = self.source;
        match node.kind() {
            "nil_lit" => return None,
            "kwd_lit" => {
                let name = quote(cljs::keyword(source, node)?);
                let code = Code::literal(source, &name, node.byte_range());
                return Some(self.suppressed(node, code));
            }
            _ => {}
        }
        let pairs = values(source, node);
        let is_static = converted
            && node.kind() == "map_lit"
            && pairs
                .as_chunks::<2>()
                .0
                .iter()
                .all(|pair| cljs::static_key(source, pair[0]).is_some());
        if !is_static {
            return Some(self.form(node, Contextual));
        }
        Some(self.guarded(node, |this| {
            let mut members = Vec::new();
            let mut names = Vec::new();
            for pair in pairs.as_chunks::<2>().0 {
                let Some(key) = cljs::static_key(source, pair[0]) else {
                    continue;
                };
                let Some(value) = this.prop_value(pair[1], true) else {
                    continue;
                };
                let name = if pair[0].kind() == "kwd_lit" {
                    prop_name(&key)
                } else {
                    key.clone()
                };
                // React types do not declare CSS custom properties.
                if key.starts_with("--") || names.contains(&name) {
                    members.push(discarded_spread(Code::used([value])));
                    continue;
                }
                let mut member = Code::default();
                this.push_key(&mut member, &key, &object_key(&name), pair[0]);
                member.push(": ");
                member.append(value);
                members.push(this.suppressed(pair[0], member));
                names.push(name);
            }
            this.braced(node, ["{", "}"], members)
        }))
    }
}

/// A list that JavaScript interop syntax or an imported function heads.
enum Interop<'a> {
    Property(Symbol<'a>),
    Method(Symbol<'a>),
    /// The class and the number of leading items that name it.
    Construct(Code, usize),
    Call(Code),
    /// `.` or, when true, `..`.
    Chain(bool),
}

impl<'a> Interop<'a> {
    fn build(self, projector: &mut Projector<'a>, items: Vec<Item<'a>>) -> Code {
        match self {
            Self::Chain(nested) => projector.chain(items, nested),
            Self::Call(mut code) => {
                code.append(projector.arguments(items.into_iter().skip(1)));
                code
            }
            Self::Construct(class, skip) => {
                let mut code = Code::raw("new ");
                code.append(class);
                code.append(projector.arguments(items.into_iter().skip(skip)));
                code
            }
            Self::Property(name) => {
                let mut objects = items.into_iter().skip(1);
                let object = objects.next().map(|item| projector.item(item, Standalone));
                projector.member(object.unwrap_or_else(Code::any), &name)
            }
            Self::Method(name) => {
                let mut items = items.into_iter().skip(1);
                let object = items.next().map(|item| projector.item(item, Standalone));
                projector.method(object.unwrap_or_else(Code::any), &name, items)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Threading {
    kind: ThreadingKind,
    /// Insert into the last argument position rather than the first.
    last: bool,
}

#[derive(Clone, Copy)]
enum ThreadingKind {
    Plain,
    Some,
    Cond,
    Doto,
    As,
}

impl Threading {
    fn named(name: &str) -> Option<Self> {
        let (kind, last) = match name {
            "->" => (ThreadingKind::Plain, false),
            "->>" => (ThreadingKind::Plain, true),
            "some->" => (ThreadingKind::Some, false),
            "some->>" => (ThreadingKind::Some, true),
            "cond->" => (ThreadingKind::Cond, false),
            "cond->>" => (ThreadingKind::Cond, true),
            "doto" => (ThreadingKind::Doto, false),
            "as->" => (ThreadingKind::As, false),
            _ => return None,
        };
        Some(Self { kind, last })
    }
}

fn is_definition(name: &str) -> bool {
    (name.starts_with("def") && !name.starts_with("default"))
        || name.ends_with("defn")
        || name.ends_with("defn-")
}

fn is_function(head: Option<&str>, node: Node<'_>) -> bool {
    node.kind() == "anon_fn_lit" || matches!(head, Some("fn" | "fn*"))
}

fn binding_pairs<'a>(source: &str, node: Node<'a>) -> Option<Vec<Node<'a>>> {
    (node.kind() == "vec_lit").then(|| values(source, node))
}

/// The ranges of a collection's delimiters, or the whole node while one is missing.
fn delimiters(node: Node<'_>) -> (Range<usize>, Range<usize>) {
    let range = |field| {
        node.child_by_field_name(field)
            .filter(|token| !token.is_missing())
            .map_or(node.byte_range(), |token| token.byte_range())
    };
    (range("open"), range("close"))
}

fn conditional(test: Code, then: Code, other: Code) -> Code {
    if ![&test, &then, &other].into_iter().any(Code::has_effect) {
        return Code::any();
    }
    let mut code = test;
    code.inert = false;
    code.push(" ? ");
    code.append(then);
    code.push(" : ");
    code.append(other);
    Code::used([code])
}

fn truthy(value: Code) -> Code {
    if !value.has_effect() {
        return Code::any();
    }
    let mut code = Code::raw("__cljs_truthy(");
    code.append(value);
    code.push(")");
    code
}

/// A type predicate. The checked value gains members its static type lacks.
fn narrowed<const N: usize>(args: [Code; N]) -> Code {
    if !args[0].has_effect() {
        return Code::used(args);
    }
    let mut code = Code::raw("__cljs_is(");
    code.append_joined(args);
    code.push(")");
    code
}

fn not_null(value: Code) -> Code {
    if !value.has_effect() {
        return Code::any();
    }
    let mut code = Code::raw("((");
    code.append(value);
    code.push(") != null)");
    code
}

fn negated(test: Code) -> Code {
    if !test.has_effect() {
        return Code::any();
    }
    let mut code = Code::raw("!");
    code.append(test);
    code
}

/// A spread of every declared prop. The component reference already reports a
/// missing member, so the repeated one is ignored.
fn component_props(tag: &Code) -> Code {
    let mut code = Code::raw("...");
    code.push_ignored(&format!("({{}} as __CljsProps<typeof {}>)", tag.text));
    code
}

/// A spread that checks a value without contributing any property.
fn discarded_spread(value: Code) -> Code {
    let mut code = Code::raw("...(");
    code.append(value);
    code.push(", {})");
    code
}

/// Children the projection cannot count. A spread satisfies a required
/// `children` prop and is not an excess property when there is none.
fn unknown_children(children: Vec<Code>) -> Code {
    let mut code = Code::raw("__cljs_children(");
    code.append_joined(children.into_iter().filter(Code::has_effect));
    code.push(")");
    code
}

fn jsx_element(tag: Code, props: Props, children: Vec<Code>, open_children: bool) -> Code {
    let name = tag.text.clone();
    let mut code = Code::raw("<");
    if props.partial {
        let spread = component_props(&tag);
        code.append(tag);
        code.push(" {");
        code.append(spread);
        code.push("}");
    } else {
        code.append(tag);
    }
    for entry in props.entries {
        code.append(entry);
    }
    if props.uses.iter().any(Code::has_effect) {
        code.push(" {");
        code.append(discarded_spread(Code::used(props.uses)));
        code.push("}");
    }
    if open_children {
        code.push(" {...");
        code.append(unknown_children(children));
        code.push("} />");
    } else if children.is_empty() {
        code.push(" />");
    } else {
        code.push(">");
        for child in children {
            code.push("{");
            code.append(child);
            code.push("}");
        }
        code.push(&format!("</{name}>"));
    }
    code
}
