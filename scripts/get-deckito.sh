#!/bin/bash
# Downloads a Deckito release, verifies it and runs its installer. Run it on the Deck:
#   curl -fsSL https://github.com/maksim-romanov/Deckito-LFG/releases/latest/download/install.sh | bash
#   VERSION=v0.1.0 ... | bash                   a specific release
#   ... | bash -s -- --with-plugin|--layer-only   override the default (plugin when Decky is installed)
set -euo pipefail

repository="maksim-romanov/Deckito-LFG"
asset="deckito-linux-x86_64.tar.gz"
version="${VERSION:-latest}"
if [ "$version" = latest ]; then
  base="https://github.com/$repository/releases/latest/download"
else
  case "$version" in
    *[!A-Za-z0-9._-]*) echo "invalid VERSION: $version" >&2; exit 2 ;;
  esac
  base="https://github.com/$repository/releases/download/$version"
fi

mode="${1:-}"
if [ -z "$mode" ]; then
  if [ -d "$HOME/homebrew/plugins" ]; then mode=--with-plugin; else mode=--layer-only; fi
fi
case "$mode" in
  --with-plugin) install_args=(--with-plugin) ;;
  --layer-only) install_args=() ;;
  *) echo "usage: install.sh [--with-plugin|--layer-only]" >&2; exit 2 ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
curl -fsSL -o "$asset" "$base/$asset"
curl -fsSL -o "$asset.sha256" "$base/$asset.sha256"
sha256sum -c --quiet "$asset.sha256"
tar xzf "$asset"
cd deckito-*/
echo "installing $(cat VERSION)"
./install.sh "${install_args[@]}"
