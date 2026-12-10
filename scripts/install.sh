#!/bin/bash
# Installs deck-framegen on a Steam Deck. Run it on the Deck from the unpacked release folder.
#   ./install.sh                 layer only
#   ./install.sh --with-plugin   also the Decky plugin (asks for the sudo password)
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
library_dir="$data/deck-framegen"
layer_dir="$data/vulkan/implicit_layer.d"
manifest="$layer_dir/VkLayer_DECKFG_framegen.json"

with_plugin=false
[ "${1:-}" = "--with-plugin" ] && with_plugin=true

for file in libfg_layer.so VkLayer_DECKFG_framegen.json; do
  [ -f "$here/$file" ] || { echo "missing $file next to install.sh" >&2; exit 1; }
done
if pgrep -f 'RDR2\.exe' >/dev/null 2>&1; then
  echo "RDR2 is running; close the game first." >&2
  exit 1
fi

mkdir -p "$library_dir" "$layer_dir" "$config/deck-framegen/profiles"
install -m755 "$here/libfg_layer.so" "$library_dir/libfg_layer.so"
sed "s|@LIBRARY_PATH@|$library_dir/libfg_layer.so|" "$here/VkLayer_DECKFG_framegen.json" > "$manifest"
rm -f "$layer_dir/VkLayer_DECKFG_diag.json"

profile="$config/deck-framegen/profiles/rdr2.toml"
if [ ! -f "$profile" ]; then
  cp "$here/rdr2.toml" "$profile"
fi

echo "layer installed: $library_dir/libfg_layer.so"
echo "manifest:        $manifest"
echo "profile:         $profile"

if $with_plugin; then
  plugin_zip="$here/deck-framegen-control.zip"
  [ -f "$plugin_zip" ] || { echo "missing deck-framegen-control.zip" >&2; exit 1; }
  target="$HOME/homebrew/plugins/deck-framegen-control"
  stage="$(mktemp -d)"
  unzip -q "$plugin_zip" -d "$stage"
  sudo bash -c "rm -rf '$target' && mkdir -p '$HOME/homebrew/plugins' && cp -a '$stage/deck-framegen-control' '$target' && chown -R root:root '$target' && systemctl restart plugin_loader"
  rm -rf "$stage"
  echo "plugin installed: $target"
else
  echo "Decky plugin not installed (run again with --with-plugin, or use the launch option by hand)."
fi

cat <<'MESSAGE'

Enable it for RDR2 (single-player only) with the plugin toggle, or set the Steam launch option:
  DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%
Start the game after setting it. To remove everything run ./uninstall.sh
MESSAGE
