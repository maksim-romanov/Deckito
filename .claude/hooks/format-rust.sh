#!/usr/bin/env bash
# Formats the Rust file that was just edited.
file=$(python3 -I -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("file_path",""))')
case "$file" in
  *.rs) rustfmt --edition 2021 --config-path "$CLAUDE_PROJECT_DIR" "$file" ;;
esac
exit 0
