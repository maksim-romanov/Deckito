"""Turns the camera without pauses and moves the hero with a virtual mouse and keyboard; runs on the Deck.

The step size (pixels per tick) is read from SPEED_FILE on every tick, so a change of speed never
stops the camera. The direction flips after the pixels of travel in SWING_FILE (default 2000),
so every speed sweeps the same view.
LOCOMOTION_FILE holds none, walk, run or gallop; the keys are released when the driver stops.
Stop it with `systemctl --user stop`.
"""

import signal
import time
from pathlib import Path

from evdev import UInput  # ty: ignore[import-not-found]  # evdev is installed on the Deck only
from evdev import ecodes as codes  # ty: ignore[import-not-found]  # evdev is installed on the Deck only

SPEED_FILE = Path.home() / ".cache" / "deckfg-camera-speed"
LOCOMOTION_FILE = Path.home() / ".cache" / "deckfg-locomotion"
SWING_FILE = Path.home() / ".cache" / "deckfg-swing"
TICK_SECONDS = 0.016
DEFAULT_SWING_PIXELS = 2000
DEFAULT_STEP = 20
GALLOP_TAP_TICKS = 25
GALLOP_PRESS_TICKS = 6
HELD_KEYS = {
    "none": (),
    "walk": (codes.KEY_W,),
    "run": (codes.KEY_W, codes.KEY_LEFTSHIFT),
    "gallop": (codes.KEY_W,),
}
ALL_KEYS = [codes.KEY_W, codes.KEY_LEFTSHIFT, codes.KEY_SPACE]


def read_step() -> int:
    try:
        return int(SPEED_FILE.read_text().strip())
    except (OSError, ValueError):
        return DEFAULT_STEP


def read_swing() -> int:
    try:
        return int(SWING_FILE.read_text().strip())
    except (OSError, ValueError):
        return DEFAULT_SWING_PIXELS


def read_locomotion() -> str:
    try:
        mode = LOCOMOTION_FILE.read_text().strip()
    except OSError:
        return "none"
    return mode if mode in HELD_KEYS else "none"


def stop_on_signal(_signal_number: int, _frame: object) -> None:
    raise SystemExit


def main() -> None:
    signal.signal(signal.SIGTERM, stop_on_signal)
    capabilities = {codes.EV_REL: [codes.REL_X, codes.REL_Y], codes.EV_KEY: [codes.BTN_LEFT, codes.BTN_RIGHT]}
    mouse = UInput(capabilities, name="deckfg-camera")
    keyboard = UInput({codes.EV_KEY: ALL_KEYS}, name="deckfg-camera-keys")
    direction = 1
    travelled = 0
    tick = 0
    pressed: set[int] = set()
    next_tick = time.monotonic()
    print("ready", flush=True)
    try:
        while True:
            step = read_step()
            if travelled >= read_swing():
                direction = -direction
                travelled = 0
            travelled += step
            mouse.write(codes.EV_REL, codes.REL_X, direction * step)
            mouse.syn()
            mode = read_locomotion()
            wanted: set[int] = set(HELD_KEYS[mode])
            if mode == "gallop" and tick % GALLOP_TAP_TICKS < GALLOP_PRESS_TICKS:
                wanted.add(codes.KEY_SPACE)
            for key in wanted - pressed:
                keyboard.write(codes.EV_KEY, key, 1)
            for key in pressed - wanted:
                keyboard.write(codes.EV_KEY, key, 0)
            keyboard.syn()
            pressed = wanted
            tick += 1
            next_tick += TICK_SECONDS
            time.sleep(max(0.0, next_tick - time.monotonic()))
    finally:
        for key in ALL_KEYS:
            keyboard.write(codes.EV_KEY, key, 0)
        keyboard.syn()


if __name__ == "__main__":
    main()
