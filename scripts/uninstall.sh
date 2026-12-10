#!/bin/bash
# Removes deck-framegen from the Deck. Run on the Deck.
#   ./uninstall.sh            layer, manifest and plugin (keeps profiles and logs)
#   ./uninstall.sh --purge    also profiles and diagnostics
set -euo pipefail

data="${XDG_DATA_HOME:-$HOME/.local/share}"
config="${XDG_CONFIG_HOME:-$HOME/.config}"

if pgrep -x 'RDR2.exe' >/dev/null 2>&1; then
  echo "RDR2 is running; close the game first." >&2
  exit 1
fi

rm -f "$data/vulkan/implicit_layer.d/VkLayer_DECKFG_framegen.json" "$data/vulkan/implicit_layer.d/VkLayer_DECKFG_diag.json"
rm -rf "$data/deck-framegen"

plugin="$HOME/homebrew/plugins/deck-framegen-control"
if [ -d "$plugin" ]; then
  sudo bash -c 'rm -rf "$1" && systemctl restart plugin_loader' _ "$plugin"
fi

if [ "${1:-}" = "--purge" ]; then
  rm -rf "$config/deck-framegen" "$HOME/.local/state/deck-framegen" "$HOME/deckfg-diag"
fi

cat <<'MESSAGE'
Removed. Also take the arguments out of the game's Steam launch options (Properties > Launch options):
  DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1
Without the layer installed the game ignores them, but DISABLE_GAMESCOPE_WSI=1 changes how the game presents.
MESSAGE
