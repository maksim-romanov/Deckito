#!/bin/bash
# Regression gate for the generator. Needs the recorded dumps in data/ (never committed).
#   ./gate.sh            t=0.5 output on one recorded pair must hash to golden.sha256, and
#                        two frames from one recording must equal two single-frame runs
#   ./gate.sh --update   record a new golden hash (only after a deliberate quality change)
set -euo pipefail
cd "$(dirname "$0")/.."
bench=target/release/fg-bench
dumps=data/diag/163060
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

run() {
  "$bench" --previous $dumps/dump-210060-copy_hudless.raw --current $dumps/dump-210061-copy_hudless.raw \
    --velocity $dumps/dump-210061-copy_velocity.raw --presented $dumps/dump-210061-swapchain.raw \
    --depth-previous $dumps/dump-210060-copy_depth.raw --depth-current $dumps/dump-210061-copy_depth.raw \
    --iterations 1 "$@" >/dev/null
}

run --t 0.5 --output "$work/half.raw"
actual="$(shasum -a 256 "$work/half.raw" | cut -d' ' -f1)"
if [ "${1:-}" = "--update" ]; then
  echo "$actual" > quality/golden.sha256
  echo "golden updated: $actual"
  exit 0
fi

expected="$(cat quality/golden.sha256)"
if [ "$actual" != "$expected" ]; then
  echo "gate FAILED: t=0.5 output changed ($actual, expected $expected)" >&2
  exit 1
fi

run --ts 0.3333,0.6667 --output "$work/both.raw"
run --t 0.3333 --output "$work/first.raw"
run --t 0.6667 --output "$work/second.raw"
if ! cmp -s "$work/both.raw" "$work/first.raw" || ! cmp -s "$work/both.raw.1" "$work/second.raw"; then
  echo "gate FAILED: a two-slot recording differs from two single-slot runs" >&2
  exit 1
fi
echo "gate ok: t=0.5 unchanged, two-slot recording identical to single runs"
