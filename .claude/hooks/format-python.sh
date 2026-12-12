#!/usr/bin/env bash
# Applies safe ruff fixes and formats the Python file that was just edited; reports what is left.
file=$(python3 -I -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("file_path",""))')
case "$file" in
  *.py)
    cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
    uv run ruff check --fix --quiet --output-format concise "$file" >&2 || exit 2
    uv run ruff format --quiet "$file"
    ;;
esac
exit 0
