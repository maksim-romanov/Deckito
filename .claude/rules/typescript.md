---
paths:
  - "decky-plugin/src/**/*.{ts,tsx}"
  - "site/src/**/*.ts"
  - "site/scripts/**"
---

# TypeScript

- Strict compiler: `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `verbatimModuleSyntax`. No `any`, no `!` non-null assertion, no `as` to silence an error; narrow instead.
- Dependencies point inward only (enforced by Biome `noRestrictedImports`, `noImportCycles`): see `frontend-architecture.md`. No barrel files.
- Dependency injection by hand: a function or class takes its ports as arguments; `composition.ts` (plugin) and `scripts/page.ts` (site) are the only places that build real adapters. No container, no decorators.
- Pure logic in `domain` / `core/math`; I/O, timers, DOM, `fetch` behind a port, so a test passes a fake.
- Full-word names; React components are `const Foo = function ({ ... }: Props) { ... }`; no `React.FC`.
- Function cognitive complexity within the Biome limit; split by meaning, never raise the limit to hide a function.
- Every new file with logic has a vitest test next to it (`*.test.ts`); the plugin keeps coverage thresholds on `domain` and `application`.
- Only export what another file imports (`knip` fails on dead exports). Unknown words go to `project-words.txt` (`cspell`).
- Checks per package: `pnpm lint`, `pnpm typecheck` / `pnpm check`, `pnpm test`, `pnpm spell`, `pnpm knip`, `pnpm build`; `pnpm verify` runs the plugin's, `pnpm verify:all` the site's.
