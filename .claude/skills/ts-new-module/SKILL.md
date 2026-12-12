---
name: ts-new-module
description: Add a new capability to the decky-plugin or site frontend as a port, an adapter and a test. Use only when asked to add or extract a frontend module.
disable-model-invocation: true
---

# New frontend module

1. Name the capability in domain words (`GLOSSARY.md`). Put pure rules in `domain` (plugin) or `core/math` (site) with a `*.test.ts` first.
2. If it touches I/O, timers, the DOM or the network: add an interface to `application/ports.ts` (plugin) or take a function argument (site), then write the adapter in `infrastructure/` (plugin) or `scripts/` (site).
3. Test the consumer with a fake of the port; no real timers, no real `fetch`.
4. Wire the adapter only in `composition.ts` (plugin) or `scripts/page.ts` (site).
5. Run in the package: `pnpm exec biome check --write .`, `pnpm typecheck` (plugin) or `pnpm check` (site), `pnpm test`, `pnpm spell`, `pnpm knip`, `pnpm build`.
6. One module per commit; never mix it with a behaviour change.
