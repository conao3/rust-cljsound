# TypeScript 7.1 Content Mapper (`cljsound content-mapper`)

`cljsound content-mapper` implements the TypeScript 7.1 Content Mapper protocol over stdio JSON-RPC so `tsc --runExternalCode --noEmit` and the TypeScript 7.1 language server can type-check ClojureScript npm, Reagent, UIx, and Helix interop against real `node_modules` `.d.ts` declarations. In the other direction, TypeScript files can import `^:export` vars from `.cljs` files.

## Architecture

```mermaid
flowchart LR
  Host["tsc --runExternalCode (CLI or LSP)"] -->|"JSON-RPC (Content-Length stdio)"| Mapper["cljsound content-mapper"]
  Mapper --> Parser["tree-sitter-clojure (src/parse.rs)"]
  Parser --> Emitter["Virtual TS/TSX Emitter + Span Map"]
  Emitter -->|"Virtual .tsx/.ts + mappings + diagnosticDirectives"| Host
  Host -->|"Type check against node_modules .d.ts"| Diagnostics["Mapped diagnostics, hover, definition in .cljs/.cljc"]
```

- **CLI entry point**: `Command::ContentMapper` in `src/main.rs` runs the stdio JSON-RPC server reusing `src/framing.rs`.
- **No workspace evaluation**: follows `AGENTS.md`. Source is parsed with `tree-sitter-clojure` as data only.
- **No Lean model changes**: virtual TS/TSX projection, prop mapping, and JSON-RPC transport live in Rust (`src/content_mapper/`). Lean proofs remain scoped to JVM `clojure.core` semantics and are not mixed into CLJS mapper diagnostics.
- **`noEmit`-only scope**: the mapper checks CLJS/CLJC sources as TypeScript program inputs without emitting runtime JavaScript (shadow-cljs or another CLJS compiler remains responsible for runtime bundles).

## Prerequisites and Package Manifest

Checking Reagent, UIx, or Helix elements and React Aria Components requires the consumer project to provide:

1. TypeScript 7.1+ (`tsc --runExternalCode --noEmit`).
2. `@types/react` installed in the project's `node_modules` (alongside the npm packages imported from `.cljs`).
3. A `tsconfig.json` covering the `.cljs` / `.cljc` sources. Setting `"jsx": "react-jsx"` (or `"preserve"`) is recommended so `.tsx` virtual output handles both function/forwardRef and class components; without `"jsx"`, the mapper falls back to `.ts` direct component calls.
4. The mapper package installed inside the workspace (`node_modules` or a workspace-local directory, as TypeScript 7.1's editor host rejects content mapper packages located outside the open workspace).
5. `cljsound` available on `PATH` or configured via `CLJSOUND_CLI`.

This repository publishes `cljsound-content-mapper` to npm from `npm/cljsound-content-mapper/`:

```sh
pnpm add -D typescript @types/react cljsound-content-mapper
```

```json
{
  "name": "cljsound-content-mapper",
  "version": "0.5.0",
  "type": "module",
  "typescript": {
    "contentMapper": {
      "exec": ["node", "./bin/cljsound-content-mapper.mjs"],
      "compilerOptions": ["jsx"],
      "extensions": [".cljs", ".cljc"]
    }
  }
}
```

`bin/cljsound-content-mapper.mjs` spawns `process.env.CLJSOUND_CLI || "cljsound"` with `["content-mapper"]` and inherited stdio.

Consumer `tsconfig.json` example:

```json
{
  "compilerOptions": {
    "module": "esnext",
    "moduleResolution": "bundler",
    "target": "es2022",
    "lib": ["ES2022", "DOM"],
    "jsx": "react-jsx",
    "strict": true,
    "skipLibCheck": true,
    "noEmit": true
  },
  "contentMappers": [
    {
      "package": "cljsound-content-mapper"
    }
  ],
  "include": ["src/**/*.cljs", "src/**/*.cljc"]
}
```

## Protocol Specification

Transport uses LSP-style `Content-Length: <bytes>\r\n\r\n<json>` framing via `src/framing.rs`. Request `id` values are echoed verbatim (string or number).

| Method | Request Params | Response Result |
|---|---|---|
| `initialize` | `{ positionEncodings: ("utf-8" \| "utf-16")[], locale? }` | `{ positionEncoding: "utf-8", diagnosticSource: "cljsound" }` |
| `openProject` | `{ projectHandle, configFileName, options?, compilerOptions? }` | `{}` or `{ optionDiagnostics }` |
| `transform` | `{ projectHandle, fileName, content }` | `{ text, extension, mappings, diagnostics, diagnosticDirectives }` |
| `closeProject` | `{ projectHandle }` | `null` |

- **Position encoding**: always negotiates `"utf-8"`, matching Rust and `tree-sitter` UTF-8 byte offsets directly. If the host does not offer `"utf-8"`, `initialize` returns a JSON-RPC error (`-32602`).
- **Project state**: keyed by `projectHandle`. Records `project_root` from `dirname(configFileName)` (when non-empty), `jsx_enabled` (`compilerOptions.jsx` numeric enum `> 0`), and validated mapper `options`.
- **No `dynamicConfig`**: `openProject` omits `configIdentity` and `watchedFiles`.
- **Project options** (validated in `openProject`; unknown keys or wrong types return `optionDiagnostics` with JSON property `path`, `code`, and `messageText`):
  - `reagent` (`boolean`, default `true`): project Reagent `[:> Comp props? ...children]` forms and convert Reagent prop keys.
  - `uix` (`boolean`, default `true`): project `($ Comp props? ...children)` forms of `uix.core`.
  - `helix` (`boolean`, default `true`): project `($ Comp props? ...children)` forms of `helix.core`.
  - `jsGlobals` (`boolean`, default `false`): project `js/...` global references and interop calls against ambient TypeScript `lib` declarations.
- **Diagnostic directives**: `diagnosticDirectives` is an object, not a list of ranges:

  ```json
  {
    "unusedExpectDirectiveDiagnostics": [
      { "code": 2578, "messageText": "Unused '@cljsound-ts-expect-error' directive." }
    ],
    "directives": [[0, 0, 29, 869, 0]]
  }
  ```

  Each directive is `[originalStart, originalLength, virtualStart, virtualEnd, policy, unusedExpectDirectiveIndex?]`. The original range is a start and a length, while the virtual range is a start and an exclusive end. Policy `0` ignores diagnostics and `1` expects one. An expect directive without an index selects the only shared diagnostic. A directive applies to diagnostics that start inside its virtual range. TypeScript 7.1.2 rejects the whole transform (`TS18069`) when virtual ranges overlap.
- **Process termination**: ends cleanly on stdin EOF. (Defensive `shutdown` / `exit` handling is not required by the schema; `shutdown` returns `null` and `exit` ends the loop if received.)

## Virtual TypeScript Projection

Every transformed `.cljs` or `.cljc` file is emitted as an ES module:

- `extension: ".tsx"` when `compilerOptions.jsx` is enabled (`> 0`).
- `extension: ".ts"` otherwise.

With JSX enabled, the first line is `/** @jsxRuntime automatic */`. Without it, classic `"jsx": "react"` projects report `TS2686` on every element because `React` is not in scope.

The emitter never imports `"react"` or any other package not present in the user's source, preventing unmapped `TS7016` / `TS2307` errors. Internal helper declarations are synthesized as unmapped boilerplate and covered by ignore directives (policy `0`) so strict flags (`strict`, `noUnusedLocals`, `noUnusedParameters`, `exactOptionalPropertyTypes`) never report errors in synthesized glue.

```ts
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
```

### 1. Reader Conditionals (`.cljc`) and Metadata

- Inside `#?(...)` (`read_cond_lit`) and `#?@(...)` (`splicing_read_cond_lit`), only the `:cljs` branch (or `:default` if `:cljs` is absent) is traversed. `:clj`, `:cljr`, and `:bb` branches are ignored.
- In `tree-sitter-clojure`, metadata (`meta_lit`, `old_meta_lit`) lives as a child inside the annotated node (for example `^{:key id} [:> Tab ...]` or `^js e`). Structural form inspection skips metadata children, and symbol spans map the underlying `name` child rather than the metadata prefix.

### 2. npm Imports (`ns` `:require`)

String module specifiers in `(ns ... (:require ...))` map to ES imports:

| ClojureScript `:require` spec | Virtual TypeScript |
|---|---|
| `["pkg" :refer [A B]]` | `import { A, B } from "pkg";` |
| `["pkg" :refer [A] :rename {A LocalA}]` | `import { A as LocalA } from "pkg";` |
| `["pkg" :default Foo]` | `import Foo from "pkg";` |
| `["pkg$default" :as Foo]` | `import Foo from "pkg";` |
| `["pkg$Sub" :as Foo]` | `import { Sub as Foo } from "pkg";` |
| `["pkg" :as mod]` | `import * as mod from "pkg";` |
| `["pkg"]` | `import "pkg";` |

Combined clauses emit the corresponding default, named, and namespace imports. Names that are not JavaScript identifiers are munged the way ClojureScript does (`foo-bar` -> `foo_bar`, `ok?` -> `ok_QMARK_`), reserved words get a `$` suffix, and both are mapped with `SpanMapKind::Alias (2)`. A lowercase import used as a component gets a `Cljs_` prefix, because JSX reads a lowercase tag as an intrinsic element.

### 3. Lexical Scoping and Unused-Symbol Prevention

- Top-level forms (`defn`, `defn-`, `def`, `defonce`, etc.) emit inside isolated block scopes with Clojure parameters declared as `const p: any = __cljs_any; __cljs_use(p);`.
- Local bindings (`defn`/`fn`/`let`/`loop`/`for`/`doseq`/`r/with-let` and destructuring patterns) shadow imported npm bindings of the same name so local parameters like `component` or `input` are never confused with imported React components.
- A name that is already visible gets a numeric suffix (`x_1`), so shadowing and `let` rebinding never redeclare or capture a virtual name.
- Unmodeled Clojure forms still traverse their subforms and pass referenced imported identifiers to `__cljs_use(...)`, preventing false `TS6133` under `noUnusedLocals` when an imported component (such as `TextArea` or `SearchField`) is passed to a helper function `[entry SearchField Input opts]`.

### 4. Reagent Component Calls (`[:> Comp props? ...children]`)

Active when `reagent: true` and `Comp` resolves to an unshadowed imported npm binding (`Comp` or `alias/Comp`).

- **Props vs children classification**:
  - Map literal `{...}` with all static keyword keys: **exact props** (checks unknown keys, value types, required props, and contextual callbacks).
  - Dynamic map builders `(assoc base :k1 v1 ...)`, `(cond-> base cond1 (assoc :k1 v1) ...)`, `(merge base {:k1 v1})`, or map literal with dynamic keys: **partial props**. Static keyword entries are extracted and checked alongside a full-props typed spread (`...({} as __CljsProps<typeof Comp>)`) so excess-property typos, wrong value types, and contextual callback parameter types are caught while generic component inference (`ListBox<T>`, `ComboBox<T>`) is preserved and required props supplied by `base` do not false-positive.
  - Other forms in the second slot: if clearly a child (Hiccup vector `[...]`, string/number literal, `fn`, `#(...)`, `for`, `when`, `if`, `cond`, `case`), treat props as omitted (`{}`); otherwise treat props as unknown (`...({} as __CljsProps<typeof Comp>)`) and mark children as unknown when applicable.
- **Reagent prop key conversion**:
  - `:class` -> `className`
  - `:for` -> `htmlFor`
  - `aria-*` and `data-*` -> keep kebab-case (`"aria-label"`, `"data-testid"`)
  - Other kebab-case (`:on-press`, `:is-disabled`, `:class-name`) -> camelCase (`onPress`, `isDisabled`, `className`)
  - Existing camelCase (`:className`, `:onChange`, `:textValue`) -> unchanged
  - Keyword prop values (e.g. `:orientation :horizontal`) project as string literals (`"horizontal"`). Nested `:style` maps convert kebab-case keys to camelCase.
  - A key repeated by a later `assoc` is checked as an expression only, because JSX rejects duplicate attributes.
  - Explicit `nil` prop values are omitted (never emitted as `undefined`) so `exactOptionalPropertyTypes: true` does not emit `TS2375`.
- **Children projection**:
  - Inside `(into [:> Comp props? ...] xs)` or when a `[:> ...]` element has metadata/dynamic child builders, treat children as unknown. They are emitted as a spread (`{...__cljs_children()}`), which satisfies a required `children` prop and is not an excess prop on components without one.
  - Single render-prop function child (e.g. `[:> SelectValue {:className "..."} (fn [^js state] ...)]`): emitted directly in the `children` slot so TypeScript contextually types `state`.
  - Other explicit children: Hiccup vectors and Clojure expressions project as `__cljs_any` (while still traversing nested `[:> ...]` and interop expressions inside them), string and number literals project as literals.
- **Emission form**:
  - In `.tsx` mode (`compilerOptions.jsx > 0`): `<Comp ...props>{children}</Comp>` (or self-closing `<Comp ...props />` when no children and not inside `into`).
  - In `.ts` mode (`compilerOptions.jsx` unset): `Comp({ ...props, children })` (omitting `children` when none). React's `key` is not a declared prop, so its value is checked as an expression, and `data-*` keys go through a spread to match the exemption JSX gives them. Class components are not callable, so projects that use them need `"jsx"`.

### 5. UIx and Helix Component Calls (`($ Comp props? ...children)`)

Active when the `uix` or `helix` option is `true`, `$` is the macro of `uix.core` or `helix.core`, and `Comp` resolves to an unshadowed imported npm binding.

- **Finding the macro**: `:require` and `:require-macros` clauses of `(ns ...)` are read for `:refer [$]` (with `:rename`), `:as` aliases (`uix/$`, `hx/$`), and the full namespace (`uix.core/$`). A `$` from anywhere else, including jQuery, a local binding, or a top-level definition, is never an element.
- **Targets without declared props**: DOM tags (`:div`, `"div"`), fragments, and components written in ClojureScript are not checked against props. Their props and children are still traversed, so a nested `($ Button ...)` and interop inside handlers are checked.
- **Shared rules**: exact and partial props, prop key conversion, `nil` omission, `:style` maps, keyword values as string literals, a single render-prop child, suppression comments, and both emission forms work as in [section 4](#4-reagent-component-calls--comp-props-children).
- **Maps other than `:style`** reach the component as ClojureScript maps, so they have type `any`.
- **Spread props**: `{:& base :on-press f}` (UIx and Helix) and `{& base :on-press f}` (Helix) are partial props. Required props that `base` may supply are not reported, and the static keys next to the spread are checked. Static keys of a spread map literal or map builder are checked too, as is each item of UIx's `:& [a b]`.
- **Props vs children**:
  - UIx decides at runtime whether a form is a props map, and merges a JavaScript object into the props in the same position, so the rules of section 4 apply.
  - The Helix macro takes only a map literal or `nil` as props. Any other form is a child, except that calls that visibly build a map (`assoc`, `dissoc`, `merge`, `cond->`, `select-keys`) are checked as partial props.
- **Prop keys**: UIx follows Reagent, plus `:class-id` -> `classID` and `:item-id` -> `itemID`. For Helix, the mapper applies the Reagent rules: `:class` and `:for` are renamed, camelCase stays, and kebab-case becomes camelCase.

> [!NOTE]
> Helix itself converts keys, keyword values, and `:style` maps only for DOM elements and `^:native` components. Other components receive every key and value unchanged, so `($ Button {:on-press f})` passes a prop named `on-press`. The mapper accepts it as `onPress` and does not report the difference. Write `:onPress` and `:className` for npm components in Helix.

Parameters of Helix's `fnc` shadow imported names like those of `fn`.

### 6. `^:export` Declarations for TypeScript

A `.ts` or `.tsx` file in the same project can import exported vars from a `.cljs` or `.cljc` file by its path:

```clojure
(ns app.util)
(def ^:export API_VERSION "v1")
(defn ^:export add-items [a b] (+ a b))
(defn ^:export join ([a] a) ([a b & more] (apply str a b more)))
```

```ts
export declare const API_VERSION: string;
export declare function add_items(a: any, b: any): any;
export declare function join(a: any): any;
export declare function join(a: any, b: any, ...more: any[]): any;
```

```ts
import { add_items, API_VERSION } from "./util.cljs";
add_items(1);                       // TS2554: Expected 2 arguments, but got 1.
const version: number = API_VERSION; // TS2322
```

TypeScript checks imported names, arities, and the types of literal constants. Go to definition opens the name in the ClojureScript file. Include both kinds of files in `tsconfig.json` (for example `"include": ["src"]`). The declarations describe the module a ClojureScript build produces; the bundler setup that resolves the import at runtime is up to the project.

- **Forms**: top-level `defn`, `def`, `defonce`, and other `def*` forms such as UIx's `defui`. `defn-` and `defmethod` are ignored.
- **Metadata**: `^:export` or `^{:export true}` on the name, or an `{:export true}` attribute map of `defn`. Metadata on the whole form (`^:export (defn ...)`) is accepted as well, although the ClojureScript compiler reads only the metadata of the name and does not export such a var. `^{:export "other.name"}` assigns a global path and declares nothing.
- **Names**: munged with the table and reserved words of the ClojureScript compiler (`ok?` -> `ok_QMARK_`, `a->b` -> `a__GT_b`, `delete` -> `delete$`). The name maps to the original symbol as `Verbatim` or `Alias`.
- **Functions**: one signature per arity. A destructured parameter is named `p0`, `p1`, and so on by position, and repeated names get a suffix. Parameters map to their source for diagnostics only. A `defn` with other syntax, such as `s/defn` with schemas, is declared as `any`.
- **Values**: string, character, number, and boolean literals have type `string`, `number`, or `boolean`. Everything else is `any`.
- **Repeated names**: only the first export of a munged name is declared.
- **Conflicts**: when an import already uses the name or TypeScript cannot declare it (`eval`), the declaration gets another name and is exported with `export { __cljs_export_eval as eval };`.

The declarations follow the imports. The form itself is still projected in its own block, so its body is checked as usual.

### 7. Callbacks, `let`, Literals, and JS Interop

- **Callbacks in contextually typed positions** (element prop values, single render-prop child, direct npm function/method arguments): `(fn [args] body...)`, `(fn name [args] body...)`, and `#(...)` omit `: any` on parameters so TypeScript contextual typing flows into the body. Each such parameter has an ignore directive, because a callee of type `any` provides no context and would report `TS7006`. The body reads the parameter through `__cljs_known`, which turns contextual types without members (`unknown`, `object`) into `any`.
- **Callbacks outside contextually typed positions**: annotate parameters as `: any` to prevent `TS7006`.
- **`let` bindings inside callbacks**: emit `const x = <projected-init>; __cljs_use(x);` so type flow continues through `(let [text (.getData (.-clipboardData e) "text/plain")] ...)`.
  `nil`, `#js` literals, and functions bind as `any`, since `set!` may add properties to them later.
- **Threading**: `->`, `->>`, `some->`, `some->>`, `cond->`, `cond->>`, `doto`, and `as->` insert the previous value before interop in each step is projected.
- **Conditions**: `if`, `when`, `cond`, `and`, `or`, `not`, `some?`, `nil?`, `if-let`, `when-let`, `if-some`, `when-some`, `instance?`, and type predicates such as `string?` project to conditional expressions, so guarded interop is narrowed. The result of a conditional has type `any`.
- **Interop forms**:
  - `(.-prop obj)` -> `(<obj>).prop`
  - `(.method obj a b)` -> `(<obj>).method(<a>, <b>)`
  - `(.. obj -a -b (m x))` -> `(<obj>).a.b.m(<x>)`
  - `(Comp. a b)` / `(new Comp a b)` -> `new Comp(<a>, <b>)`
  - Direct calls on imported npm symbols `(pkg/fn a b)` or `(imported-fn a b)` -> `pkg.fn(<a>, <b>)` / `imported_fn(<a>, <b>)`
  - `#js {:a 1 :b "x"}` -> `{ a: 1, b: "x" }`, `#js [1 2]` -> `[1, 2]`
  - `js/...` globals (only when `options.jsGlobals: true`): `js/navigator.clipboard` -> `navigator.clipboard`, or `globalThis.navigator.clipboard` when a binding hides the name. ClojureScript's own `goog`, `cljs`, and `COMPILED` globals stay untyped.
- **Literals**:
  - Strings are JSON-encoded (safely escaping multi-line Clojure strings).
  - Numbers convert Clojure ratios (`1/2`), BigInts (`1N`), and radix/octal forms (`017`, `2r101`) to valid JS numeric literals.
  - Booleans (`true`, `false`) project verbatim.
  - `nil` projects as `null` in JS interop expressions (`null as any` in call arguments, so `(useRef nil)` does not infer a ref that only holds `null`) and is omitted in prop maps.
  - Unmodeled Clojure expressions project as `__cljs_any`. Callback bodies return `__cljs_any` unless the body is a directly typed literal.
- **Tree-sitter `ERROR` nodes**: skipped cleanly so incomplete buffers while typing still emit syntactically valid TypeScript.

### 8. Suppression Directives

A line comment `; @cljsound-ts-ignore` or `; @cljsound-ts-expect-error` immediately preceding a form emits a TypeScript 7.1 `diagnosticDirectives` entry (`policy: 0` Ignore or `policy: 1` Expect) covering the virtual span generated for that form (with the comment span as its original range). Inside a props map the comment covers the next key and its value. When directives nest, the outermost one replaces those inside. This provides an explicit escape hatch for intentional JS interop casts (such as `EventTarget` property reads).

## Span Mapping Invariants

Every `SpanMapSegment` `[virtualStart, virtualLength, originalStart, originalLength, kind, features]` uses UTF-8 byte offsets and satisfies:

1. Strictly ordered and non-overlapping in virtual space (`prev.virtualStart + prev.virtualLength <= next.virtualStart`).
2. Within bounds of both the virtual text and original source.
3. `Verbatim (0)` is emitted only when `virtual[vs..vs+vl] == original[os..os+ol]`.
4. `Atom (1)` maps differing tokens as a whole (e.g. `:on-pres` -> `onPres`, `.-isPresed` -> `isPresed`, JSON-escaped strings).
5. `Alias (2)` maps sanitized identifiers (e.g. `foo-bar` -> `foo_bar`).
6. `features` is `9` (`Hover = 1 | Definition = 8`) on mapped tokens and `0` on delimiters, which are mapped only to give diagnostics a source position.

## Editor Integration

`tsc --lsp --stdio` serves diagnostics, hover, and go to definition for `.cljs` and `.cljc` files, and definitions from `.ts` files into ClojureScript. The server starts content mappers only when the client sends `{"runExternalCode": true}` as `initializationOptions`. Files must be matched by `include` in `tsconfig.json` to receive diagnostics or hover from `tsc`.

### Emacs (`vowls.el` + `clojure-lsp`)

Because `.cljs` buffers typically already run `clojure-lsp`, a multi-server LSP client such as [`vowls.el`](https://github.com/conao3/vowls.el) lets `clojure-lsp` and `tsc --lsp --stdio` run side by side in the same buffer without overwriting each other's Flymake diagnostics:

```elisp
(defun my-cljs-servers (_interactive project)
  "Return clojure-lsp, and tsc when PROJECT has `cljsound-content-mapper'."
  (let* ((marker "node_modules/cljsound-content-mapper")
         (dir (or (locate-dominating-file default-directory marker)
                  (project-root project)))
         (tsc (expand-file-name "node_modules/.bin/tsc" dir)))
    `(("clojure-lsp")
      ,@(when (and (file-exists-p (expand-file-name marker dir))
                   (file-executable-p tsc))
          `((,tsc "--lsp" "--stdio"
             :initializationOptions (:runExternalCode t)
             :vowls-features (:diagnostics :hover :definition)
             :vowls-priority 1))))))

(add-to-list 'vowls-server-programs
             '(((clojurescript-mode :language-id "clojurescript")
                (clojure-ts-clojurescript-mode :language-id "clojurescript"))
               . my-cljs-servers))

(add-hook 'clojurescript-mode-hook #'vowls-ensure)
(add-hook 'clojure-ts-clojurescript-mode-hook #'vowls-ensure)
```

- **Why `:vowls-features` matters**: `tsc` advertises formatting, rename, and semantic tokens, but returns nothing for `.cljs`. Restricting it to `(:diagnostics :hover :definition)` keeps formatting, completion, rename, and Clojure navigation routed to `clojure-lsp`.
- **Why `:vowls-priority 1` matters**: `vowls` merges hover results in priority order. Giving `tsc` higher priority displays the TypeScript prop signature first when hovering imported React components, while Clojure symbols (where `tsc` returns `null`) still show `clojure-lsp` hover.
- **PATH and security**: make sure both `cljsound` and `clojure` are on Emacs's `PATH`. Because this runs `node_modules/.bin/tsc` and the workspace content mapper on file open, use it only in trusted workspaces.

### VS Code

- Enable the TypeScript 7 native preview in VS Code (`"js/ts.experimental.useTsgo": true`, or `"typescript.experimental.useTsgo": true`) alongside Calva (`calva.enableClojureLspOnStart`) for `clojure-lsp`.
- Content mappers are controlled by `js/ts.contentMappers.enabled` (enabled by default in trusted workspaces, passed to `tsc --lsp` as `runExternalCode`).
- Note that the TypeScript preview extension currently activates on JS/TS files, so a window containing only `.cljs` files may not activate it until a `.ts`/`.js`/`.json` file is opened.

## Verification Plan

1. **Unit tests**: protocol (`initialize` UTF-8 negotiation and error on unsupported encoding, `openProject` option validation (including `uix` and `helix`) and `jsx` detection, `transform`, `closeProject`), emitter coverage for every syntax rule, literal re-encoding, reader conditionals, metadata handling, suppression directives, and strict span-map invariant assertions.
2. **Stdio integration tests**: spawn `cljsound content-mapper` over stdio pipes with framed JSON-RPC requests.
3. **Real TypeScript 7.1.2 end-to-end verification**: run `tsc --runExternalCode --noEmit` with `strict`, `noUnusedLocals`, `noUnusedParameters`, and `exactOptionalPropertyTypes` against:
   - Synthetic catch suite (bad `:refer` import, prop typo `:on-pres`, wrong prop value type, `TextField` `:on-change` expecting `string`, `Button` `:class-name` render-prop typo, `SelectValue` child render-prop typo, `(assoc ...)` / `(cond-> ...)` partial-prop typo, `#js` option typo, `; @cljsound-ts-ignore` suppression, `.tsx` vs `.ts` fallback mode).
   - UIx and Helix suites (`$` through `:refer` and `:as`, DOM and local components, spread props, prop and render-prop typos, wrong value types, missing required props) in clean and broken variants, with and without `"jsx"`.
   - `.ts` and `.tsx` files that import `^:export` vars: valid calls, an unknown name (`TS2305`), a wrong arity (`TS2554`), a wrong constant type (`TS2322`), and `textDocument/definition` through `tsc --lsp --stdio` into the `.cljs` file.
   - Real Reagent + `react-aria-components` UI modules (7 files, ~800 lines, 48 `[:>` elements) against `react-aria-components` 1.23.0 + `@types/react`, verifying zero false positives.
4. **Repository gates**: `nix develop --command make check` and `nix build`.
