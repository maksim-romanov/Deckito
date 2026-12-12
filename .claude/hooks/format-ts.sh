#!/usr/bin/env bash
# Applies safe Biome fixes (import order, formatting) to the TypeScript file that was just edited; reports what is left.
file=$(python3 -I -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("file_path",""))')
case "$file" in
  */decky-plugin/src/*.ts|*/decky-plugin/src/*.tsx|*/site/src/*.ts|*/site/scripts/*.mjs)
    package=${file%%/src/*}
    package=${package%%/scripts/*}
    cd "$package" || exit 0
    pnpm exec biome check --write --no-errors-on-unmatched "$file" >&2 || exit 2
    ;;
esac
exit 0
