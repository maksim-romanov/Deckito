"""Deck-side daemon: turns commands read from a FIFO into virtual keyboard and mouse events.

It does not parse game state or schedule input; one command per line, run on its own thread.
"""

import os
import threading
import time
from pathlib import Path

from evdev import UInput, ecodes

KEYBOARD_KEYS = [
    ecodes.KEY_F15,
    ecodes.KEY_ENTER,
    ecodes.KEY_SPACE,
    ecodes.KEY_ESC,
    ecodes.KEY_UP,
    ecodes.KEY_DOWN,
    ecodes.KEY_LEFT,
    ecodes.KEY_RIGHT,
    ecodes.KEY_TAB,
    ecodes.KEY_W,
    ecodes.KEY_A,
    ecodes.KEY_S,
    ecodes.KEY_D,
    ecodes.KEY_E,
    ecodes.KEY_Q,
    ecodes.KEY_F,
    ecodes.KEY_R,
    ecodes.KEY_LEFTSHIFT,
    ecodes.KEY_LEFTCTRL,
    ecodes.KEY_BACKSPACE,
    ecodes.KEY_1,
    ecodes.KEY_2,
    ecodes.KEY_3,
    ecodes.KEY_4,
    ecodes.KEY_5,
    ecodes.KEY_X,
    ecodes.KEY_C,
    ecodes.KEY_V,
    ecodes.KEY_Z,
    ecodes.KEY_M,
    ecodes.KEY_I,
    ecodes.KEY_B,
    ecodes.KEY_G,
    ecodes.KEY_H,
]
keyboard = UInput({ecodes.EV_KEY: KEYBOARD_KEYS}, name="deckfg-keyboard")
mouse = UInput(
    {ecodes.EV_REL: [ecodes.REL_X, ecodes.REL_Y], ecodes.EV_KEY: [ecodes.BTN_LEFT, ecodes.BTN_RIGHT]},
    name="deckfg-mouse",
)
device_lock = threading.Lock()
HOLD_ARGUMENT_COUNT = 2
DEFAULT_HOLD_SECONDS = 0.1
FIFO_PATH = Path("/tmp/inputd.fifo")
if FIFO_PATH.exists():
    FIFO_PATH.unlink()
os.mkfifo(FIFO_PATH)
print("ready", flush=True)


def run_command(words: list[str], line: str) -> None:
    """Executes one input command (`key`, `mouse`, `click`, `quit`) on the virtual devices.

    Malformed commands are reported on stdout and skipped.
    """
    try:
        if words[0] == "key":
            code = getattr(ecodes, "KEY_" + words[1].upper())
            hold = float(words[2]) if len(words) > HOLD_ARGUMENT_COUNT else DEFAULT_HOLD_SECONDS
            with device_lock:
                keyboard.write(ecodes.EV_KEY, code, 1)
                keyboard.syn()
            time.sleep(hold)
            with device_lock:
                keyboard.write(ecodes.EV_KEY, code, 0)
                keyboard.syn()
        elif words[0] == "mouse":
            dx, dy, count, delay = int(words[1]), int(words[2]), int(words[3]), float(words[4])
            for _ in range(count):
                with device_lock:
                    if dx:
                        mouse.write(ecodes.EV_REL, ecodes.REL_X, dx)
                    if dy:
                        mouse.write(ecodes.EV_REL, ecodes.REL_Y, dy)
                    mouse.syn()
                time.sleep(delay)
        elif words[0] == "click":
            code = ecodes.BTN_LEFT if words[1] == "left" else ecodes.BTN_RIGHT
            hold = float(words[2]) if len(words) > HOLD_ARGUMENT_COUNT else DEFAULT_HOLD_SECONDS
            with device_lock:
                mouse.write(ecodes.EV_KEY, code, 1)
                mouse.syn()
            time.sleep(hold)
            with device_lock:
                mouse.write(ecodes.EV_KEY, code, 0)
                mouse.syn()
        elif words[0] == "quit":
            os._exit(0)
    except (AttributeError, IndexError, ValueError, OSError) as error:
        print("error", line, error, flush=True)


while True:
    with FIFO_PATH.open() as fifo:
        for line in fifo:
            words = line.split()
            if words:
                threading.Thread(target=run_command, args=(words, line), daemon=True).start()
