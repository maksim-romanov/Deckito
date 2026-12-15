#!/bin/bash
# usage: [LOCOMOTION=none|walk|run|gallop] [SWING=<pixels each way, default 2000>] capture-speed-sweep.sh <run-name> [pan-step]...
# Records one 4-frame burst per camera speed while a virtual mouse turns the camera without pauses
# (pan-step pixels per 16 ms, direction flips every 4 s; default 2 4 8 16 32 64), then copies the dumps to data/sweep/<run-name>/.
# RDR2 must be in free play (an open spot, not against a wall) with the layer, `recorder = true`, and at most 14 bursts of dump budget left.
# Each burst also keeps a screenshot (burst-NN.png) to label what was on screen.
# A burst is recorded only after two screenshots prove the picture is moving; otherwise the run stops.
# Each burst gives two triplets (frames F..F+2 and F+1..F+3) for the quality tools.
set -euo pipefail

run_name=${1:?run-name}
shift
speeds=("$@")
[ "${#speeds[@]}" -gt 0 ] || speeds=(2 4 8 16 32 64)

burst_frames=4
driver_unit=deckfg-camera
locomotion_file=/home/deck/.cache/deckfg-locomotion
locomotion=${LOCOMOTION:-none}
swing=${SWING:-2000}
swing_file=/home/deck/.cache/deckfg-swing
speed_file=/home/deck/.cache/deckfg-camera-speed
lead_seconds=3
gap_frames=600
output="data/sweep/$run_name"
remote_marker=/tmp/deckfg-sweep-marker

remote() { ssh -n -o BatchMode=yes deck "$@"; }
set_speed() { remote "printf '%s\n' $1 > $speed_file"; }
stop_driver() { remote "systemctl --user stop $driver_unit 2>/dev/null || true"; }

[ ! -e "$output" ] || { echo "$output exists"; exit 1; }
remote 'pgrep -x RDR2.exe >/dev/null' || { echo "RDR2 is not running"; exit 1; }

# shellcheck disable=SC2016 # expanded on the Deck
log_directory=$(remote 'dirname "$(ls -t ~/.local/state/deck-framegen/logs/*/counters.log | head -1)"')
mkdir -p "$output"
stop_driver
remote "mkdir -p ~/.cache && printf '%s\n' ${speeds[0]} > $speed_file && printf '%s\n' $locomotion > $locomotion_file && printf '%s\n' $swing > $swing_file"
scp -q tools/deck/camera_driver.py deck:camera_driver.py
remote "systemd-run --user --quiet --unit=$driver_unit python3 /home/deck/camera_driver.py"
sleep 3

current_frame() {
  remote "grep -o 'counters frame=[0-9]*' $log_directory/counters.log | tail -1" | cut -d= -f2
}

wait_until_frame() {
  while [ "$(current_frame)" -lt "$1" ]; do sleep 2; done
}

summary_count() {
  remote "grep -c record-summary $log_directory/layer.log || true"
}

collect() {
  remote "cd $log_directory && tar cf - \$(find . -name 'dump-*' -newer $remote_marker)" | tar xf - -C "$output"
  remote "cd $log_directory && sha256sum \$(find . -name 'dump-*.raw' -newer $remote_marker)" >"$output/.deck-sha256"
  (cd "$output" && shasum -a 256 -c .deck-sha256 >/dev/null) || { echo "CHECKSUM MISMATCH"; return 1; }
  remote "cat $log_directory/layer.log" >"$output/layer.log"
  rm -f "$output"/motion-?.png
  echo "copied $(find "$output" -name 'dump-*' | wc -l | tr -d ' ') files to $output; checksums match; Deck copies kept"
}

camera_is_moving() {
  for _ in 1 2 3; do
    tools/deck/screenshot.sh "$output/motion-a.png" >/dev/null 2>&1
    sleep 0.5
    tools/deck/screenshot.sh "$output/motion-b.png" >/dev/null 2>&1
    if motion=$(uv run python tools/deck/picture_motion.py "$output/motion-a.png" "$output/motion-b.png"); then
      brightness=${motion#* }
      return 0
    fi
    sleep 1
  done
  return 1
}

remote "touch $remote_marker"
trap 'stop_driver; collect' EXIT
cp /dev/null "$output/markers.jsonl"
burst_number=0
for speed in "${speeds[@]}"; do
  before=$(summary_count)
  frame=$(current_frame)
  set_speed "$speed"
  sleep "$lead_seconds"
  camera_is_moving || { echo "camera is not moving at speed $speed; no burst recorded"; exit 1; }
  burst_number=$((burst_number + 1))
  cp "$output/motion-b.png" "$output/burst-$(printf %02d "$burst_number").png"
  printf '{"frame": %s, "kind": "speed", "label": "%s", "brightness": %s, "locomotion": "%s"}\n' "$frame" "$speed" "$brightness" "$locomotion" >>"$output/markers.jsonl"
  remote "printf 'now:$burst_frames\n' > ~/.config/deck-framegen/dump_burst"
  for _ in $(seq 120); do
    sleep 2
    [ "$(summary_count)" -gt "$before" ] && break
  done
  [ "$(summary_count)" -gt "$before" ] || { echo "no record-summary for speed $speed"; exit 1; }
  echo "speed $speed: $(remote "grep 'record: armed' $log_directory/layer.log | tail -1" | cut -c1-60)"
  wait_until_frame $(($(current_frame) + gap_frames))
done
