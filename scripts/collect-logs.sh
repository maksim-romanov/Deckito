#!/bin/bash
# Bundles the newest game session log, panic.log, the profile and system versions for a bug report.
# Run on the Deck after the problem happened. Writes ~/deckito-report.tar.gz.
set -euo pipefail

config="${XDG_CONFIG_HOME:-$HOME/.config}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
user="$(id -un)"
report="$work/deckito-report"
mkdir -p "$report"

logs="${XDG_STATE_HOME:-$HOME/.local/state}/deck-framegen/logs"
newest=""
for dir in "$logs"/*/; do
  [ -f "$dir/layer.log" ] || continue
  grep -aq 'process=' "$dir/layer.log" || continue
  ! grep -aq 'process=CrGpuMain\|process=steamwebhelper' "$dir/layer.log" || continue
  if [ -z "$newest" ] || [ "$dir/layer.log" -nt "$newest/layer.log" ]; then
    newest="$dir"
  fi
done
if [ -n "$newest" ]; then
  mkdir -p "$report/session"
  cp "$newest"/*.log "$report/session/" 2>/dev/null || true
fi
[ -f "$logs/panic.log" ] && tail -n 200 "$logs/panic.log" > "$report/panic.log"
cp -r "$config/deck-framegen/profiles" "$report/profiles" 2>/dev/null || true
{
  echo "date: $(date -Is)"
  grep -E '^(VERSION_ID|BUILD_ID)=' /etc/os-release
  uname -r
  pacman -Q gamescope mesa vulkan-radeon 2>/dev/null || true
  echo "layer manifest:"; cat "${XDG_DATA_HOME:-$HOME/.local/share}/vulkan/implicit_layer.d/VkLayer_DECKFG_framegen.json" 2>/dev/null || echo missing
} > "$report/system.txt"

find "$report" -type f -exec sed -i "s|$HOME|~|g; s/\b$user\b/user/g" {} +
tar -C "$work" -czf "$work/report.tar.gz" deckito-report
chmod 600 "$work/report.tar.gz"
mv -f "$work/report.tar.gz" "$HOME/deckito-report.tar.gz"
rm -rf "$work"
echo "wrote $HOME/deckito-report.tar.gz (paths and user name are redacted; check it before sharing)"
