#!/bin/bash
# usage: measure.sh "<profile extra lines>" label  -> real/s shown/s flips/s over 10 s
BASE='mode = present\nreal_fps_limit = 0\noverlay = true\ngenerated_marker = true\nforce_fifo = true\n'
ssh -o BatchMode=yes deck "printf '$BASE$1' > ~/.config/deck-framegen/profiles/rdr2.toml"; sleep 7
ssh -o BatchMode=yes deck 'export XDG_RUNTIME_DIR=/run/user/1000 GAMESCOPE_WAYLAND_DISPLAY=gamescope-0
D=$(for d in $(ls -td ~/.local/state/deck-framegen/logs/*/ | head -8); do grep -q "process=RDR2" ${d}layer.log 2>/dev/null && [ -f ${d}counters.log ] && { echo $d; break; }; done)
g(){ gamescopectl backend_info 2>&1 | grep Completed | grep -o "[0-9]*$"; }
c(){ tail -1 ${D}counters.log | sed "s/counters //"; }
a=$(g); c1=$(c); sleep 10; b=$(g); c2=$(c)
python3 ~/rates.py "$a" "$b" "$c1" "$c2"'
