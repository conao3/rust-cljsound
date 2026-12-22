use std::io::Cursor;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::emit::{JSX_PRAGMA, PRELUDE, number, prop_name};
use super::protocol::{DirectivePolicy, OpenProjectParams, SpanMapKind, TransformResult};
use super::{MapperOptions, Project, serve};
use crate::framing;

const BUTTON: &str = r#"(ns app (:require ["ui/button" :refer [Button]]))"#;

fn project(jsx_enabled: bool) -> Project {
    Project {
        project_root: None,
        jsx_enabled,
        options: MapperOptions::default(),
    }
}

/// Transforms `source` and checks what TypeScript requires of every result.
fn run(project: &Project, source: &str) -> TransformResult {
    let result = project.transform(source).unwrap();
    let mut previous = 0;
    for segment in &result.mappings {
        let start = segment.virtual_start;
        let end = start + segment.virtual_length;
        let original = segment.original_start..segment.original_start + segment.original_length;
        assert!(previous <= start, "unordered segment {segment:?}");
        assert!(segment.virtual_length > 0, "empty segment {segment:?}");
        let emitted = result.text.get(start..end).expect("virtual bounds");
        let original = source.get(original).expect("original bounds");
        assert_eq!(
            emitted == original,
            segment.kind == SpanMapKind::Verbatim,
            "{segment:?} maps {original:?} to {emitted:?}"
        );
        previous = end;
    }
    let mut previous = 0;
    for directive in &result.diagnostic_directives.directives {
        assert!(previous <= directive.virtual_start, "overlap {directive:?}");
        assert!(
            result
                .text
                .get(directive.virtual_start..directive.virtual_end)
                .is_some()
        );
        assert!(
            source
                .get(directive.original_start..directive.original_start + directive.original_length)
                .is_some()
        );
        previous = directive.virtual_end;
    }
    result
}

/// The virtual text after the fixed header.
fn body(result: &TransformResult) -> &str {
    let (_, body) = result.text.split_once(PRELUDE).expect("prelude");
    body
}

fn tsx(source: &str) -> String {
    body(&run(&project(true), source)).to_owned()
}

fn ts(source: &str) -> String {
    body(&run(&project(false), source)).to_owned()
}

/// The projection of one form in a file that imports `Button`.
fn form(source: &str) -> String {
    let text = tsx(&format!("{BUTTON}\n{source}"));
    let (_, form) = text.split_once("\"ui/button\";\n").unwrap();
    form.to_owned()
}

#[track_caller]
fn assert_contains(text: &str, expected: &str) {
    assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
}

#[track_caller]
fn assert_missing(text: &str, unexpected: &str) {
    assert!(
        !text.contains(unexpected),
        "unexpected {unexpected:?} in:\n{text}"
    );
}

/// The `(emitted, original, kind)` of the segment emitting `emitted`.
#[track_caller]
fn mapping<'a>(result: &TransformResult, source: &'a str, emitted: &str) -> (&'a str, SpanMapKind) {
    let segment = result
        .mappings
        .iter()
        .find(|segment| {
            result.text[segment.virtual_start..segment.virtual_start + segment.virtual_length]
                == *emitted
        })
        .unwrap_or_else(|| panic!("no segment emits {emitted:?}"));
    (
        &source[segment.original_start..segment.original_start + segment.original_length],
        segment.kind,
    )
}

// Protocol

fn exchange(messages: &[Value]) -> Vec<Value> {
    let mut input = Vec::new();
    for message in messages {
        framing::write(&mut input, message).unwrap();
    }
    exchange_bytes(input)
}

fn exchange_bytes(input: Vec<u8>) -> Vec<Value> {
    let mut output = Vec::new();
    serve(Cursor::new(input), &mut output).unwrap();
    let mut output = Cursor::new(output);
    let mut responses = Vec::new();
    while let Some(response) = framing::read(&mut output).unwrap() {
        responses.push(response.unwrap());
    }
    responses
}

fn request(id: impl Into<Value>, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id.into(), "method": method, "params": params})
}

#[test]
fn initialize_negotiates_utf8_and_echoes_request_ids() {
    let params = json!({"positionEncodings": ["utf-16", "utf-8"], "locale": "ja"});
    let responses = exchange(&[
        request("api1", "initialize", params.clone()),
        request(7, "initialize", params),
    ]);
    let result = json!({"positionEncoding": "utf-8", "diagnosticSource": "cljsound"});
    assert_eq!(
        responses,
        [
            json!({"jsonrpc": "2.0", "id": "api1", "result": result}),
            json!({"jsonrpc": "2.0", "id": 7, "result": result}),
        ]
    );
}

#[test]
fn initialize_rejects_hosts_without_utf8() {
    let responses = exchange(&[
        request(1, "initialize", json!({"positionEncodings": ["utf-16"]})),
        request(2, "initialize", json!({})),
    ]);
    assert_eq!(responses[0]["error"]["code"], -32602);
    assert_eq!(responses[1]["error"]["code"], -32602);
}

#[test]
fn projects_are_kept_by_handle_until_closed() {
    let open = |handle: &str, jsx: Value| {
        request(
            handle,
            "openProject",
            json!({
                "projectHandle": handle,
                "configFileName": "/app/tsconfig.json",
                "compilerOptions": {"jsx": jsx},
            }),
        )
    };
    let transform = |id: i32, handle: &str| {
        request(
            id,
            "transform",
            json!({"projectHandle": handle, "fileName": "/app/a.cljs", "content": "(def x 1)"}),
        )
    };
    let responses = exchange(&[
        open("a", json!(4)),
        open("b", json!(0)),
        transform(1, "a"),
        transform(2, "b"),
        request(3, "closeProject", json!({"projectHandle": "a"})),
        transform(4, "a"),
        transform(5, "b"),
    ]);
    assert_eq!(responses[0]["result"], json!({}));
    assert_eq!(responses[2]["result"]["extension"], ".tsx");
    assert_eq!(responses[3]["result"]["extension"], ".ts");
    assert_eq!(
        responses[4],
        json!({"jsonrpc": "2.0", "id": 3, "result": null})
    );
    assert_eq!(responses[5]["error"]["code"], -32602);
    assert_eq!(responses[6]["result"]["extension"], ".ts");
}

#[test]
fn invalid_messages_get_errors_and_notifications_get_nothing() {
    let mut input = b"Content-Length: 1\r\n\r\n{".to_vec();
    for message in [
        json!({"jsonrpc": "2.0", "method": "notice"}),
        json!({"jsonrpc": "2.0", "id": 1}),
        request(2, "unknown", json!({})),
        request(3, "shutdown", Value::Null),
        json!({"jsonrpc": "2.0", "method": "exit"}),
        request(4, "shutdown", Value::Null),
    ] {
        framing::write(&mut input, &message).unwrap();
    }
    let responses = exchange_bytes(input);
    let codes: Vec<_> = responses
        .iter()
        .map(|response| (response["id"].clone(), response["error"]["code"].clone()))
        .collect();
    assert_eq!(
        codes,
        [
            (Value::Null, json!(-32700)),
            (json!(1), json!(-32600)),
            (json!(2), json!(-32601)),
            (json!(3), Value::Null),
        ]
    );
}

#[test]
fn transform_results_match_the_schema_shape() {
    let source = "; @cljsound-ts-expect-error\n(js/x)";
    let result = serde_json::to_value(run(&project(true), source)).unwrap();
    assert_eq!(result["extension"], ".tsx");
    assert_eq!(result["diagnostics"], json!([]));
    let directives = &result["diagnosticDirectives"];
    assert_eq!(
        directives["unusedExpectDirectiveDiagnostics"],
        json!([{
            "code": 2578,
            "messageText": "Unused '@cljsound-ts-expect-error' directive.",
        }])
    );
    let start = JSX_PRAGMA.len();
    let end = start + PRELUDE.len();
    assert_eq!(directives["directives"][0], json!([0, 0, start, end, 0]));
    let expect = directives["directives"][1].as_array().unwrap();
    assert_eq!(
        (&expect[0], &expect[1], &expect[4]),
        (&json!(0), &json!(27), &json!(1))
    );

    let source = "(def a (.-b (fn [c] c)))";
    let result = serde_json::to_value(run(&project(true), source)).unwrap();
    for mapping in result["mappings"].as_array().unwrap() {
        let tuple = mapping.as_array().unwrap();
        assert_eq!(tuple.len(), 6);
        assert!(tuple.iter().all(Value::is_u64));
    }
}

// Projects

fn open(value: Value) -> (Project, Value) {
    let params: OpenProjectParams = serde_json::from_value(value).unwrap();
    let (project, result) = Project::open(&params);
    (project, serde_json::to_value(result).unwrap())
}

#[test]
fn projects_record_their_root_and_jsx_setting() {
    let config = |name: &str, options: Value| {
        open(json!({"projectHandle": "h", "configFileName": name, "compilerOptions": options})).0
    };
    let project = config("/work/app/tsconfig.json", json!({"jsx": 1}));
    assert_eq!(project.project_root, Some(PathBuf::from("/work/app")));
    assert!(project.jsx_enabled);
    assert_eq!(project.options, MapperOptions::default());
    let project = config("", json!({}));
    assert_eq!(project.project_root, None);
    assert!(!project.jsx_enabled);
    assert!(!config("", json!({"jsx": 0})).jsx_enabled);
    assert!(!config("", json!({"jsx": "react-jsx"})).jsx_enabled);
    assert!(!config("", Value::Null).jsx_enabled);
}

#[test]
fn project_options_are_validated() {
    let options = |options: Value| {
        let (project, result) = open(json!({
            "projectHandle": "h",
            "configFileName": "",
            "compilerOptions": {},
            "options": options,
        }));
        (project.options, result)
    };
    let (read, result) = options(json!({"reagent": false, "jsGlobals": true}));
    assert!(!read.reagent && read.js_globals);
    assert_eq!(result, json!({}));
    assert_eq!(options(Value::Null).1, json!({}));

    let (read, result) = options(json!({"uix": false, "helix": false}));
    assert!(!read.uix && !read.helix && read.reagent);
    assert_eq!(result, json!({}));
    let (read, result) = options(json!({"uix": "yes", "helix": null}));
    assert!(read.uix && read.helix);
    for (index, name) in ["helix", "uix"].into_iter().enumerate() {
        assert_eq!(
            result["optionDiagnostics"][index],
            json!({
                "path": [name],
                "messageText": format!("Mapper option '{name}' must be a boolean."),
                "code": 1002,
            })
        );
    }

    let (read, result) = options(json!({"jsGlobals": 1, "reagnt": true}));
    assert_eq!(read, MapperOptions::default());
    assert_eq!(
        result,
        json!({"optionDiagnostics": [
            {
                "path": ["jsGlobals"],
                "messageText": "Mapper option 'jsGlobals' must be a boolean.",
                "code": 1002,
            },
            {
                "path": ["reagnt"],
                "messageText": "Unknown mapper option 'reagnt'.",
                "code": 1001,
            },
        ]})
    );
    assert_eq!(
        options(json!([])).1,
        json!({"optionDiagnostics": [{
            "path": [],
            "messageText": "Mapper options must be an object.",
            "code": 1002,
        }]})
    );
}

// Imports

#[test]
fn require_specs_become_imports() {
    for (spec, expected) in [
        (r#"["p" :refer [A B]]"#, r#"import { A, B } from "p";"#),
        (
            r#"["p" :refer [A] :rename {A LocalA}]"#,
            r#"import { A as LocalA } from "p";"#,
        ),
        (r#"["p" :default Foo]"#, r#"import Foo from "p";"#),
        (r#"["p$default" :as Foo]"#, r#"import Foo from "p";"#),
        (r#"["p$Sub" :as Foo]"#, r#"import { Sub as Foo } from "p";"#),
        (r#"["p" :as mod]"#, r#"import * as mod from "p";"#),
        (r#"["p"]"#, r#"import "p";"#),
        (r#""p""#, r#"import "p";"#),
        (
            r#"["p" :default D :refer [A]]"#,
            r#"import D, { A } from "p";"#,
        ),
        (r#"["p" :default D :as m]"#, r#"import D, * as m from "p";"#),
        (
            r#"["p" :default D :refer [A] :as m]"#,
            r#"import D, { A } from "p"; import * as m from "p";"#,
        ),
        (
            r#"["p" :refer [foo-bar delete ok?]]"#,
            r#"import { foo_bar, delete as delete$, ok_QMARK_ } from "p";"#,
        ),
        (r#"["p$a.b" :as x]"#, r#"import "p";"#),
        (r#"["p" :refer [^js A #_B]]"#, r#"import { A } from "p";"#),
    ] {
        let text = tsx(&format!("(ns app \"doc\" {{:a 1}} (:require {spec}))"));
        assert_eq!(text, format!("{expected}\n"), "{spec}");
    }
    assert_eq!(
        tsx("(ns app (:require [clojure.string :as str] [other]) (:import [goog Uri]))"),
        ""
    );
}

#[test]
fn a_repeated_module_specifier_is_not_reported_twice() {
    let source = r#"(ns app (:require ["p" :refer [A] :as m]))"#;
    let result = run(&project(true), source);
    let repeated = result.text.rfind("\"p\"").unwrap();
    assert!(
        result
            .diagnostic_directives
            .directives
            .iter()
            .any(|directive| directive.virtual_start == repeated
                && directive.policy == DirectivePolicy::Ignore)
    );
}

#[test]
fn colliding_import_names_stay_distinct() {
    let text = tsx(r#"(ns app (:require ["p" :refer [a-b a_b]])) (a-b) (a_b)"#);
    assert_contains(&text, "import { a_b, a_b as a_b_1 }");
    assert_contains(&text, "__cljs_use(a_b());");
    assert_contains(&text, "__cljs_use(a_b_1());");
}

#[test]
fn react_is_never_imported() {
    let text = tsx(&format!("{BUTTON} [:> Button]"));
    assert_missing(&text, "react");
    assert!(run(&project(true), "").text.starts_with(JSX_PRAGMA));
    assert!(run(&project(false), "").text.starts_with(PRELUDE));
}

// Reader syntax

#[test]
fn reader_conditionals_select_the_cljs_branch() {
    let text = tsx(
        r#"(ns app (:require #?(:clj [clojure.java.io :as io] :cljs ["p" :as p])
                                #?@(:cljs [["q" :as q] ["r" :as r]])))
         #?(:clj (q/clj) :cljs (p/cljs))
         #?(:clj (q/clj) :default (p/default))
         #?(:default (q/other) :cljs (p/first))
         #?(:clj (q/none))
         (p/call #?@(:cljs [1 2] :default [3]))"#,
    );
    assert_contains(&text, "import * as p from \"p\";");
    assert_contains(&text, "import * as r from \"r\";");
    assert_contains(&text, "p.cljs()");
    assert_contains(&text, "p.default()");
    assert_contains(&text, "p.first()");
    assert_contains(&text, "p.call(1, 2)");
    assert_missing(&text, "q.");
}

#[test]
fn metadata_is_not_part_of_a_form() {
    let source = format!("{BUTTON} (fn [^js e] ^{{:key id}} [:> ^:x Button {{:a (.-b e)}}])");
    let result = run(&project(true), &source);
    assert_contains(body(&result), "<Button a={(e).b} {...__cljs_children()} />");
    assert_eq!(mapping(&result, &source, "e"), ("e", SpanMapKind::Verbatim));
}

#[test]
fn discarded_quoted_and_comment_forms_are_not_checked() {
    let text = form("#_(Button 1) '(Button 2) #'Button (quote (Button 3)) (comment (Button.x 4))");
    assert_eq!(text, "{ __cljs_use(Button); }\n");
    assert_contains(&form("`(a ~(Button 1))"), "__cljs_use(Button)");
}

#[test]
fn strings_and_numbers_are_reencoded() {
    let text =
        form("(Button \"a\nb\" \"\\u00e9\\t\" \\a \\newline \\u0041 true nil :k 'q #\"re\")");
    assert_contains(
        &text,
        r#"Button("a\nb", "é\t", "a", "\n", "A", true, null as any, __cljs_any, __cljs_any, __cljs_any)"#,
    );
    for (clojure, javascript) in [
        ("1", "1"),
        ("-5", "-5"),
        ("+5", "5"),
        ("1.50", "1.50"),
        ("1e3", "1e3"),
        ("0.5M", "0.5"),
        ("1N", "1"),
        ("1/2", "(1 / 2)"),
        ("-1/02", "(-1 / 2)"),
        ("017", "15"),
        ("-017N", "-15"),
        ("09", "9"),
        ("0", "0"),
        ("00", "0"),
        ("0x1F", "0x1F"),
        ("0xfN", "0xf"),
        ("2r101", "5"),
        ("36Rz", "35"),
    ] {
        assert_eq!(number(clojure).as_deref(), Some(javascript), "{clojure}");
        assert_contains(
            &form(&format!("(Button {clojure})")),
            &format!("Button({javascript})"),
        );
    }
    assert_eq!(number("2r9"), None);
    assert_eq!(number("99r1"), None);
    assert_contains(&form("(Button 2r9)"), "Button(__cljs_any)");
}

// Scope

#[test]
fn definitions_declare_their_parameters() {
    assert_eq!(
        tsx("(defn- f \"doc\" {:a 1} [x & more] (.-a x))"),
        "{ { const x: any = __cljs_any; __cljs_use(x); \
         const more: any = __cljs_any; __cljs_use(more); \
         __cljs_use((x).a); } }\n"
    );
    let text = tsx("(defn f ([a] a) ([a b] (.x b)))");
    assert_eq!(text.matches("const a: any").count(), 2);
    assert_contains(&text, "(b).x()");
}

#[test]
fn local_names_shadow_imports() {
    for source in [
        "(defn f [Button] [:> Button {:nope 1}])",
        "(defn f [{:keys [Button]}] [:> Button {:nope 1}])",
        "(defn f [{:keys [a] Button :b}] [:> Button {:nope 1}])",
        "(defn f [{x :x :as Button}] [:> Button {:nope 1}])",
        "(defn f [[a & Button]] [:> Button {:nope 1}])",
        "(fn [Button] [:> Button {:nope 1}])",
        "(fn Button [] [:> Button {:nope 1}])",
        "(let [Button 1] [:> Button {:nope 1}])",
        "(loop [Button 1] [:> Button {:nope 1}])",
        "(for [Button xs] [:> Button {:nope 1}])",
        "(for [x xs :let [Button x]] [:> Button {:nope 1}])",
        "(doseq [Button xs] [:> Button {:nope 1}])",
        "(r/with-let [Button 1] [:> Button {:nope 1}])",
        "(when-let [Button x] [:> Button {:nope 1}])",
        "(as-> 1 Button [:> Button {:nope 1}])",
        "(letfn [(Button [] 1)] [:> Button {:nope 1}])",
        "(try 1 (catch :default Button [:> Button {:nope 1}]))",
        "(defmethod m [:a] [Button] [:> Button {:nope 1}])",
        "(deftype T [Button] P (m [_] [:> Button {:nope 1}]))",
        "(reify P (m [_ Button] [:> Button {:nope 1}]))",
        "(p/let [Button 1] [:> Button {:nope 1}])",
    ] {
        let text = form(source);
        assert_missing(&text, "<Button");
        assert_contains(&text, "Button_1");
    }
    assert_contains(&form("(let [x 1] x) [:> Button]"), "<Button />");
    assert_contains(
        &form("(if-let [Button nil] 1 [:> Button {:a 1}])"),
        "<Button a={1} />",
    );
}

#[test]
fn rebinding_reads_the_previous_value() {
    let text = tsx("(let [class (.-a js) class (.-b class) foo-bar 1 foo_bar 2] foo_bar)");
    assert_contains(&text, "const class$ = (__cljs_any).a;");
    assert_contains(&text, "const class$_1 = (class$).b;");
    assert_contains(&text, "const foo_bar_1 = 2;");
    assert_contains(&text, "return __cljs_use(foo_bar_1);");
}

#[test]
fn destructuring_defaults_follow_the_names() {
    let text = form("(let [{:keys [a ns/b] :strs [c] :or {a (Button)}} (Button 1)] b)");
    assert_contains(&text, "__cljs_use(Button(1)); const a: any = __cljs_any;");
    assert_contains(&text, "const b: any");
    assert_contains(&text, "__cljs_use(c); __cljs_use(Button());");
}

#[test]
fn mutable_and_placeholder_values_bind_as_any() {
    let text = form("(let [a nil b #js {:x 1} c (fn []) d #() e (.-x b)] e)");
    for name in ["a", "b", "c", "d"] {
        assert_contains(&text, &format!("const {name}: any = __cljs_any;"));
    }
    assert_contains(&text, "const e = (b).x;");
}

#[test]
fn unmodeled_forms_use_the_imports_they_mention() {
    assert_eq!(
        form("(defn f [o] [entry Button o])"),
        "{ { const o: any = __cljs_any; __cljs_use(o); __cljs_use(Button, o); } }\n"
    );
    for source in [
        "{:a Button}",
        "#{Button}",
        "@Button",
        "(partial Button)",
        "#inst Button",
    ] {
        assert_contains(&form(source), "__cljs_use(Button)");
    }
}

#[test]
fn a_local_definition_hides_core_names() {
    let text = form("(defn assoc [a] a) (defn f [o] [:> Button (assoc o :nope 1)])");
    assert_missing(&text, "nope");
    assert_missing(&form("(let [-> 1] (-> Button .-x))"), ").x");
}

// Reagent

#[test]
fn static_maps_are_exact_props() {
    assert_eq!(
        form(
            r#"[:> Button {:class "a" :for :b :on-press on :aria-label "c" :data-x-y 1
                            :isDisabled true :charset "u" "raw-key" 2 :gone nil}]"#
        ),
        "{ __cljs_use(<Button className={\"a\"} htmlFor={\"b\"} onPress={__cljs_any} \
         aria-label={\"c\"} data-x-y={1} isDisabled={true} charSet={\"u\"} raw-key={2} />); }\n"
    );
    assert_contains(&form("[:> Button]"), "<Button />");
    assert_contains(&form("[:> Button nil]"), "<Button />");
    assert_contains(&form("[:> Button {:ok? 1}]"), "<Button ok_QMARK_={1} />");
}

#[test]
fn prop_names_follow_reagent() {
    for (key, name) in [
        ("class", "className"),
        ("class-name", "className"),
        ("for", "htmlFor"),
        ("on-press", "onPress"),
        ("on-éa", "onÉa"),
        ("aria-label", "aria-label"),
        ("data-test-id", "data-test-id"),
        ("textValue", "textValue"),
    ] {
        assert_eq!(prop_name(key), name);
    }
}

#[test]
fn nested_prop_maps_are_converted() {
    let text = form("[:> Button {:style {:z-index 1 :font-weight :bold :--x 2 :color nil}}]");
    assert_contains(
        &text,
        r#"style={{zIndex: 1, fontWeight: "bold", ...(__cljs_any, {})}}"#,
    );
    assert_contains(&form("[:> Button {:style {k 1}}]"), "style={__cljs_any}");
}

#[test]
fn dynamic_maps_are_partial_props() {
    let spread = "<Button {...({} as __CljsProps<typeof Button>)}";
    for source in [
        "[:> Button (assoc o :on-press 1)]",
        "[:> Button (cond-> o t (assoc :on-press 1))]",
        "[:> Button (merge o {:on-press 1})]",
        "[:> Button (-> o (assoc :on-press 1))]",
        "[:> Button (assoc (merge {:on-press 1} o) k 2)]",
        "[:> Button {:on-press 1 k 2}]",
    ] {
        assert_contains(&form(source), &format!("{spread} onPress={{1}}"));
    }
    assert_contains(&form("[:> Button opts]"), &format!("{spread} />"));
    assert_contains(
        &form("(fn [o] [:> Button (assoc o :a 1 :a (.-b o))])"),
        "a={1} {...(__cljs_use(o, (o).b), {})} />",
    );
    let text = form("(fn [o] [:> Button (cond-> o (.-t o) (update :class f (.-u o)))])");
    assert_contains(&text, "(o).t");
    assert_contains(&text, "(o).u");
}

#[test]
fn children_are_projected_by_kind() {
    assert_contains(
        &form(r#"[:> Button {} "a" 1 [:b] (f) nil]"#),
        r#"<Button>{"a"}{1}{__cljs_any}{__cljs_any}{null}</Button>"#,
    );
    for child in ["[:b]", "\"a\"", "(when x 1)", "(for [x xs] x)", "(str 1)"] {
        assert_missing(&form(&format!("[:> Button {child}]")), "__CljsProps");
    }
    assert_contains(
        &form("[:> Button (if x {:a 1} {:a 2})]"),
        "__CljsProps<typeof Button>",
    );
    assert_contains(
        &form("[:> Button {} [:div [:> Button {:a 1}]]]"),
        "<Button>{__cljs_use(<Button a={1} />)}</Button>",
    );
}

#[test]
fn a_single_function_child_is_contextually_typed() {
    let text = form("[:> Button {} (fn [^js s] (.-x s))]");
    assert_contains(
        &text,
        "<Button>{((__cljs_param): any => { const s = __cljs_known(__cljs_param); \
         __cljs_use(s); return __cljs_use((s).x); })}</Button>",
    );
    assert_contains(
        &form("[:> Button {} (fn [s] s) (fn [s] s)]"),
        "__cljs_param: any",
    );
}

#[test]
fn collections_built_from_an_element_have_unknown_children() {
    for source in [
        "(into [:> Button {:a 1}] xs)",
        "(conj [:> Button {:a 1}] x)",
        "(-> [:> Button {:a 1}] (into xs))",
        "^{:key 1} [:> Button {:a 1}]",
    ] {
        assert_contains(&form(source), "<Button a={1} {...__cljs_children()} />");
    }
    assert_contains(
        &form("(into [:> Button {} (Button 1)] xs)"),
        "<Button {...__cljs_children(__cljs_use(Button(1)))} />",
    );
    assert_contains(
        &form("^{:key 1} [:> Button {} \"a\"]"),
        "<Button>{\"a\"}</Button>",
    );
}

#[test]
fn component_references_may_be_qualified_or_lowercase() {
    let text = tsx(r#"(ns app (:require ["p" :as p :refer [label Menu]]))
                      [:> p/Item {:a 1}] [:> label "x"] [:> Menu.Item "y"] [:> other {:b 1}]"#);
    assert_contains(&text, "label as Cljs_label");
    assert_contains(&text, "<p.Item a={1} />");
    assert_contains(&text, "<Cljs_label>{\"x\"}</Cljs_label>");
    assert_contains(&text, "<Menu.Item>{\"y\"}</Menu.Item>");
    assert_missing(&text, "b=");
}

#[test]
fn projects_without_jsx_call_components() {
    let element = |form: &str| {
        let text = ts(&format!("{BUTTON}{form}"));
        text.split_once('\n').unwrap().1.to_owned()
    };
    assert_eq!(
        element(r#"[:> Button {:on-press 1 :aria-label "a" :ok? 2 :data-x 3 :key 4}]"#),
        "{ __cljs_use(Button({onPress: 1, \"aria-label\": \"a\", \"ok?\": 2, \
         ...({ \"data-x\": 3 })})); }\n"
    );
    assert_contains(&element("[:> Button]"), "Button({})");
    assert_contains(&element("[:> Button \"a\"]"), "Button({children: \"a\"})");
    assert_contains(
        &element("[:> Button \"a\" 1]"),
        "Button({children: [\"a\", 1]})",
    );
    assert_contains(
        &element("(into [:> Button (assoc o :a 1)] xs)"),
        "Button({...({} as __CljsProps<typeof Button>), a: 1, ...__cljs_children()})",
    );
}

#[test]
fn the_reagent_option_disables_elements() {
    let mut project = project(true);
    project.options.reagent = false;
    let result = run(&project, &format!("{BUTTON} [:> Button {{:nope 1}}]"));
    assert_contains(body(&result), "{ __cljs_use(Button); }");
}

// UIx and Helix

const SPREAD: &str = "<Button {...({} as __CljsProps<typeof Button>)}";

/// The projection of `source` in a file that imports `Button` and requires `spec`.
fn with_library(spec: &str, source: &str) -> String {
    let text = tsx(&format!(
        "(ns app (:require [\"ui/button\" :refer [Button]] {spec}))\n{source}"
    ));
    let (_, form) = text.split_once("\"ui/button\";\n").unwrap();
    form.to_owned()
}

fn uix(source: &str) -> String {
    with_library("[uix.core :as uix :refer [$ defui]]", source)
}

fn helix(source: &str) -> String {
    with_library("[helix.core :as hx :refer [$ defnc fnc]]", source)
}

#[test]
fn element_macros_are_found_through_the_namespace_form() {
    let checked = "{ __cljs_use(<Button nope={1} />); }\n";
    let element = |head: &str| format!("({head} Button {{:nope 1}})");
    for library in ["uix.core", "helix.core"] {
        for (spec, head) in [
            ("[LIB :refer [$]]", "$"),
            ("[LIB :refer ($)]", "$"),
            ("[LIB :as ui]", "ui/$"),
            ("[LIB :refer [$] :rename {$ el}]", "el"),
            ("[LIB :refer-macros [$]]", "$"),
            ("[LIB]", "LIB/$"),
            ("LIB", "LIB/$"),
            ("#?(:cljs [LIB :refer [$]] :clj [other])", "$"),
        ] {
            let spec = spec.replace("LIB", library);
            let head = head.replace("LIB", library);
            assert_eq!(
                with_library(&spec, &element(&head)),
                checked,
                "{spec} {head}"
            );
        }
        let macros = format!(
            "(ns app (:require [\"p\" :refer [Button]]) (:require-macros [{library} :refer [$]]))"
        );
        assert_contains(&tsx(&format!("{macros} {}", element("$"))), checked);
    }
}

#[test]
fn other_dollar_names_are_not_element_macros() {
    for (spec, source) in [
        ("", "($ Button {:nope 1})"),
        ("[jayq.core :refer [$]]", "($ Button {:nope 1})"),
        ("[uix.core :as uix]", "($ Button {:nope 1})"),
        (
            "[uix.core :refer [$] :rename {$ el}]",
            "($ Button {:nope 1})",
        ),
        ("[uix.core :refer [$]]", "(uix/$ Button {:nope 1})"),
        (
            "[uix.core :refer [$]]",
            "(defn $ [a b]) ($ Button {:nope 1})",
        ),
        ("[uix.core :refer [$]]", "(fn [$] ($ Button {:nope 1}))"),
        ("[uix.core :refer [$]]", "(let [$ 1] ($ Button {:nope 1}))"),
        (
            "[uix.core :as uix]",
            "(let [uix 1] (uix/$ Button {:nope 1}))",
        ),
        (
            "[uix.core :refer [$]]",
            "(fn [Button] ($ Button {:nope 1}))",
        ),
        ("[uix.core :refer [$]]", "'($ Button {:nope 1})"),
        ("[uix.core :refer [$]]", "#_($ Button {:nope 1})"),
        ("[uix.dom :refer [$]]", "($ Button {:nope 1})"),
    ] {
        assert_missing(&with_library(spec, source), "nope");
    }
    let jquery =
        "(ns app (:require [\"p\" :refer [Button]] [\"jquery\" :as $] [uix.core :refer [$]]))";
    assert_contains(&tsx(&format!("{jquery} ($ \"div\")")), "$(\"div\")");
}

#[test]
fn uix_and_helix_options_disable_elements() {
    for library in ["uix.core", "helix.core"] {
        let source = format!(
            "(ns app (:require [\"p\" :refer [Button]] [{library} :refer [$]])) ($ Button {{:nope 1}})"
        );
        for (uix, helix) in [(false, true), (true, false)] {
            let mut project = project(true);
            (project.options.uix, project.options.helix) = (uix, helix);
            let result = run(&project, &source);
            let enabled = if library == "uix.core" { uix } else { helix };
            assert_eq!(body(&result).contains("nope"), enabled, "{library}");
            assert_contains(body(&result), "Button");
        }
    }
}

#[test]
fn elements_of_both_libraries_share_the_props_projection() {
    for library in [uix, helix] {
        for (source, expected) in [
            ("($ Button)", "<Button />"),
            ("($ Button nil)", "<Button />"),
            (
                r#"($ Button {:class "a" :for :b :on-press on :onBlur 1 :aria-label "c"
                              :data-x-y 1 :gone nil :style {:z-index 1 :color :red}})"#,
                "<Button className={\"a\"} htmlFor={\"b\"} onPress={__cljs_any} onBlur={1} \
                 aria-label={\"c\"} data-x-y={1} style={{zIndex: 1, color: \"red\"}} />",
            ),
            (
                "($ Button {} \"a\" 1 ($ Button {:a 1}))",
                "<Button>{\"a\"}{1}{__cljs_use(<Button a={1} />)}</Button>",
            ),
            (
                "($ Button ($ Button {:a 1}))",
                "<Button>{__cljs_use(<Button a={1} />)}</Button>",
            ),
            (
                "($ Button {:on-press #(.-x %)})",
                "onPress={((__cljs_param): any => { const arg1 = __cljs_known(__cljs_param);",
            ),
            (
                "($ Button {} (fn [s] (.-x s)))",
                "<Button>{((__cljs_param): any => { const s = __cljs_known(__cljs_param);",
            ),
            (
                "(->> (Button 1) ($ Button {:a 1}))",
                "__cljs_use(Button(1), <Button a={1} {...__cljs_children()} />)",
            ),
            (
                "(->> (Button 1) ($ Button))",
                "__cljs_use(Button(1), Button)",
            ),
            // Maps other than styles stay ClojureScript maps.
            (
                "($ Button {:opts {:a (Button)}})",
                "opts={__cljs_use(Button())}",
            ),
        ] {
            assert_contains(&library(source), expected);
        }
        for source in [
            "($ Button (assoc o :on-press 1))",
            "($ Button (cond-> o t (assoc :on-press 1)))",
            "($ Button (merge o {:on-press 1}))",
            "($ Button {:on-press 1 :& o})",
            "($ Button {:& o :on-press 1})",
            "($ Button {:& {:on-press 1}})",
            "($ Button {:& (assoc o :on-press 1)})",
        ] {
            assert_contains(&library(source), &format!("{SPREAD} onPress={{1}} />"));
        }
    }
}

#[test]
fn elements_without_declared_props_only_check_nested_forms() {
    for library in [uix, helix] {
        for target in [
            ":div",
            ":div#a.b",
            "\"div\"",
            ":<>",
            "my-comp",
            "other/comp",
            "(f)",
        ] {
            let source = format!(
                "(defn my-comp []) ($ {target} {{:on-clik (fn [e] (.-target e)) :a (.-b (Button))}} \
                 ($ Button {{:on-pres 1}}))"
            );
            let text = library(&source);
            assert_missing(&text, "onClik");
            assert_contains(&text, "(Button()).b");
            assert_contains(&text, "<Button onPres={1} />");
        }
    }
}

#[test]
fn uix_reads_unknown_forms_after_the_component_as_props() {
    for child in ["o", "(.register f)", "#js {:a 1}"] {
        // UIx merges a JavaScript object here into the props.
        assert_contains(&uix(&format!("($ Button {child})")), &format!("{SPREAD} "));
        // After a map literal the same form is a child.
        assert_contains(
            &uix(&format!("($ Button {{:a 1}} {child})")),
            "<Button a={1}>{",
        );
    }
    assert_contains(&uix("($ Button o)"), &format!("{SPREAD} />"));
    assert_contains(&uix("($ Button {} (when x 1))"), "<Button>{");
    assert_contains(
        &uix("($ Button {:a 1 :& [o {:b 2} (.-p Button)]})"),
        &format!("{SPREAD} a={{1}} b={{2}} {{...(__cljs_use((Button).p), {{}})}} />"),
    );
    assert_contains(
        &uix("($ Button {:class-id 1 :item-id 2})"),
        "classID={1} itemID={2}",
    );
}

#[test]
fn helix_reads_only_maps_as_props() {
    assert_contains(&helix("($ Button o)"), "<Button>{__cljs_any}</Button>");
    for source in [
        "($ Button {& o :on-press 1})",
        "($ Button {:on-press 1 & o})",
        "($ Button {& nil :on-press 1})",
    ] {
        assert_contains(&helix(source), &format!("{SPREAD} onPress={{1}} />"));
    }
    assert_contains(
        &helix("($ Button {& (.-p Button) :a 1})"),
        &format!("{SPREAD} a={{1}} {{...(__cljs_use((Button).p), {{}})}} />"),
    );
    assert_missing(
        &helix("(fnc [{:keys [Button]}] ($ Button {:nope 1}))"),
        "nope",
    );
    assert_contains(&helix("(fnc [p] {:wrap [x]} ($ Button {:a 1}))"), "a={1}");
}

#[test]
fn element_macros_name_lowercase_and_qualified_components() {
    let text = tsx(
        r#"(ns app (:require ["p" :as p :refer [label]] [uix.core :as u]))
                      (u/$ p/Item {:a 1}) (u/$ label "x")"#,
    );
    assert_contains(&text, "label as Cljs_label");
    assert_contains(&text, "<p.Item a={1} />");
    assert_contains(&text, "<Cljs_label>{\"x\"}</Cljs_label>");
}

#[test]
fn element_macros_call_components_without_jsx() {
    for library in ["uix.core", "helix.core"] {
        let text = ts(&format!(
            "(ns app (:require [\"p\" :refer [Button]] [{library} :refer [$]]))
             ($ Button {{:& o :on-press 1}} \"a\")"
        ));
        assert_contains(
            &text,
            "Button({...({} as __CljsProps<typeof Button>), onPress: 1, children: \"a\"})",
        );
    }
}

// Exports

/// The declarations emitted before the projected forms.
fn exports(source: &str) -> String {
    let text = tsx(source);
    text.lines()
        .filter(|line| line.contains("declare "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn exported_functions_declare_their_arities() {
    for (source, expected) in [
        (
            "(defn ^:export foo-bar [a b] a)",
            "export declare function foo_bar(a: any, b: any): any;",
        ),
        (
            "(defn ^:export f \"doc\" {:a 1} [])",
            "export declare function f(): any;",
        ),
        (
            "(defn ^:export f [a & rest])",
            "export declare function f(a: any, ...rest: any[]): any;",
        ),
        (
            "(defn ^:export f [{:keys [a] :as o} [b] ^js c-d & {:keys [e]}])",
            "export declare function f(p0: any, p1: any, c_d: any, ...p3: any[]): any;",
        ),
        (
            "(defn ^:export f [_ _ this class p1 [x]])",
            "export declare function f(_: any, __1: any, this$: any, class$: any, p1: any, p5: any): any;",
        ),
        (
            "(defn ^:export f [p1 [x]])",
            "export declare function f(p1: any, p1_1: any): any;",
        ),
        (
            "(defn ^:export f ([a] a) ([a b] b) ([a b & c] c) {:doc \"d\"})",
            "export declare function f(a: any): any;\n\
             export declare function f(a: any, b: any): any;\n\
             export declare function f(a: any, b: any, ...c: any[]): any;",
        ),
        ("(defn ^:export f)", "export declare const f: any;"),
        (
            "(s/defn ^:export f :- s/Int [a :- s/Int])",
            "export declare const f: any;",
        ),
        (
            "(defn ^:export f [a :- s/Int])",
            "export declare const f: any;",
        ),
        (
            "(defui ^:export app [props])",
            "export declare const app: any;",
        ),
    ] {
        assert_eq!(exports(source), expected, "{source}");
    }
}

#[test]
fn exported_values_have_literal_types() {
    for (value, ty) in [
        ("\"s\"", "string"),
        ("\\a", "string"),
        ("1/2", "number"),
        ("-1", "number"),
        ("false", "boolean"),
        ("\"doc\" 1", "number"),
        ("\"doc\" (f)", "any"),
        ("nil", "any"),
        (":k", "any"),
        ("{:a 1}", "any"),
        ("(fn [a] a)", "any"),
        ("", "any"),
    ] {
        assert_eq!(
            exports(&format!("(def ^:export my-val {value})")),
            format!("export declare const my_val: {ty};"),
            "{value}"
        );
    }
    assert_eq!(
        exports("(defonce ^:export state 1)"),
        "export declare const state: number;"
    );
}

#[test]
fn export_metadata_is_read_wherever_the_reader_accepts_it() {
    for source in [
        "(defn ^:export f [])",
        "(defn ^{:export true} f [])",
        "(defn ^{:doc \"d\" :export true} f [])",
        "(defn #^:export f [])",
        "(defn ^js ^:export f [])",
        "(defn ^:export ^js f [])",
        "^:export (defn f [])",
        "^{:export true} (defn f [])",
        "(defn f {:export true} [])",
        "(defn f \"doc\" {:export true} [])",
        "(defn f ([]) {:export true})",
        "#?(:cljs (defn ^:export f []))",
        "(defn ^:export #_g f [])",
    ] {
        assert_eq!(
            exports(source),
            "export declare function f(): any;",
            "{source}"
        );
    }
    for source in [
        "(defn f [])",
        "(defn- ^:export f [])",
        "^:export (defn- f [])",
        "(defn ^{:export false} f [])",
        "(defn ^:export f {:export false} [])",
        "(defn ^{:export \"a.b\"} f [])",
        "(defn ^:private f [])",
        "(defn f [^:export a])",
        "(defn f [a] {:export true})",
        "(defmethod ^:export f :a [])",
        "(let [] (defn ^:export f []))",
        "#?(:clj (defn ^:export f []))",
        "(comment (defn ^:export f []))",
        "(defn ^:export ns/f [])",
        "(foo ^:export f [])",
    ] {
        assert_eq!(exports(source), "", "{source}");
    }
}

#[test]
fn export_names_follow_the_clojurescript_compiler() {
    for (name, munged) in [
        ("foo-bar", "foo_bar"),
        ("ok?", "ok_QMARK_"),
        ("reset!", "reset_BANG_"),
        ("a->b", "a__GT_b"),
        ("*x*", "_STAR_x_STAR_"),
        ("a+b'", "a_PLUS_b_SINGLEQUOTE_"),
        ("<=", "_LT__EQ_"),
        ("a|b%", "a_BAR_b_PERCENT_"),
        ("default", "default$"),
        ("int", "int$"),
        ("constructor", "constructor$"),
        ("é", "é"),
    ] {
        assert_eq!(
            exports(&format!("(def ^:export {name} 1)")),
            format!("export declare const {munged}: number;")
        );
    }
}

#[test]
fn repeated_and_conflicting_exports_stay_valid() {
    assert_eq!(
        exports("(defn ^:export a-b [x]) (def ^:export a_b 1) (defn ^:export a-b [])"),
        "export declare function a_b(x: any): any;"
    );
    assert_eq!(
        exports("(def ^:export eval 1)"),
        "declare const __cljs_export_eval: number; export { __cljs_export_eval as eval };"
    );
    assert_eq!(
        exports(&format!("{BUTTON} (defn ^:export Button ([]) ([a]))")),
        "declare function __cljs_export_Button(): any;\n\
         declare function __cljs_export_Button(a: any): any; \
         export { __cljs_export_Button as Button };"
    );
}

#[test]
fn exported_bodies_are_still_checked() {
    assert_eq!(
        form("(defn ^:export view [a] [:> Button {:a (.-b a)}]) (def ^:export x (Button view))"),
        "export declare function view(a: any): any;\n\
         export declare const x: any;\n\
         { { const a: any = __cljs_any; __cljs_use(a); __cljs_use(<Button a={(a).b} />); } }\n\
         { __cljs_use(Button(__cljs_any)); }\n"
    );
    // An export hides the JavaScript global with the same name.
    let mut project = project(true);
    project.options.js_globals = true;
    let result = run(&project, "(js/fetch 1) (defn ^:export fetch [])");
    assert_contains(body(&result), "globalThis.fetch(1)");
}

#[test]
fn export_names_map_to_their_symbols() {
    let source = "(defn ^:export add-items ([a] a) ([a [b]] b))\n^:export (def total 1)";
    let result = run(&project(true), source);
    let segments: Vec<_> = result
        .mappings
        .iter()
        .take(6)
        .map(|segment| {
            (
                &result.text[segment.virtual_start..segment.virtual_start + segment.virtual_length],
                segment.original_start,
                segment.kind,
                segment.features,
            )
        })
        .collect();
    assert_eq!(
        segments,
        [
            ("add_items", 15, SpanMapKind::Alias, 9),
            ("a", 27, SpanMapKind::Verbatim, 0),
            ("add_items", 15, SpanMapKind::Alias, 9),
            ("a", 35, SpanMapKind::Verbatim, 0),
            ("p1", 37, SpanMapKind::Atom, 0),
            ("total", 60, SpanMapKind::Verbatim, 9),
        ]
    );
}

// Interop

#[test]
fn interop_forms_project_to_member_access() {
    for (source, expected) in [
        ("(.-prop o)", "(o).prop"),
        ("(.-foo-bar o)", "(o).foo_bar"),
        ("(.method o 1 \"a\")", "(o).method(1, \"a\")"),
        ("(.. o -a -b (m 1) n)", "((((o).a).b).m(1)).n()"),
        ("(. o -a)", "(o).a"),
        ("(. o m 1 2)", "(o).m(1, 2)"),
        ("(. o (m 1))", "(o).m(1)"),
        ("(Button. 1 2)", "new Button(1, 2)"),
        ("(new Button 1)", "new Button(1)"),
        ("(Button 1 o)", "Button(1, o)"),
        ("(Button/make 1)", "Button.make(1)"),
        ("(Button.make 1)", "Button.make(1)"),
        (
            "(Button #js {:a 1 \"b-c\" \"x\" :d :k})",
            "Button({a: 1, \"b-c\": \"x\", d: __cljs_any})",
        ),
        ("(Button #js [1 #js []])", "Button([1, [] as any[]])"),
        ("(-> o .-a (.b 1) (Button 2))", "Button(((o).a).b(1), 2)"),
        ("(->> o (.b 1))", "(1).b(o)"),
        ("(some-> o .-a)", "(__cljs_some(o)).a"),
        (
            "(doto o (.a 1))",
            "const __cljs_target = o; __cljs_use(__cljs_target); __cljs_use((__cljs_target).a(1));",
        ),
        (
            "(as-> o x (.-a x))",
            "const x = o; __cljs_use(x); return __cljs_use((x).a);",
        ),
    ] {
        assert_contains(&form(&format!("(defn f [o] {source})")), expected);
    }
    assert_missing(&form("(.- 1) (.-0 1) (..) (.) (.x)"), ")..");
}

#[test]
fn case_constants_are_data() {
    let text = form("(case (Button 1) (Button 2) (Button 3) Button (Button 4) (Button 5))");
    assert_eq!(
        text,
        "{ __cljs_use(Button(1), Button(3), Button(4), Button(5)); }\n"
    );
}

#[test]
fn callbacks_are_typed_by_position() {
    let typed = "((__cljs_param): any => { const arg1 = __cljs_known(__cljs_param);";
    assert_contains(&form("(Button #(.-x %))"), typed);
    assert_contains(&form("[:> Button {:on-press #(.-x %1)}]"), typed);
    assert_contains(&form("(.then p #(.-x %))"), typed);
    assert_contains(&form("(map #(.-x %) xs)"), "((__cljs_param: any): any =>");
    let text = form("(Button #(f %2 %&))");
    assert_contains(
        &text,
        "(__cljs_param, __cljs_param_1, ...__cljs_param_2): any",
    );
    assert_contains(&text, "__cljs_use(arg2, args)");
    assert_contains(&form("(Button (fn [a & b] b))"), "...__cljs_param_1");
    assert_contains(
        &form("(Button (fn ([] 1) ([a] a)))"),
        "((...__cljs_args: any[]): any => ",
    );
    assert_contains(&form("(Button (fn [] \"a\"))"), "(() => { return \"a\"; })");
    assert_contains(
        &form("(Button (fn [] nil))"),
        "((): any => { return __cljs_any; })",
    );
}

#[test]
fn contextual_parameters_ignore_missing_context() {
    let result = run(&project(true), "(.then p (fn [a] a))");
    let parameter = result.text.find("(__cljs_param)").unwrap() + 1;
    let directive = result.diagnostic_directives.directives[1];
    assert_eq!(directive.virtual_start, parameter);
    assert_eq!(directive.virtual_end, parameter + "__cljs_param".len());
    assert_eq!(directive.policy, DirectivePolicy::Ignore);
}

#[test]
fn conditions_narrow_their_branches() {
    for (source, expected) in [
        (
            "(when (.-a o) (.b (.-a o)))",
            "__cljs_truthy((o).a) ? __cljs_use(((o).a).b()) : __cljs_any",
        ),
        (
            "(if-not (.-a o) 1 (.-b o))",
            "__cljs_truthy((o).a) ? __cljs_use((o).b) : __cljs_any",
        ),
        (
            "(and (some? (.-a o)) (nil? (.-b o)) (.-c o))",
            "(((o).a) != null) && !(((o).b) != null) && __cljs_use((o).c)",
        ),
        (
            "(or (not (.-a o)) (.-b o))",
            "!__cljs_truthy((o).a) || __cljs_use((o).b)",
        ),
        (
            "(cond (.-a o) (.-b o) :else (.-c o))",
            "__cljs_truthy((o).a) ? __cljs_use((o).b) : __cljs_use(__cljs_any ? __cljs_use((o).c)",
        ),
        (
            "(when (and (instance? Button o) (.-a o)) (.-b o))",
            "(__cljs_is(o, Button) && __cljs_truthy((o).a)) ? __cljs_use((o).b)",
        ),
        (
            "(if-some [x (.-a o)] (.-b x) (.-c o))",
            "const x = (o).a; __cljs_use(x); return __cljs_use(((x) != null) ? __cljs_use((x).b) : __cljs_use((o).c))",
        ),
        (
            "(when-let [x (.-a o)] (.-b x))",
            "return __cljs_use(__cljs_truthy(x) ? __cljs_use((x).b) : __cljs_any)",
        ),
    ] {
        assert_contains(&form(&format!("(defn f [o] {source})")), expected);
    }
}

#[test]
fn js_globals_are_opt_in() {
    let source = r#"(ns app (:require ["p" :refer [Text]]))
        (.writeText js/navigator.clipboard "x") (js/fetch "u") (js/Date. 1) (js/Text. Text)
        (let [document 1] js/document.body) js/debugger js/-Infinity js/goog.DEBUG js/undefined"#;
    let text = tsx(source);
    assert_missing(&text, "navigator");
    assert_contains(&text, "(__cljs_any).writeText(\"x\")");

    let mut project = project(true);
    project.options.js_globals = true;
    let result = run(&project, source);
    let text = body(&result);
    for expected in [
        "(navigator.clipboard).writeText(\"x\")",
        "fetch(\"u\")",
        "new Date(1)",
        "new globalThis.Text(Text)",
        "globalThis.document.body",
        "__cljs_use(undefined)",
    ] {
        assert_contains(text, expected);
    }
    for unexpected in ["debugger", "Infinity", "goog"] {
        assert_missing(text, unexpected);
    }
}

// Mappings

#[test]
fn tokens_map_to_their_source() {
    let source = r#"(ns app (:require ["ui/button" :refer [Button text-area]]))
        (defn é [foo-bar] [:> Button {:on-pres "日本" :isDisabled (.-isPresed foo-bar)} "é"])"#;
    let result = run(&project(true), source);
    for (emitted, original, kind) in [
        ("\"ui/button\"", "\"ui/button\"", SpanMapKind::Verbatim),
        ("Button", "Button", SpanMapKind::Verbatim),
        ("text_area", "text-area", SpanMapKind::Alias),
        ("foo_bar", "foo-bar", SpanMapKind::Alias),
        ("onPres", ":on-pres", SpanMapKind::Atom),
        ("isDisabled", "isDisabled", SpanMapKind::Verbatim),
        ("isPresed", "isPresed", SpanMapKind::Verbatim),
        ("\"日本\"", "\"日本\"", SpanMapKind::Verbatim),
    ] {
        assert_eq!(
            mapping(&result, source, emitted),
            (original, kind),
            "{emitted}"
        );
    }
    let source = "(let [x \"a\nb\"] x)";
    let result = run(&project(true), source);
    let atom = mapping(&result, source, "\"a\\nb\"");
    assert_eq!(atom, ("\"a\nb\"", SpanMapKind::Atom));
}

#[test]
fn call_arguments_without_props_map_to_the_component() {
    let source = format!("{BUTTON}[:> Button]");
    let result = run(&project(false), &source);
    assert_eq!(
        mapping(&result, &source, "{"),
        ("Button", SpanMapKind::Atom)
    );
    let source = format!("{BUTTON}[:> Button {{}}]");
    let result = run(&project(false), &source);
    assert_eq!(mapping(&result, &source, "{"), ("{", SpanMapKind::Verbatim));
}

// Suppression

/// The virtual text and source comment of each user directive.
fn suppressions(source: &str) -> Vec<(String, String, DirectivePolicy)> {
    let source = format!("{BUTTON}\n{source}");
    let result = run(&project(true), &source);
    result
        .diagnostic_directives
        .directives
        .iter()
        .filter(|directive| directive.original_length > 0)
        .map(|directive| {
            let start = directive.original_start;
            (
                result.text[directive.virtual_start..directive.virtual_end].to_owned(),
                source[start..start + directive.original_length].to_owned(),
                directive.policy,
            )
        })
        .collect()
}

#[test]
fn suppression_comments_cover_the_next_form() {
    let ignore = "; @cljsound-ts-ignore reason";
    let covered = |source: &str| {
        let found = suppressions(source);
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        assert_eq!(found[0].1, ignore);
        assert_eq!(found[0].2, DirectivePolicy::Ignore);
        found[0].0.clone()
    };
    assert_eq!(
        covered(&format!(
            "[:div\n {ignore}\n ;; note\n [:> Button {{:a 1}}]]"
        )),
        "<Button a={1} />"
    );
    assert_eq!(
        covered(&format!("[:> Button {{:a 1\n {ignore}\n :b 2}}]")),
        " b={2}"
    );
    assert_eq!(
        covered(&format!("[:> Button {{:a\n {ignore}\n (Button) :b 2}}]")),
        "Button()"
    );
    assert_eq!(
        covered(&format!(
            "[:> Button (cond-> o t\n {ignore}\n (assoc :a 1 :b 2))]"
        )),
        " a={1} b={2}"
    );
    assert_eq!(
        covered(&format!("(-> Button\n {ignore}\n (.x 1))")),
        "(Button).x(1)"
    );
    assert_contains(
        &covered(&format!("(let [\n {ignore}\n x (.-y Button)] x)")),
        "const x = (Button).y;",
    );
    assert_contains(
        &covered(&format!("{ignore}\n(defn f [] (Button (fn [a] a)))")),
        "Button(((__cljs_param): any",
    );
    assert!(suppressions("; @cljsound-ts-ignored\n(Button)").is_empty());
    assert!(suppressions("(Button)\n; @cljsound-ts-ignore").is_empty());
}

#[test]
fn suppression_comments_cover_macro_elements() {
    let ignore = "; @cljsound-ts-ignore reason";
    for library in ["uix.core", "helix.core"] {
        let covered = |form: &str| {
            let source = format!(
                "(ns app (:require [\"p\" :refer [Button]] [{library} :refer [$]]))\n{form}"
            );
            let result = run(&project(true), &source);
            let directives = &result.diagnostic_directives.directives;
            let found: Vec<_> = directives
                .iter()
                .filter(|directive| directive.original_length > 0)
                .map(|directive| &result.text[directive.virtual_start..directive.virtual_end])
                .collect();
            assert_eq!(found.len(), 1, "{form}: {found:?}");
            found[0].to_owned()
        };
        for (form, expected) in [
            (
                format!("($ :div\n {ignore}\n ($ Button {{:a 1}}))"),
                "<Button a={1} />",
            ),
            (format!("($ Button {{:a 1\n {ignore}\n :b 2}})"), " b={2}"),
            (
                format!("($ Button {{:a 1\n {ignore}\n :& (.-b Button)}})"),
                "__cljs_use((Button).b)",
            ),
            (
                format!("($ Button (cond-> o t\n {ignore}\n (assoc :a 1 :b 2)))"),
                " a={1} b={2}",
            ),
        ] {
            assert_eq!(covered(&form), expected);
        }
        assert_contains(
            &covered(&format!(
                "{ignore}\n(defn ^:export f [] ($ Button {{:a 1}}))"
            )),
            "<Button a={1} />",
        );
    }
}

#[test]
fn expect_comments_are_kept_and_the_outermost_wins() {
    let found = suppressions("; @cljsound-ts-expect-error\n(Button)");
    assert_eq!(found[0].2, DirectivePolicy::Expect);
    let found = suppressions(";; @cljsound-ts-expect-error\n[:x\n; @cljsound-ts-ignore\n(Button)]");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].2, DirectivePolicy::Expect);
}

// Robustness

const SAMPLE: &str = r#"(ns app.é "日本"
  (:require ["ui" :as ui :refer [Button label] :rename {label Label}] #?(:cljs ["x$default" :as X])))
; @cljsound-ts-ignore
(defn view [{:keys [class on-press] :or {class "a"} :as opts} & [x]]
  (let [y (.-foo x) y (.. y -bar (baz #js {:a 1 :b #js [1/2 017]}))]
    (into [:> Button (cond-> {:class "é" :on-press #(on-press % %2 %&)} y (assoc :style {:z-index 1}))
           ; @cljsound-ts-expect-error
           (fn [^js s] (when-let [z (.-z s)] (-> z (.then (fn [a & b] "\n")) ui/go)))]
          (for [[i j] opts :when i] ^{:key i} [:> ui/Item {:id i "k" nil} "x" (Label. j)]))))
(defmethod m [:a] [_] (case x ("a" "b") (js/fetch) nil))
"#;

const ELEMENT_SAMPLE: &str = r#"(ns app.é
  (:require ["ui" :as ui :refer [Button label]] [uix.core :as uix :refer [$]]
            [helix.core :as hx :refer [$ fnc] :rename {$ el}]))
(defn ^:export view-é? "doc" {:a 1} [{:keys [class] :as opts} _ _ & [x]]
  ($ :div {:on-clik #(f %)} ; @cljsound-ts-ignore
    ($ Button (cond-> {:class "é" :& [opts {:b 1}]} x (assoc :style {:z-index 1})) (fn [^js s] (.-z s)))
    (uix/$ label {:a 1} x) (->> x (el ui/Item {& opts :c :k ; @cljsound-ts-expect-error
      :d (fnc [p] (hx/$ Button p))}))))
^{:export true} (defn eval ([a] a) ([a b & c] b))
(def ^{:export true :b 1} Button "日本" 1/2)
(defonce ^:export #_x int nil)
"#;

fn check_incomplete(sample: &str, jsx: bool) {
    let project = project(jsx);
    for (index, c) in sample.char_indices() {
        run(&project, &sample[..index]);
        let mut without = sample.to_owned();
        without.replace_range(index..index + c.len_utf8(), "");
        run(&project, &without);
    }
}

#[test]
fn incomplete_buffers_keep_valid_mappings() {
    check_incomplete(SAMPLE, true);
}

#[test]
fn incomplete_buffers_keep_valid_mappings_without_jsx() {
    check_incomplete(SAMPLE, false);
}

#[test]
fn incomplete_elements_and_exports_keep_valid_mappings() {
    check_incomplete(ELEMENT_SAMPLE, true);
}

#[test]
fn incomplete_elements_and_exports_keep_valid_mappings_without_jsx() {
    check_incomplete(ELEMENT_SAMPLE, false);
}

#[test]
fn keys_without_a_name_are_not_props() {
    let text = form("[:> Button {:a 1 : :k ; unfinished\n :b 2 \"\" 3}]");
    assert_contains(&text, " a={1} b={2} ");
    assert_missing(&text, " ={");
}

#[test]
fn elements_and_exports_combine_in_one_file() {
    let text = tsx(ELEMENT_SAMPLE);
    for expected in [
        "export declare function view_é_QMARK_(p0: any, _: any, __1: any, ...p3: any[]): any;",
        "export { __cljs_export_eval as eval };",
        "export { __cljs_export_Button as Button };",
        "export declare const int$: any;",
        "<Button {...({} as __CljsProps<typeof Button>)}",
        "<ui.Item {...({} as __CljsProps<typeof ui.Item>)}",
    ] {
        assert_contains(&text, expected);
    }
}

#[test]
fn an_unfinished_form_keeps_the_rest_of_the_file() {
    let text = tsx(&format!("{BUTTON} (Button 1) (defn f [] [:> Button {{:a"));
    assert_contains(&text, "import { Button }");
    assert_contains(&text, "Button(1)");
}

#[test]
fn deeply_nested_forms_are_bounded() {
    let depth = 5000;
    for (open, close) in [
        ("(f ", ")"),
        ("[:> Button {} ", "]"),
        ("[:> Button {:a ", "}]"),
        ("[:> Button {:a {:b ", "}}]"),
        ("[:> Button (assoc ", " :a 1)]"),
        ("(-> x ", ")"),
        ("(-> ", " (.x))"),
        ("(when (not ", ") 1)"),
        ("(let [x ", "] x)"),
        ("(fn [] ", ")"),
        ("#?(:cljs ", ")"),
    ] {
        let source = format!(
            "{BUTTON}{}Button{}",
            open.repeat(depth),
            close.repeat(depth)
        );
        assert_contains(body(&run(&project(true), &source)), "Button");
    }
    for (open, close) in [
        ("($ Button {} ", ")"),
        ("($ Button {:a ", "})"),
        ("($ Button {:& ", "})"),
        ("($ :div ", ")"),
        ("(->> x ($ Button ", "))"),
    ] {
        let source = format!("{}Button{}", open.repeat(depth), close.repeat(depth));
        assert_contains(&uix(&source), "Button");
        assert_contains(&helix(&source), "Button");
    }
    let patterns = format!("(defn f [{}a{}] a)", "[".repeat(depth), "]".repeat(depth));
    assert_contains(&tsx(&patterns), "const a: any");
}

#[test]
fn anonymous_function_ignores_placeholders_in_quotes_and_nested_anon_fns() {
    // Quoted `'%3` and `(quote %4)` must not inflate `#(...)` arity to 3 or 4.
    let single = form("#(Button '%3 (quote %4) #'%5 %)");
    assert_contains(&single, "(__cljs_param: any): any =>");
    assert_missing(&single, "__cljs_param_1");

    // Syntax-quoted `` `%3 `` is ignored, while unquoted `~%2` inside syntax-quote IS counted.
    let unquoted = form("#(Button `%3 `(~%2))");
    assert_contains(
        &unquoted,
        "(__cljs_param: any, __cljs_param_1: any): any =>",
    );
    assert_missing(&unquoted, "__cljs_param_2");

    // Octal string escape inside ClojureScript projects as a valid string literal, not `__cljs_any`.
    let octal = form(r#"(Button "\033[0m")"#);
    assert_missing(&octal, "__cljs_any");
}
