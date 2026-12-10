#!/bin/bash
# Removes deck-framegen from the Deck. Run on the Deck.
#   ./uninstall.sh            layer, manifest and plugin (keeps profiles and logs)
#   ./uninstall.sh --purge    also profiles and diagnostics
set -euo pipefail

data="${XDG_DATA_HOME:-$HOME/.local/share}"
config="${XDG_CONFIG_HOME:-$HOME/.config}"

profiles="$config/deck-framegen/profiles"
for comm in /proc/[0-9]*/comm; do
  name="$(cat "$comm" 2>/dev/null)" || continue
  stem="$(printf '%s' "${name%.*}" | tr '[:upper:]' '[:lower:]')"
  if [ -n "$stem" ] && [ -f "$profiles/$stem.toml" ]; then
    echo "$name is running with a profile; close the game first." >&2
    exit 1
  fi
done

rm -f "$data/vulkan/implicit_layer.d/VkLayer_DECKFG_framegen.json" "$data/vulkan/implicit_layer.d/VkLayer_DECKFG_diag.json"
rm -rf "$data/deck-framegen"

plugins=()
for plugin in "$HOME/homebrew/plugins/deckito-control" "$HOME/homebrew/plugins/deck-framegen-control"; do
  [ -d "$plugin" ] && plugins+=("$plugin")
done
if [ "${#plugins[@]}" -gt 0 ]; then
  cat <<'MESSAGE'
Removing the Decky plugin. It is the tool that takes these arguments out of Steam launch options:
  DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1
Games that still have them keep presenting differently. Remove them by hand afterwards (Properties > Launch options).
MESSAGE
  sudo bash -euc 'for plugin in "$@"; do rm -rf "$plugin"; done; systemctl restart plugin_loader' _ "${plugins[@]}"
fi

if [ "${1:-}" = "--purge" ]; then
  rm -rf "$config/deck-framegen" "$HOME/.local/state/deck-framegen" "$HOME/deckfg-diag"
fi

cat <<'MESSAGE'
Removed. Also take the arguments out of the game's Steam launch options (Properties > Launch options):
  DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1
Without the layer installed the game ignores them, but DISABLE_GAMESCOPE_WSI=1 changes how the game presents.
MESSAGE
