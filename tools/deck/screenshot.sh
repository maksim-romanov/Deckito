#!/bin/bash
# usage: screenshot.sh <output.png>
# Saves one frame of what gamescope shows on the Deck, read from its PipeWire video node.
# Costs a few frames while the node is connected; do not call it inside a measurement window.
set -euo pipefail

output=${1:?output.png}
# shellcheck disable=SC2016 # expanded on the Deck
ssh -n -o BatchMode=yes deck 'export XDG_RUNTIME_DIR=/run/user/$(id -u)
node=$(pw-cli ls Node | awk "/^\tid /{id=\$2} /node.name = \"gamescope\"/{print id}" | tr -d ",")
rm -f /tmp/deckfg-shot.png
timeout 20 gst-launch-1.0 -q pipewiresrc path="$node" num-buffers=3 ! videoconvert ! pngenc snapshot=true ! filesink location=/tmp/deckfg-shot.png'
scp -q -o BatchMode=yes deck:/tmp/deckfg-shot.png "$output"
