#!/usr/bin/env bash
# Docs check: runs scripts/check_docs.py when Markdown files changed (Stop hook; exit 2 reports the problems to Claude).
set -u
root="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel)}"
cd "$root" || exit 0
stop_active=False
[ -t 0 ] || stop_active=$(python3 -I -c 'import json,sys
try: print(json.load(sys.stdin).get("stop_hook_active", False))
except ValueError: print(False)' 2>/dev/null)
[ "$stop_active" = "True" ] && exit 0
git status --porcelain -- '*.md' | grep -q . || exit 0
output=$(python3 -I scripts/check_docs.py 2>&1) && exit 0
printf '%s\n' "$output" >&2
exit 2
