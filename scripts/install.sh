#!/bin/bash
# Installs Deckito on a Steam Deck. Run it on the Deck from the unpacked release folder.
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
case "${1:-}" in
  "") ;;
  --with-plugin) with_plugin=true ;;
  *) echo "usage: $0 [--with-plugin]" >&2; exit 2 ;;
esac

case "$library_dir" in
  *[!A-Za-z0-9._/-]*) echo "unsupported characters in $library_dir" >&2; exit 1 ;;
esac

for file in libfg_layer.so VkLayer_DECKFG_framegen.json VERSION SHA256SUMS; do
  [ -f "$here/$file" ] || { echo "missing $file next to install.sh" >&2; exit 1; }
done

checked=(libfg_layer.so VkLayer_DECKFG_framegen.json VERSION)
$with_plugin && checked+=(deckito-control.zip)
for file in "${checked[@]}"; do
  [ "$(grep -cF " $file" "$here/SHA256SUMS")" = 1 ] || { echo "SHA256SUMS has no entry for $file" >&2; exit 1; }
  (cd "$here" && grep -F " $file" SHA256SUMS | sha256sum -c --quiet -) || { echo "checksum mismatch for $file" >&2; exit 1; }
done

profiles="$config/deck-framegen/profiles"
for comm in /proc/[0-9]*/comm; do
  name="$(cat "$comm" 2>/dev/null)" || continue
  stem="$(printf '%s' "${name%.*}" | tr '[:upper:]' '[:lower:]')"
  if [ -n "$stem" ] && [ -f "$profiles/$stem.toml" ]; then
    echo "$name is running and has a Deckito profile; close the game first." >&2
    exit 1
  fi
done

mkdir -p "$library_dir" "$layer_dir" "$profiles"
install -m755 "$here/libfg_layer.so" "$library_dir/libfg_layer.so"
install -m644 "$here/VERSION" "$library_dir/VERSION"
manifest_temporary="$(mktemp "$layer_dir/.manifest.XXXXXX")"
sed "s|@LIBRARY_PATH@|$library_dir/libfg_layer.so|" "$here/VkLayer_DECKFG_framegen.json" > "$manifest_temporary"
chmod 644 "$manifest_temporary"
mv -f "$manifest_temporary" "$manifest"

profile="$profiles/rdr2.toml"
if [ ! -f "$profile" ]; then
  cp "$here/rdr2.toml" "$profile"
fi

echo "layer installed: $library_dir/libfg_layer.so"
echo "manifest:        $manifest"
echo "profile:         $profile"

if $with_plugin; then
  plugin_zip="$here/deckito-control.zip"
  [ -f "$plugin_zip" ] || { echo "missing deckito-control.zip" >&2; exit 1; }
  plugins="$HOME/homebrew/plugins"
  stage="$(mktemp -d)"
  trap 'rm -rf "$stage"' EXIT
  unzip -q "$plugin_zip" -d "$stage"
  [ -d "$stage/deckito-control" ] || { echo "deckito-control.zip has no deckito-control folder" >&2; exit 1; }
  [ -z "$(find "$stage" -type l -print -quit)" ] || { echo "deckito-control.zip contains symlinks" >&2; exit 1; }
  target="$plugins/deckito-control"
  sudo bash -euc '
    stage=$1 plugins=$2 target=$3
    mkdir -p "$plugins"
    rm -rf "$target.new" "$target.old"
    cp -a "$stage/deckito-control" "$target.new"
    chown -R root:root "$target.new"
    [ ! -e "$target" ] || mv "$target" "$target.old"
    mv "$target.new" "$target"
    rm -rf "$target.old" "$plugins/deck-framegen-control"
    systemctl restart plugin_loader
  ' _ "$stage" "$plugins" "$target"
  echo "plugin installed: $target"
else
  echo "Decky plugin not installed (run again with --with-plugin, or use the launch option by hand)."
fi

cat <<'MESSAGE'

Enable it for RDR2 (single-player only) with the plugin toggle, or set the Steam launch option:
  DISABLE_GAMESCOPE_WSI=1 DECKFG_ENABLE=1 %command%
Start the game after setting it. To remove everything run ./uninstall.sh
MESSAGE
