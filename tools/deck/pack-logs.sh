#!/bin/bash
# usage: pack-logs.sh [--apply]  -> gzip the text logs of closed sessions on the Deck (dry run without --apply)
APPLY=0; [ "$1" = "--apply" ] && APPLY=1
ssh -o BatchMode=yes deck "APPLY=$APPLY bash -s" <<'REMOTE'
pgrep -f "[R]DR2\.exe" >/dev/null && { echo "game is running, not touching logs"; exit 1; }
cd ~/.local/state/deck-framegen/logs || exit 1
before=$(du -sb . | cut -f1)
for dir in $(ls -td */ | tail -n +2); do
    dir=${dir%/}
    [ -e "$dir/.keep" ] && continue
    frames=$(ls "$dir"/frame-*.txt 2>/dev/null | wc -l)
    texts=$(ls "$dir"/layer.log "$dir"/counters.log "$dir"/images.log 2>/dev/null | wc -l)
    [ "$frames" -eq 0 ] && [ "$texts" -eq 0 ] && continue
    if [ "$APPLY" != 1 ]; then echo "would pack $dir: $frames frame files, $texts logs"; continue; fi
    if [ "$frames" -gt 0 ]; then
        (cd "$dir" && tar czf frames.tgz frame-*.txt && tar tzf frames.tgz | wc -l | grep -qx "$frames" && rm frame-*.txt) || rm -f "$dir/frames.tgz"
    fi
    for file in layer.log counters.log images.log; do
        [ -f "$dir/$file" ] && gzip -9 "$dir/$file"
    done
done
echo "logs: $before -> $(du -sb . | cut -f1) bytes"
REMOTE
