# cljsound-content-mapper

TypeScript 7.1 content mapper manifest and launcher for [`cljsound`](https://github.com/conao3/rust-cljsound). It lets `tsc --runExternalCode --noEmit` and the TypeScript 7.1 language server type-check npm imports, Reagent `[:> Component props ...]`, UIx/Helix `($ Component props ...)`, JavaScript interop, and `^:export` declarations in `.cljs` and `.cljc` files against `node_modules` `.d.ts` declarations.

## Install

Install the `cljsound` binary (`v0.4.0` or later) on `PATH` (or set `CLJSOUND_CLI`):

```sh
cargo install cljsound --locked
```

Prebuilt binaries are also available on [GitHub Releases](https://github.com/conao3/rust-cljsound/releases).

Install this package alongside TypeScript 7.1+ and `@types/react`:

```sh
pnpm add -D typescript @types/react cljsound-content-mapper
```

Add `contentMappers` to `tsconfig.json`:

```json
{
  "compilerOptions": {
    "jsx": "react-jsx",
    "strict": true,
    "skipLibCheck": true,
    "noEmit": true
  },
  "contentMappers": [
    {
      "package": "cljsound-content-mapper",
      "options": { "jsGlobals": true }
    }
  ],
  "include": ["src/**/*.cljs", "src/**/*.cljc"]
}
```

Run:

```sh
pnpm exec tsc --runExternalCode --noEmit
```

See the full guide in [`docs/content-mapper.md`](https://github.com/conao3/rust-cljsound/blob/master/docs/content-mapper.md) and the minimal sample at [`conao3/sample-cljsound-content-mapper`](https://github.com/conao3/sample-cljsound-content-mapper).

## License

Apache-2.0
