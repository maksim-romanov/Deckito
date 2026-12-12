#!/usr/bin/env bash
# Python lint ratchet: the ruff and ty diagnostic count per rule in .lint-baseline-python may only go down.
#   python-ratchet.sh            check (used as the Stop hook; exit 2 when a count went up)
#   python-ratchet.sh --update   rewrite .lint-baseline-python with the current counts
# A rule that reaches 0 stays enforced by ruff.toml; its line is simply dropped on --update.
set -u
root="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel)}"
cd "$root" || exit 0
baseline=.lint-baseline-python

if [ "${1:-}" != "--update" ]; then
  stop_active=False
  [ -t 0 ] || stop_active=$(python3 -I -c 'import json,sys
try: print(json.load(sys.stdin).get("stop_hook_active", False))
except ValueError: print(False)' 2>/dev/null)
  [ "$stop_active" = "True" ] && exit 0
  [ -n "${CI:-}" ] || git status --porcelain -- '*.py' ruff.toml ty.toml 'reference/pyproject.toml' | grep -q . || exit 0
fi

current=$({
  uv run ruff check . --output-format json --exit-zero 2>/dev/null |
    python3 -I -c 'import json,sys
for item in json.load(sys.stdin): print("ruff:" + item["code"])'
  uv run ty check --output-format concise --no-progress 2>&1 |
    sed -nE 's/.*(error|warning)\[([a-z-]+)\].*/ty:\2/p'
} | sort | uniq -c | awk '{print $2, $1}')

if [ "${1:-}" = "--update" ]; then
  { echo "# rule current-count; a count may only go down (see .claude/hooks/python-ratchet.sh)"; printf '%s\n' "$current"; } > "$baseline"
  cat "$baseline"
  exit 0
fi

status=0
while read -r rule count; do
  allowed=$(awk -v r="$rule" '$1 == r {print $2}' "$baseline")
  allowed=${allowed:-0}
  if [ "$count" -gt "$allowed" ]; then
    echo "python ratchet: $rule went from $allowed to $count; fix the new diagnostics" >&2
    status=2
  fi
done <<< "$current"
while read -r rule allowed; do
  case "$rule" in ''|'#'*) continue ;; esac
  count=$(printf '%s\n' "$current" | awk -v r="$rule" '$1 == r {print $2}')
  [ "${count:-0}" -lt "$allowed" ] && echo "python ratchet: $rule dropped from $allowed to ${count:-0}; run .claude/hooks/python-ratchet.sh --update" >&2
done < "$baseline"
exit $status
