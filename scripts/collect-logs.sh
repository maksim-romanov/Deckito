#!/bin/bash
# Bundles the newest game session log, the profile and system versions for a bug report.
# Run on the Deck after the problem happened. Writes ~/deck-framegen-report.tar.gz.
set -euo pipefail

config="${XDG_CONFIG_HOME:-$HOME/.config}"
work="$(mktemp -d)"
report="$work/deck-framegen-report"
mkdir -p "$report"

logs="${XDG_STATE_HOME:-$HOME/.local/state}/deck-framegen/logs"
for dir in $(ls -td "$logs"/*/ 2>/dev/null); do
  if grep -aq 'process=' "$dir/layer.log" 2>/dev/null && ! grep -aq 'process=CrGpuMain\|process=steamwebhelper' "$dir/layer.log"; then
    mkdir -p "$report/session"
    cp "$dir"/*.log "$report/session/" 2>/dev/null || true
    break
  fi
done
cp -r "$config/deck-framegen/profiles" "$report/profiles" 2>/dev/null || true
{
  echo "date: $(date -Is)"
  grep -E '^(VERSION_ID|BUILD_ID)=' /etc/os-release
  uname -r
  pacman -Q gamescope mesa vulkan-radeon 2>/dev/null || true
  echo "layer manifest:"; cat "${XDG_DATA_HOME:-$HOME/.local/share}/vulkan/implicit_layer.d/VkLayer_DECKFG_framegen.json" 2>/dev/null || echo missing
} > "$report/system.txt"

tar -C "$work" -czf "$HOME/deck-framegen-report.tar.gz" deck-framegen-report
rm -rf "$work"
echo "wrote $HOME/deck-framegen-report.tar.gz (check it for anything private before sharing)"
