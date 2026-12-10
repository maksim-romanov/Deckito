#!/bin/bash
# usage: flips.sh "<profile extra>" label
ssh -o BatchMode=yes deck "printf '$1' > ~/.config/deck-framegen/profiles/rdr2.toml"; sleep 7
ssh -o BatchMode=yes deck 'export XDG_RUNTIME_DIR=/run/user/1000 GAMESCOPE_WAYLAND_DISPLAY=gamescope-0
g(){ gamescopectl backend_info 2>&1 | grep "Completed" | grep -o "[0-9]*$"; }
a=$(g); s=$(date +%s.%N); sleep 10; b=$(g); e=$(date +%s.%N)
python3 -c "print(round(($b-$a)/($e-$s),1))"' | awk -v l="$2" '{printf "%s: flips/s %s\n", l, $0}'
