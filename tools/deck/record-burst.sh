#!/bin/bash
# usage: record-burst.sh <name> [frames] [lead_seconds]
# Arms the layer's burst recorder on the Deck, waits for the summary and copies the frames to data/diag/<name>.
# Without a lead the burst starts in about 90 frames; with one it starts that many seconds from now (at 30 real fps).
name=${1:?name}
frames=${2:-20}
lead=${3:-}
start=now
if [ -n "$lead" ]; then
  current=$(ssh -o BatchMode=yes deck 'f=$(ls -t ~/.local/state/deck-framegen/logs/*/counters.log | head -1); tail -1 "$f"' | sed 's/.*frame=\([0-9]*\).*/\1/')
  start=$((current + lead * 30))
fi
ssh -o BatchMode=yes deck 'mkdir -p ~/.cache && touch ~/.cache/record-burst-marker'
before=$(ssh -o BatchMode=yes deck 'f=$(ls -t ~/.local/state/deck-framegen/logs/*/counters.log | head -1); grep -c record-summary "$(dirname "$f")/layer.log"')
ssh -o BatchMode=yes deck "printf '$start:$frames\n' > ~/.config/deck-framegen/dump_burst"
echo "armed: $frames frames from $start"
for _ in $(seq 120); do
  sleep 2
  directory=$(ssh -o BatchMode=yes deck 'dirname "$(ls -t ~/.local/state/deck-framegen/logs/*/counters.log | head -1)"')/
  [ "$(ssh -o BatchMode=yes deck "grep -c record-summary ${directory}layer.log")" -gt "$before" ] || continue
  summary=$(ssh -o BatchMode=yes deck "grep record-summary ${directory}layer.log | tail -1")
  break
done
[ -n "$summary" ] || { echo "no summary after 4 minutes"; exit 1; }
echo "$summary"
mkdir -p "data/diag/$name"
ssh -o BatchMode=yes deck "cd ${directory} && tar cf - \$(find . -name 'dump-*' -newer ~/.cache/record-burst-marker)" | tar xf - -C "data/diag/$name"
echo "copied $(ls "data/diag/$name" | wc -l | tr -d ' ') files to data/diag/$name"
ssh -o BatchMode=yes deck "cd ${directory} && sha256sum \$(find . -name 'dump-*.raw' -newer ~/.cache/record-burst-marker)" > "data/diag/$name/.deck-sha256"
if (cd "data/diag/$name" && shasum -a 256 -c .deck-sha256 >/dev/null 2>&1); then
  ssh -o BatchMode=yes deck "cd ${directory} && rm -f \$(find . -name 'dump-*.raw' -newer ~/.cache/record-burst-marker)"
  echo "checksums match: raw files removed on the Deck"
else
  echo "CHECKSUM MISMATCH: nothing removed on the Deck"; exit 1
fi
