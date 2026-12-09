#!/bin/bash
ssh -o BatchMode=yes deck 'export XDG_RUNTIME_DIR=/run/user/1000; GAMESCOPE_WAYLAND_DISPLAY=gamescope-0 gamescopectl screenshot /tmp/sx.png >/dev/null 2>&1; sleep 1; pgrep -af "[R]DR2.exe" | wc -l' 
scp -q deck:/tmp/sx.png sx.png && python3 -I -c "
from PIL import Image
Image.open('sx.png').convert('RGB').resize((640,400)).save('sxv.png')"
