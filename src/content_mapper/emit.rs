//! Virtual TypeScript text paired with its span map and diagnostic directives.

use std::ops::Range;

use super::protocol::{Directive, DirectivePolicy, FEATURES, Segment, SpanMapKind};

pub const ANY: &str = "__cljs_any";

/// Makes classic `"jsx": "react"` projects resolve JSX without `React` in scope.
pub const JSX_PRAGMA: &str = "/** @jsxRuntime automatic */\n";

/// Helpers for projected code.
///
/// - `__cljs_known` replaces a contextual type without members, which generics
///   infer from `any` items, with `any`.
/// - `__cljs_is` and `__cljs_truthy` narrow like Clojure tests. Their first
///   overloads keep `any` values from narrowing to `never` in the other branch.
pub const PRELUDE: &str = "\
declare const __cljs_any: any;
declare function __cljs_use(...args: any[]): any;
declare function __cljs_children(...args: any[]): { children: any };
declare function __cljs_known<T>(value: T): [keyof (T & {})] extends [never] ? any : T;
declare function __cljs_some<T>(value: T): T & {};
declare function __cljs_is<T>(value: unknown extends T ? T : never, ...args: any[]): boolean;
declare function __cljs_is<T>(value: T, ...args: any[]): value is T & { [key: string]: any };
declare function __cljs_truthy<T>(value: unknown extends T ? T : never): boolean;
declare function __cljs_truthy<T>(value: T): value is T extends null | undefined | false ? never : T;
type __CljsProps<C> =
  C extends (props: infer P, ...rest: any[]) => any ? P :
  C extends new (props: infer P, ...rest: any[]) => any ? P :
  { [key: string]: any };
export {};
";

/// A fragment of virtual text. Offsets are relative to the fragment and shift
/// when it is appended to another one, so fragments can be built in source
/// order and placed in virtual order.
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub text: String,
    pub segments: Vec<Segment>,
    pub directives: Vec<Directive>,
    /// The fragment has nothing to check: a literal or `__cljs_any`.
    pub inert: bool,
    /// The fragment is exactly one `__cljs_use(...)` call.
    used: bool,
}

impl Code {
    pub fn raw(text: &str) -> Self {
        let mut code = Self::default();
        code.push(text);
        code
    }

    pub fn any() -> Self {
        Self {
            inert: true,
            ..Self::raw(ANY)
        }
    }

    pub fn mapped(source: &str, text: &str, original: Range<usize>, kind: SpanMapKind) -> Self {
        let mut code = Self::default();
        code.push_mapped(source, text, original, kind);
        code
    }

    /// A literal, which is inert because it needs no checking by itself.
    pub fn literal(source: &str, text: &str, original: Range<usize>) -> Self {
        Self {
            inert: true,
            ..Self::mapped(source, text, original, SpanMapKind::Atom)
        }
    }

    pub fn push(&mut self, text: &str) {
        self.used = false;
        self.text.push_str(text);
    }

    /// Appends text generated from `original`. Identical text is always mapped
    /// as `Verbatim`; `kind` applies when the text differs.
    pub fn push_mapped(
        &mut self,
        source: &str,
        text: &str,
        original: Range<usize>,
        kind: SpanMapKind,
    ) {
        let kind = if source[original.clone()] == *text {
            SpanMapKind::Verbatim
        } else {
            kind
        };
        self.segments.push(Segment {
            virtual_start: self.text.len(),
            virtual_length: text.len(),
            original_start: original.start,
            original_length: original.len(),
            kind,
            features: FEATURES,
        });
        self.text.push_str(text);
    }

    /// Appends punctuation that gives diagnostics on the enclosing expression a
    /// source location but takes no part in hover or definition.
    pub fn push_anchor(&mut self, source: &str, text: &str, original: Range<usize>) {
        self.push_mapped(source, text, original, SpanMapKind::Atom);
        if let Some(segment) = self.segments.last_mut() {
            segment.features = 0;
        }
    }

    pub fn append(&mut self, other: Self) {
        self.used = false;
        let base = self.text.len();
        self.text.push_str(&other.text);
        self.segments
            .extend(other.segments.into_iter().map(|segment| Segment {
                virtual_start: segment.virtual_start + base,
                ..segment
            }));
        self.directives
            .extend(other.directives.into_iter().map(|directive| Directive {
                virtual_start: directive.virtual_start + base,
                virtual_end: directive.virtual_end + base,
                ..directive
            }));
    }

    pub fn append_joined(&mut self, items: impl IntoIterator<Item = Self>) {
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                self.push(", ");
            }
            self.append(item);
        }
    }

    /// Appends synthesized text whose diagnostics are ignored.
    pub fn push_ignored(&mut self, text: &str) {
        let mut code = Self::raw(text);
        code.cover(DirectivePolicy::Ignore, 0..0);
        self.append(code);
    }

    /// Covers the whole fragment with one directive. TypeScript rejects
    /// overlapping directives, so the outermost one replaces those inside.
    pub fn cover(&mut self, policy: DirectivePolicy, original: Range<usize>) {
        self.directives = vec![Directive {
            original_start: original.start,
            original_length: original.len(),
            virtual_start: 0,
            virtual_end: self.text.len(),
            policy,
        }];
    }

    pub fn has_effect(&self) -> bool {
        !self.inert || !self.directives.is_empty()
    }

    /// `__cljs_use(a, b)`: an `any` value that still checks its arguments.
    pub fn used(items: impl IntoIterator<Item = Self>) -> Self {
        let mut items: Vec<_> = items.into_iter().filter(Self::has_effect).collect();
        if items.is_empty() {
            return Self::any();
        }
        if items.len() == 1 && items[0].used {
            return items.remove(0);
        }
        let mut code = Self::raw("__cljs_use(");
        code.append_joined(items);
        code.push(")");
        code.used = true;
        code
    }

    pub fn push_statement(&mut self, code: Self) {
        if code.has_effect() {
            self.append(Self::used([code]));
            self.push("; ");
        }
    }
}

/// Rewrites a ClojureScript name the way the compiler munges it. The words are
/// those of `CHAR_MAP` in `cljs.core`. Other characters that JavaScript
/// identifiers cannot hold, which ClojureScript leaves alone, are escaped.
pub fn munge(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let word = match c {
            '-' => "_",
            '?' => "_QMARK_",
            '!' => "_BANG_",
            '*' => "_STAR_",
            '+' => "_PLUS_",
            '>' => "_GT_",
            '<' => "_LT_",
            '=' => "_EQ_",
            '%' => "_PERCENT_",
            '&' => "_AMPERSAND_",
            '/' => "_SLASH_",
            '|' => "_BAR_",
            ':' => "_COLON_",
            '#' => "_SHARP_",
            '\'' => "_SINGLEQUOTE_",
            '"' => "_DOUBLEQUOTE_",
            '~' => "_TILDE_",
            '@' => "_CIRCA_",
            '^' => "_CARET_",
            '{' => "_LBRACE_",
            '}' => "_RBRACE_",
            '[' => "_LBRACK_",
            ']' => "_RBRACK_",
            '\\' => "_BSLASH_",
            c if c == '_' || c == '$' || c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            c if !c.is_ascii() && c.is_alphabetic() => {
                out.push(c);
                continue;
            }
            c => {
                out.push_str(&format!("_u{:X}_", c as u32));
                continue;
            }
        };
        out.push_str(word);
    }
    out
}

/// The JavaScript name of a ClojureScript var, where the compiler also appends
/// `$` to its own list of reserved words (`js-reserved` in `cljs.analyzer`).
pub fn var_name(name: &str) -> String {
    let mut ident = munge(name);
    if matches!(
        ident.as_str(),
        "arguments"
            | "abstract"
            | "await"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "constructor"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "function"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "int"
            | "interface"
            | "let"
            | "long"
            | "methods"
            | "native"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "short"
            | "static"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "volatile"
            | "while"
            | "with"
            | "yield"
    ) {
        ident.push('$');
    }
    ident
}

/// A munged name that is safe to declare in a strict-mode ES module.
pub fn binding_name(name: &str) -> String {
    let mut ident = munge(name);
    if is_reserved(&ident) {
        ident.push('$');
    }
    ident
}

pub fn is_reserved(ident: &str) -> bool {
    matches!(
        ident,
        "arguments"
            | "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "eval"
            | "export"
            | "exports"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "globalThis"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "interface"
            | "let"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "require"
            | "return"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "undefined"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    )
}

/// Reagent's conversion of a prop key to a React prop name.
pub fn prop_name(key: &str) -> String {
    match key {
        "class" => return "className".to_owned(),
        "for" => return "htmlFor".to_owned(),
        "charset" => return "charSet".to_owned(),
        _ => {}
    }
    let mut parts = key.split('-');
    let first = parts.next().unwrap_or_default();
    if matches!(first, "aria" | "data") {
        return key.to_owned();
    }
    let mut out = first.to_owned();
    for part in parts {
        let mut chars = part.chars();
        out.extend(chars.next().into_iter().flat_map(char::to_uppercase));
        out.push_str(chars.as_str());
    }
    out
}

/// A property key for an object literal.
pub fn object_key(name: &str) -> String {
    if !name.is_empty() && munge(name) == name && !name.starts_with(|c: char| c.is_ascii_digit()) {
        name.to_owned()
    } else {
        quote(name)
    }
}

/// A JSX attribute name. JSX has no quoted form, so other characters are munged.
pub fn attribute_name(name: &str) -> String {
    let munged: Vec<_> = name.split('-').map(munge).collect();
    munged.join("-")
}

pub fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Converts a Clojure numeric literal to a JavaScript one. ClojureScript reads
/// ratios as doubles and ignores the `N` and `M` suffixes.
pub fn number(text: &str) -> Option<String> {
    let (sign, digits) = match text.as_bytes().first()? {
        b'-' => ("-", &text[1..]),
        b'+' => ("", &text[1..]),
        _ => ("", text),
    };
    let radix = |digits: &str, radix: u32| {
        digits
            .chars()
            .try_fold(0.0, |value, c| {
                Some(value * f64::from(radix) + f64::from(c.to_digit(radix)?))
            })
            .filter(|value: &f64| value.is_finite())
            .map(|value| value.to_string())
    };
    let magnitude = if let Some((numerator, denominator)) = digits.split_once('/') {
        return Some(format!(
            "({sign}{} / {})",
            decimal(numerator),
            decimal(denominator)
        ));
    } else if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        format!("{}{}", &digits[..2], hex.trim_end_matches('N'))
    } else if let Some((base, digits)) = digits.split_once(['r', 'R']) {
        let base = base.parse().ok().filter(|base| (2..=36).contains(base))?;
        radix(digits, base)?
    } else {
        let digits = digits.trim_end_matches(['N', 'M']);
        let octal = digits.len() > 1
            && digits.starts_with('0')
            && digits.bytes().all(|b| matches!(b, b'0'..=b'7'));
        if octal {
            radix(digits, 8)?
        } else {
            decimal(digits)
        }
    };
    Some(format!("{sign}{magnitude}"))
}

/// Drops the leading zeros that JavaScript would read as a legacy octal prefix.
fn decimal(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        trimmed.to_owned()
    } else {
        format!("0{trimmed}")
    }
}
