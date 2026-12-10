#!/bin/bash
# Builds the release folder and tarball on the development machine.
# Needs: cargo, cargo-zigbuild with zig, the x86_64-unknown-linux-gnu target, pnpm, zip.
set -euo pipefail

cd "$(dirname "$0")/.."
version="$(cargo metadata --no-deps --format-version 1 --locked | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="fg-layer"))')"
name="deck-framegen-$version"
out="dist-release/$name"

cargo test --release --locked --workspace
RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=$HOME=~" cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu.2.31 -p fg-layer
(cd decky-plugin && pnpm install --frozen-lockfile && pnpm build)

rm -rf "dist-release/$name" "dist-release/$name.tar.gz"
mkdir -p "$out"
cp target/x86_64-unknown-linux-gnu/release/libfg_layer.so "$out/"
cp deploy/VkLayer_DECKFG_framegen.json deploy/rdr2.toml "$out/"
cp scripts/install.sh scripts/uninstall.sh scripts/collect-logs.sh "$out/"
cp README.md LICENSE THIRD_PARTY.md "$out/"

plugin_stage="$(mktemp -d)"
plugin="$plugin_stage/deck-framegen-control"
mkdir -p "$plugin"
(cd decky-plugin && cp -r dist main.py plugin.json package.json LICENSE py_modules "$plugin/")
find "$plugin" -name __pycache__ -prune -exec rm -rf {} +
find "$plugin" -name '*.map' -delete
(cd "$plugin_stage" && zip -qr "$OLDPWD/$out/deck-framegen-control.zip" deck-framegen-control)
rm -rf "$plugin_stage"

tar -C dist-release -czf "dist-release/$name.tar.gz" "$name"
(cd dist-release && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
echo "built dist-release/$name.tar.gz"
cat "dist-release/$name.tar.gz.sha256"
