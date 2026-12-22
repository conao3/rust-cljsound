# TypeScript 7.1 Content Mapper (`cljsound content-mapper`)

`cljsound content-mapper` implements the TypeScript 7.1 Content Mapper protocol over stdio JSON-RPC so `tsc --runExternalCode --noEmit` and the TypeScript 7.1 language server can type-check ClojureScript npm and Reagent interop against real `node_modules` `.d.ts` declarations.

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
- **No Lean model changes**: virtual TS/TSX projection, Reagent prop mapping, and JSON-RPC transport live in Rust (`src/content_mapper/`). Lean proofs remain scoped to JVM `clojure.core` semantics and are not mixed into CLJS mapper diagnostics.
- **`noEmit`-only scope**: the mapper checks CLJS/CLJC sources as TypeScript program inputs without emitting runtime JavaScript (shadow-cljs or another CLJS compiler remains responsible for runtime bundles).

## Prerequisites and Package Manifest

Checking Reagent and React Aria Components requires the consumer project to provide:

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
  "version": "0.4.0",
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

### 5. Callbacks, `let`, Literals, and JS Interop

- **Callbacks in contextually typed positions** (Reagent prop values, single render-prop child, direct npm function/method arguments): `(fn [args] body...)`, `(fn name [args] body...)`, and `#(...)` omit `: any` on parameters so TypeScript contextual typing flows into the body. Each such parameter has an ignore directive, because a callee of type `any` provides no context and would report `TS7006`. The body reads the parameter through `__cljs_known`, which turns contextual types without members (`unknown`, `object`) into `any`.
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
  - `nil` projects as `null` in JS interop expressions (`null as any` in call arguments, so `(useRef nil)` does not infer a ref that only holds `null`) and is omitted in Reagent prop maps.
  - Unmodeled Clojure expressions project as `__cljs_any`. Callback bodies return `__cljs_any` unless the body is a directly typed literal.
- **Tree-sitter `ERROR` nodes**: skipped cleanly so incomplete buffers while typing still emit syntactically valid TypeScript.

### 6. Suppression Directives

A line comment `; @cljsound-ts-ignore` or `; @cljsound-ts-expect-error` immediately preceding a form emits a TypeScript 7.1 `diagnosticDirectives` entry (`policy: 0` Ignore or `policy: 1` Expect) covering the virtual span generated for that form (with the comment span as its original range). Inside a props map the comment covers the next key and its value. When directives nest, the outermost one replaces those inside. This provides an explicit escape hatch for intentional JS interop casts (such as `EventTarget` property reads).

## Span Mapping Invariants

Every `SpanMapSegment` `[virtualStart, virtualLength, originalStart, originalLength, kind, features]` uses UTF-8 byte offsets and satisfies:

1. Strictly ordered and non-overlapping in virtual space (`prev.virtualStart + prev.virtualLength <= next.virtualStart`).
2. Within bounds of both the virtual text and original source.
3. `Verbatim (0)` is emitted only when `virtual[vs..vs+vl] == original[os..os+ol]`.
4. `Atom (1)` maps differing tokens as a whole (e.g. `:on-pres` -> `onPres`, `.-isPresed` -> `isPresed`, JSON-escaped strings).
5. `Alias (2)` maps sanitized identifiers (e.g. `foo-bar` -> `foo_bar`).
6. `features` is `9` (`Hover = 1 | Definition = 8`) on mapped tokens and `0` on delimiters, which are mapped only to give diagnostics a source position.

## Verification Plan

1. **Unit tests**: protocol (`initialize` UTF-8 negotiation and error on unsupported encoding, `openProject` option validation and `jsx` detection, `transform`, `closeProject`), emitter coverage for every syntax rule, literal re-encoding, reader conditionals, metadata handling, suppression directives, and strict span-map invariant assertions.
2. **Stdio integration tests**: spawn `cljsound content-mapper` over stdio pipes with framed JSON-RPC requests.
3. **Real TypeScript 7.1.2 end-to-end verification**: run `tsc --runExternalCode --noEmit` with `strict`, `noUnusedLocals`, `noUnusedParameters`, and `exactOptionalPropertyTypes` against:
   - Synthetic catch suite (bad `:refer` import, prop typo `:on-pres`, wrong prop value type, `TextField` `:on-change` expecting `string`, `Button` `:class-name` render-prop typo, `SelectValue` child render-prop typo, `(assoc ...)` / `(cond-> ...)` partial-prop typo, `#js` option typo, `; @cljsound-ts-ignore` suppression, `.tsx` vs `.ts` fallback mode).
   - Real Reagent + `react-aria-components` UI modules (7 files, ~800 lines, 48 `[:>` elements) against `react-aria-components` 1.23.0 + `@types/react`, verifying zero false positives.
4. **Repository gates**: `nix develop --command make check` and `nix build`.
