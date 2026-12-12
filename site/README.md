# Deckito landing page

Astro 7, strict TypeScript, hand-written WebGL2, no UI framework. Live: https://maksim-romanov.github.io/Deckito-LFG/

```sh
pnpm install && pnpm dev     # http://localhost:4321/Deckito-LFG/
pnpm lint && pnpm check && pnpm test && pnpm build && pnpm verify && pnpm budget
```

- `src/scenes/<name>/` recorded scenes (frames, layers, `scene.json`), validated with Zod at build time.
- `src/core/` player, layer stack and renderer; `src/components/`, `src/styles/` the page.
- `scripts/check-budget.mjs` size budgets, `scripts/verify-dist.mjs` link check of the build.

Building scenes and the deploy: [docs/DEVELOPMENT.md](../docs/DEVELOPMENT.md).
