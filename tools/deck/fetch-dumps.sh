#!/bin/bash
# usage: fetch-dumps.sh <deck-session-pid> <name> [--delete]
# Copies the missing frame dumps of one Deck session to data/diag/<name>, checks every file by SHA-256 and,
# with --delete, removes the verified raw files on the Deck. Without --delete it only copies and checks.
pid=${1:?session pid}; name=${2:?name}; delete=$3
ssh -o BatchMode=yes deck 'pgrep -f "[R]DR2\.exe" >/dev/null' && { echo "game is running"; exit 1; }
dest="data/diag/$name"; mkdir -p "$dest"
remote="~/.local/state/deck-framegen/logs/$pid"
ssh -o BatchMode=yes deck "cd $remote && sha256sum dump-*.raw" > "$dest/.deck-sha256" || { echo "no dumps in session $pid"; exit 1; }
missing=$(awk '{print $2}' "$dest/.deck-sha256" | while read -r file; do [ -f "$dest/$file" ] || echo "$file"; done)
echo "$(wc -l < "$dest/.deck-sha256" | tr -d ' ') files on the Deck, $(echo "$missing" | grep -c .) missing here"
[ -n "$missing" ] && echo "$missing" | ssh -o BatchMode=yes deck "cd $remote && tar cf - -T -" | tar xf - -C "$dest"
if (cd "$dest" && shasum -a 256 -c .deck-sha256 >/dev/null 2>&1); then
  echo "all files match on the Mac"
else
  echo "CHECKSUM MISMATCH: nothing removed"; (cd "$dest" && shasum -a 256 -c .deck-sha256 2>&1 | grep -v ": OK" | head -5); exit 1
fi
if [ "$delete" = "--delete" ]; then
  ssh -o BatchMode=yes deck "cd $remote && rm -f dump-*.raw" && echo "raw files removed on the Deck"
else
  echo "nothing removed (add --delete)"
fi
