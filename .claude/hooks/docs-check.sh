#!/usr/bin/env bash
# Docs check: runs scripts/check_docs.py when Markdown files changed (Stop hook; exit 2 reports the problems to Claude).
set -u
root="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel)}"
cd "$root" || exit 0
git status --porcelain -- '*.md' | grep -q . || exit 0
output=$(python3 -I scripts/check_docs.py 2>&1) && exit 0
printf '%s\n' "$output" >&2
exit 2
