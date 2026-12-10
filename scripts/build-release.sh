#!/bin/bash
# Builds the release folder and tarball on the development machine.
# Needs: cargo, cargo-zigbuild with zig, the x86_64-unknown-linux-gnu target, pnpm, zip.
set -euo pipefail

cd "$(dirname "$0")/.."
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
name="deck-framegen-$version"
out="dist-release/$name"

cargo test --release --workspace
cargo zigbuild --release --target x86_64-unknown-linux-gnu -p fg-layer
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
(cd decky-plugin && cp -r dist main.py plugin.json package.json LICENSE py_modules decky.pyi "$plugin/")
(cd "$plugin_stage" && zip -qr "$OLDPWD/$out/deck-framegen-control.zip" deck-framegen-control)
rm -rf "$plugin_stage"

tar -C dist-release -czf "dist-release/$name.tar.gz" "$name"
(cd dist-release && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
echo "built dist-release/$name.tar.gz"
cat "dist-release/$name.tar.gz.sha256"
