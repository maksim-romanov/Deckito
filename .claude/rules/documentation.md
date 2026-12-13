---
paths:
  - "**/*.md"
---

# Documentation

Write for two readers: an agent that loads the file into limited context, and a newcomer who reads it top to bottom.

- **One fact, one place.** Settings keys live in `docs/SETTINGS.md`, how it works in `docs/ARCHITECTURE.md`, why in `docs/decisions/`, terms in `docs/GLOSSARY.md`, measured numbers in `docs/PERFORMANCE.md`. Elsewhere, link; do not copy.
- **One kind per file.** How-to (steps for a goal), reference (facts, tables), explanation (how and why). No history inside a how-to or a reference; history is a decision file.
- **Brief and utilitarian.** Lead with what the reader needs. Tables and short lists over paragraphs. No filler, no "this document describes".
- **Concrete.** A command that runs, a path that exists, a number with its unit and where it was measured.
- **Same change as the code.** A change that alters behaviour, settings, structure or a command updates its docs in the same change. Delete a doc that is no longer true; do not leave it marked outdated.
- **Decisions are not edited, they are replaced.** A new file in `docs/decisions/NNNN-<verb-phrase>.md`; the old one gets `Status: Superseded by [NNNN](...)`.
- **Proposals and decisions differ.** A feature or behaviour change is an OpenSpec change in `openspec/changes/<name>/`; a lasting architectural choice and its reasons become a file in `docs/decisions/`.
- **Agent files stay small.** `AGENTS.md` holds only what an agent cannot learn by reading the code: commands, hard rules, gotchas, and a task-to-doc table. Under 200 lines. Area rules go in a nested `AGENTS.md` (with a `CLAUDE.md` that imports it) or a path-scoped file in `.claude/rules/`.
- **Check:** `python3 scripts/check_docs.py` (links, anchors, named files).
