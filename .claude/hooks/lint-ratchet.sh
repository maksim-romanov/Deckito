#!/usr/bin/env bash
# Lint ratchet: the warning count of every lint listed in .lint-baseline may only go down.
#   lint-ratchet.sh            check (used as the Stop hook; exit 2 when a count went up)
#   lint-ratchet.sh --update   rewrite .lint-baseline with the current counts
# When a count reaches 0, move the lint into [workspace.lints] in Cargo.toml and delete its line here.
set -u
root="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel)}"
cd "$root" || exit 0
baseline=.lint-baseline

if [ "${1:-}" != "--update" ]; then
  stop_active=False
  [ -t 0 ] || stop_active=$(python3 -I -c 'import json,sys
try: print(json.load(sys.stdin).get("stop_hook_active", False))
except ValueError: print(False)' 2>/dev/null)
  [ "$stop_active" = "True" ] && exit 0
  git status --porcelain -- '*.rs' 'Cargo.toml' 'clippy.toml' | grep -q . || exit 0
fi

flags=()
while read -r code _; do
  case "$code" in
    ''|'#'*) continue ;;
    E0133) flags+=(-W unsafe_op_in_unsafe_fn) ;;
    *) flags+=(-W "$code") ;;
  esac
done < "$baseline"

current=$(cargo clippy --workspace --all-targets --message-format=json -- "${flags[@]}" 2>/dev/null |
  python3 -I -c '
import collections, json, sys
seen = set()
counts = collections.Counter()
for line in sys.stdin:
    try:
        message = json.loads(line)
    except ValueError:
        continue
    if message.get("reason") != "compiler-message":
        continue
    code = (message["message"].get("code") or {}).get("code")
    spans = [span for span in message["message"].get("spans", []) if span.get("is_primary")]
    if not code or not spans:
        continue
    key = (code, spans[0]["file_name"], spans[0]["line_start"], spans[0]["column_start"])
    if key not in seen:
        seen.add(key)
        counts[code] += 1
for lint, number in sorted(counts.items()):
    print(lint, number)')

if [ "${1:-}" = "--update" ]; then
  while read -r code _; do
    case "$code" in ''|'#'*) continue ;; esac
    count=$(printf '%s\n' "$current" | awk -v c="$code" '$1 == c {print $2}')
    echo "$code ${count:-0}"
  done < "$baseline" > "$baseline.new"
  { head -1 "$baseline"; cat "$baseline.new"; } > "$baseline.tmp" && mv "$baseline.tmp" "$baseline" && rm "$baseline.new"
  cat "$baseline"
  exit 0
fi

status=0
while read -r code allowed; do
  case "$code" in ''|'#'*) continue ;; esac
  count=$(printf '%s\n' "$current" | awk -v c="$code" '$1 == c {print $2}')
  count=${count:-0}
  if [ "$count" -gt "$allowed" ]; then
    echo "lint ratchet: $code went from $allowed to $count; fix the new warnings (cargo clippy -- -W $code)" >&2
    status=2
  elif [ "$count" -lt "$allowed" ]; then
    echo "lint ratchet: $code dropped from $allowed to $count; run .claude/hooks/lint-ratchet.sh --update" >&2
  fi
done < "$baseline"
exit $status
