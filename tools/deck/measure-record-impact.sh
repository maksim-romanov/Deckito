#!/bin/bash
# usage: measure-record-impact.sh <run-name> <events-per-condition> <condition>...
# Conditions: generation (profile mode = present) and capture-only (mode = off). RDR2 must be running with the layer,
# standing in a safe spot, with `recorder = true` and `telemetry = true` in its profile. CAMERA_PAN=1 pans the camera
# with a virtual mouse, PAN_STEP pixels per 16 ms (default 15, about 50 degrees a second in RDR2); otherwise the player
# moves the camera.
# Per condition it alternates real 4-frame bursts with placebo events and samples the system once a second.
# It then copies everything to data/impact/<run-name>/ and restores the profile.
set -euo pipefail

run_name=${1:?run-name}
events=${2:?events-per-condition}
shift 2
conditions=("$@")
[ "${#conditions[@]}" -gt 0 ] || { echo "give at least one condition"; exit 1; }

burst_frames=4
warmup_frames=5400
settle_frames=300
gap_frames=900
budget_bursts=14
pan_step=${PAN_STEP:-15}
output="data/impact/$run_name"
# shellcheck disable=SC2016 # expanded on the Deck
remote_profile='$HOME/.config/deck-framegen/profiles/rdr2.toml'
remote_backup="/tmp/deckfg-impact-$run_name.toml"
units=()

remote() { ssh -n -o BatchMode=yes deck "$@"; }

[ $((events * ${#conditions[@]})) -le "$budget_bursts" ] || {
  echo "more than $budget_bursts bursts would pass the 1 GiB dump budget of one game process"
  exit 1
}
[ ! -e "$output" ] || { echo "$output exists"; exit 1; }
remote 'pgrep -x RDR2.exe >/dev/null' || { echo "RDR2 is not running"; exit 1; }
remote "grep -qE '^recorder = true' $remote_profile && grep -qE '^telemetry = true' $remote_profile" ||
  { echo "the profile needs recorder = true and telemetry = true"; exit 1; }

# shellcheck disable=SC2016 # expanded on the Deck
log_directory=$(remote 'dirname "$(ls -t ~/.local/state/deck-framegen/logs/*/counters.log | head -1)"')
mkdir -p "$output"

current_frame() {
  remote "grep -o 'counters frame=[0-9]*' $log_directory/counters.log | tail -1" | cut -d= -f2
}

wait_until_frame() {
  while [ "$(current_frame)" -lt "$1" ]; do sleep 2; done
}

write_marker() {
  printf '%s\n' "$1" >>"$output/markers.jsonl"
}

summary_count() {
  remote "grep -c record-summary $log_directory/layer.log || true"
}

start_unit() {
  remote "systemctl --user stop $1 2>/dev/null; systemctl --user reset-failed $1 2>/dev/null; systemd-run --user --quiet --unit=$1 ${*:2}"
  units+=("$1")
}

cleanup() {
  for unit in "${units[@]}"; do
    remote "systemctl --user stop $unit 2>/dev/null || true"
  done
  remote "[ ! -f $remote_backup ] || cp -p $remote_backup $remote_profile" || echo "PROFILE NOT RESTORED: $remote_backup"
}

remote "cp -p $remote_profile $remote_backup"
trap cleanup EXIT
cp /dev/null "$output/markers.jsonl"

scp -q -o BatchMode=yes tools/deck/sample_system.py deck:/tmp/deckfg-sample-system.py
remote 'rm -f /tmp/deckfg-system.jsonl'
start_unit deckfg-sampler python3 /tmp/deckfg-sample-system.py --output /tmp/deckfg-system.jsonl

if [ "${CAMERA_PAN:-0}" = 1 ]; then
  if ! remote 'pgrep -f "[i]nputd.py" >/dev/null'; then
    start_unit deckfg-inputd python3 "\$HOME/inputd.py"
    sleep 2
  fi
  remote 'test -p /tmp/inputd.fifo' || { echo "inputd did not create /tmp/inputd.fifo"; exit 1; }
  start_unit deckfg-pan bash -c "'while :; do printf \"mouse $pan_step 0 150 0.016\n\" >/tmp/inputd.fifo; sleep 2.5; printf \"mouse -$pan_step 0 150 0.016\n\" >/tmp/inputd.fifo; sleep 2.5; done'"
fi
remote 'systemctl --user is-active deckfg-sampler' || { echo "the sampler is not running"; exit 1; }

start_frame=$(current_frame)
echo "warming up for $warmup_frames frames"
wait_until_frame $((start_frame + warmup_frames))

for condition in "${conditions[@]}"; do
  case "$condition" in
    generation) mode=present ;;
    capture-only) mode=off ;;
    *) echo "unknown condition $condition"; exit 1 ;;
  esac
  remote "sed -i 's/^mode = .*/mode = $mode/' $remote_profile"
  frame=$(current_frame)
  write_marker "{\"frame\": $frame, \"kind\": \"condition\", \"label\": \"$condition\"}"
  echo "$condition from frame $frame"
  wait_until_frame $((frame + settle_frames))
  for event in $(seq "$events"); do
    before=$(summary_count)
    remote "printf 'now:$burst_frames\n' > ~/.config/deck-framegen/dump_burst"
    for _ in $(seq 120); do
      sleep 2
      [ "$(summary_count)" -gt "$before" ] && break
    done
    [ "$(summary_count)" -gt "$before" ] || { echo "no record-summary after 4 minutes"; exit 1; }
    frame=$(current_frame)
    wait_until_frame $((frame + gap_frames))
    frame=$(current_frame)
    write_marker "{\"frame\": $frame, \"kind\": \"placebo\", \"frames\": $burst_frames}"
    echo "$condition event $event: burst and placebo done at frame $frame"
    wait_until_frame $((frame + gap_frames))
  done
done

end_frame=$(current_frame)
for file in frame-clock.bin layer.log counters.log; do
  remote "cat $log_directory/$file" >"$output/$file"
done
remote 'cat /tmp/deckfg-system.jsonl' >"$output/system.jsonl"
remote "cat $remote_backup" >"$output/profile.toml"
{
  printf '{"run": "%s", "conditions": "%s", "events": %s, "burst_frames": %s,\n' "$run_name" "${conditions[*]}" "$events" "$burst_frames"
  printf ' "start_frame": %s, "end_frame": %s, "layer_sha256": "%s", "kernel": "%s", "repository_commit": "%s"}\n' \
    "$start_frame" "$end_frame" \
    "$(remote 'sha256sum ~/.local/share/deck-framegen/libfg_layer.so' | cut -d' ' -f1)" \
    "$(remote 'uname -r')" "$(git rev-parse --short HEAD)"
} >"$output/manifest.json"
(cd "$output" && shasum -a 256 -- * >SHA256SUMS)
echo "dump size left on the Deck: $(remote "du -sh $log_directory | cut -f1")"
echo "done: $output"
echo "analyse: uv run fg-record-impact --run $output"
