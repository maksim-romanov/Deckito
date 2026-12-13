@AGENTS.md

## Claude Code

- Rules load by path from `.claude/rules/`; formatters run after each edit and the lint ratchets run when a turn ends (`.claude/settings.json`).
- Review agents: `rust-reviewer`, `ts-reviewer`. Refactor procedures are skills in `.claude/skills/`.
