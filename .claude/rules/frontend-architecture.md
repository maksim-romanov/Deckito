---
paths:
  - "decky-plugin/src/**"
  - "site/src/**"
---

# Frontend layers

Plugin (`decky-plugin/src`), arrows mean "may import":

- `domain` (pure rules and types) ← `application` (ports, `PanelController`) ← `infrastructure` (Decky, Steam, timers) and `presentation` (React).
- `domain` imports nothing; `application` never imports `react`, `@decky/*`, `infrastructure`, `presentation`; `presentation` and `infrastructure` never import each other or `composition.ts`.
- `composition.ts` wires adapters into `App`; `index.tsx` only calls `definePlugin`.

Site (`site/src/core`): `model` ← `math` ← `render` ← `player`; none of them imports `scripts/`, `components/`, `pages/`, `layouts/`. Network access lives in `scripts/` adapters (`http-scene-data.ts`) behind `createCachedLoader`.

New port → add the interface in `application/ports.ts`, an adapter in `infrastructure/`, a fake in the test, wire it in `composition.ts`.
