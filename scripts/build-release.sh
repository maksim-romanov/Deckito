#!/bin/bash
# Builds the release folder and tarball on the development machine.
# Needs: cargo, cargo-zigbuild with zig, the x86_64-unknown-linux-gnu target, pnpm, zip, GNU tar
# (macOS: brew install gnu-tar, used as gtar).
# Archives are reproducible: SOURCE_DATE_EPOCH, or the last commit time, sets every timestamp.
set -euo pipefail

cd "$(dirname "$0")/.."
tar_command="$(command -v gtar || command -v tar)"
"$tar_command" --version | grep -q 'GNU tar' || { echo "GNU tar is required (brew install gnu-tar)" >&2; exit 1; }
epoch="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
touch_stamp="$(TZ=UTC date -r "$epoch" +%Y%m%d%H%M.%S 2>/dev/null || TZ=UTC date -d "@$epoch" +%Y%m%d%H%M.%S)"
export TZ=UTC
version="$(cargo metadata --no-deps --format-version 1 --locked | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="fg-layer"))')"
name="deckito-$version"
out="dist-release/$name"

cargo test --release --locked --workspace
RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=$HOME=~" cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu.2.31 -p fg-layer
(cd decky-plugin && pnpm install --frozen-lockfile && pnpm build)

rm -rf "dist-release/$name" "dist-release/$name.tar.gz" dist-release/deckito-linux-x86_64.tar.gz* dist-release/deckito-control.zip dist-release/install.sh
mkdir -p "$out"
cp target/x86_64-unknown-linux-gnu/release/libfg_layer.so "$out/"
cp deploy/VkLayer_DECKFG_framegen.json deploy/rdr2.toml "$out/"
cp scripts/install.sh scripts/uninstall.sh scripts/collect-logs.sh "$out/"
cp README.md LICENSE THIRD_PARTY.md "$out/"
printf '%s\n' "$version" > "$out/VERSION"

plugin_stage="$(mktemp -d)"
plugin="$plugin_stage/deckito-control"
mkdir -p "$plugin"
(cd decky-plugin && cp -r dist main.py plugin.json package.json LICENSE py_modules "$plugin/")
find "$plugin" -name __pycache__ -prune -exec rm -rf {} +
find "$plugin" -name '*.map' -delete
mkdir -p "$plugin/licenses"
for package in ui api; do
  cp -L "decky-plugin/node_modules/@decky/$package/LICENSE" "$plugin/licenses/decky-$package-LICENSE"
done
find "$plugin_stage" -exec touch -h -t "$touch_stamp" {} +
(cd "$plugin_stage" && find deckito-control | LC_ALL=C sort | zip -qX -@ "$OLDPWD/$out/deckito-control.zip")
rm -rf "$plugin_stage"

sums="$(cd "$out" && find . -type f | LC_ALL=C sort | sed 's|^\./||' | xargs shasum -a 256)"
printf '%s\n' "$sums" > "$out/SHA256SUMS"
find "$out" -exec touch -h -t "$touch_stamp" {} +
"$tar_command" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" -C dist-release -cf - "$name" | gzip -n > "dist-release/$name.tar.gz"
cp "dist-release/$name.tar.gz" dist-release/deckito-linux-x86_64.tar.gz
cp "$out/deckito-control.zip" dist-release/deckito-control.zip
cp scripts/get-deckito.sh dist-release/install.sh
(cd dist-release && shasum -a 256 deckito-linux-x86_64.tar.gz > deckito-linux-x86_64.tar.gz.sha256)
echo "built dist-release/deckito-linux-x86_64.tar.gz ($name)"
cat dist-release/deckito-linux-x86_64.tar.gz.sha256
