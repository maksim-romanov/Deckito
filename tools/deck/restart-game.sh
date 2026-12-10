#!/bin/bash
# kills RDR2 fully, relaunches via Steam, passes menus, waits for the world
ssh -o BatchMode=yes deck 'for p in "[R]DR2.exe" "[P]layRDR2.exe" "[L]auncher.exe"; do pkill -f "$p"; done; for i in $(seq 1 30); do pgrep -f "[S]teamLaunch AppId=1174180" >/dev/null || break; sleep 2; done; sleep 4; (DISPLAY=:0 setsid steam steam://rungameid/1174180 >/dev/null 2>&1 &); sleep 85; echo "key enter 0.15" > /tmp/inputd.fifo; sleep 60; echo "key enter 0.15" > /tmp/inputd.fifo; sleep 80; D=$(ls -td ~/.local/state/deck-framegen/logs/*/ | head -1); grep -a "layer build" ${D}layer.log | cut -c1-45'
