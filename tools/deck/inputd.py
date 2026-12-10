import os
import threading
import time

from evdev import UInput
from evdev import ecodes as e

kb_keys = [getattr(e, n) for n in dir(e) if n.startswith("KEY_")][:0]
keys = [
    e.KEY_F15,
    e.KEY_ENTER,
    e.KEY_SPACE,
    e.KEY_ESC,
    e.KEY_UP,
    e.KEY_DOWN,
    e.KEY_LEFT,
    e.KEY_RIGHT,
    e.KEY_TAB,
    e.KEY_W,
    e.KEY_A,
    e.KEY_S,
    e.KEY_D,
    e.KEY_E,
    e.KEY_Q,
    e.KEY_F,
    e.KEY_R,
    e.KEY_LEFTSHIFT,
    e.KEY_LEFTCTRL,
    e.KEY_BACKSPACE,
    e.KEY_1,
    e.KEY_2,
    e.KEY_3,
    e.KEY_4,
    e.KEY_5,
    e.KEY_X,
    e.KEY_C,
    e.KEY_V,
    e.KEY_Z,
    e.KEY_M,
    e.KEY_I,
    e.KEY_B,
    e.KEY_G,
    e.KEY_H,
]
kb = UInput({e.EV_KEY: keys}, name="deckfg-kb")
pad = None
mouse = UInput({e.EV_REL: [e.REL_X, e.REL_Y], e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT]}, name="deckfg-mouse")
lock = threading.Lock()
path = "/tmp/inputd.fifo"
if os.path.exists(path):
    os.unlink(path)
os.mkfifo(path)
print("ready", flush=True)


def run(p, line):
    try:
        if p[0] == "key":
            code = getattr(e, "KEY_" + p[1].upper())
            hold = float(p[2]) if len(p) > 2 else 0.1
            with lock:
                kb.write(e.EV_KEY, code, 1)
                kb.syn()
            time.sleep(hold)
            with lock:
                kb.write(e.EV_KEY, code, 0)
                kb.syn()
        elif p[0] == "mouse":
            dx, dy, count, delay = int(p[1]), int(p[2]), int(p[3]), float(p[4])
            for _ in range(count):
                with lock:
                    if dx:
                        mouse.write(e.EV_REL, e.REL_X, dx)
                    if dy:
                        mouse.write(e.EV_REL, e.REL_Y, dy)
                    mouse.syn()
                time.sleep(delay)
        elif p[0] == "click":
            code = e.BTN_LEFT if p[1] == "left" else e.BTN_RIGHT
            hold = float(p[2]) if len(p) > 2 else 0.1
            with lock:
                mouse.write(e.EV_KEY, code, 1)
                mouse.syn()
            time.sleep(hold)
            with lock:
                mouse.write(e.EV_KEY, code, 0)
                mouse.syn()
        elif p[0] == "quit":
            os._exit(0)
    except Exception as ex:
        print("error", line, ex, flush=True)


while True:
    with open(path) as f:
        for line in f:
            p = line.split()
            if p:
                threading.Thread(target=run, args=(p, line), daemon=True).start()
