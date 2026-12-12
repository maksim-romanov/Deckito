#!/usr/bin/env bash
# Runs the real shaders on lavapipe (a CPU Vulkan driver in an Alpine container) and compares the
# result with the local GPU, so the check does not depend on a hand-written copy of the shaders.
#   quality/lavapipe/run.sh [DUMP_DIR [FRAME ...]]    default: data/diag/163060 8311 8312 8320 8325
# Needs Docker, the recorded dumps (a directory inside the repository) and a local Vulkan GPU.
set -euo pipefail
cd "$(dirname "$0")/../.."

dumps="${1:-data/diag/163060}"
[ $# -gt 0 ] && shift
if [ $# -gt 0 ]; then frames=("$@"); else frames=(8311 8312 8320 8325); fi

output="$(mktemp -d)"
trap 'rm -rf "$output"' EXIT

docker build --quiet --tag deckito-lavapipe quality/lavapipe >/dev/null
cargo build --release --quiet -p fg-bench
docker run --rm \
  --volume "$PWD":/source:ro --volume "$PWD/$dumps":/dumps:ro --volume "$output":/output \
  --volume deckito-lavapipe-target:/target \
  --env CARGO_TARGET_DIR=/target \
  deckito-lavapipe sh -ec '
    export VK_ICD_FILENAMES="$(ls /usr/share/vulkan/icd.d/lvp_icd.*.json)"
    cd /source && cargo build --release --locked --quiet -p fg-bench
    for first in "$@"; do
      previous="$(printf "%06d" "$first")"; current="$(printf "%06d" $((first + 1)))"
      /target/release/fg-bench \
        --previous /dumps/dump-$previous-copy_hudless.raw --current /dumps/dump-$current-copy_hudless.raw \
        --velocity /dumps/dump-$current-copy_velocity.raw --presented /dumps/dump-$current-swapchain.raw \
        --depth-previous /dumps/dump-$previous-copy_depth.raw --depth-current /dumps/dump-$current-copy_depth.raw \
        --output "/output/lavapipe-$first.rgba" --iterations 1 >/dev/null
    done' sh "${frames[@]}"

uv run python -m fgref.lavapipe_match "$dumps" "$output" "${frames[@]}"
