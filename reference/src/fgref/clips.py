"""Frame triplets from real 60 FPS clips: inputs are `gap` frames apart, truth is the middle one."""

from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

import cv2
import numpy as np


@dataclass(frozen=True, slots=True, kw_only=True)
class TripletOptions:
    width: int = 480
    gap: int = 2
    samples: int = 12
    window: int = 40
    scene_cut: float = 0.25
    duplicate: float = 0.0015
    first_frame: int = 30


def read_frames(path: Path, width: int, start: int = 0, count: int | None = None) -> list[np.ndarray]:
    capture = cv2.VideoCapture(str(path))
    capture.set(cv2.CAP_PROP_POS_FRAMES, start)
    frames = []
    while count is None or len(frames) < count:
        has_frame, frame = capture.read()
        if not has_frame:
            break
        height = round(frame.shape[0] * width / frame.shape[1])
        frame = cv2.resize(frame, (width, height), interpolation=cv2.INTER_AREA)
        frames.append(cv2.cvtColor(frame, cv2.COLOR_BGR2RGB).astype(np.float32) / 255.0)
    capture.release()
    return frames


def triplets(
    path: Path, *, options: TripletOptions | None = None
) -> Iterator[tuple[np.ndarray, np.ndarray, np.ndarray]]:
    """Yields (previous, middle, current) triplets sampled from a video.

    Scene cuts and near-duplicate frames are skipped; frames are float RGB at `options.width`.
    """
    options = options or TripletOptions()
    gap = options.gap
    frame_count = int(cv2.VideoCapture(str(path)).get(cv2.CAP_PROP_FRAME_COUNT))
    start_frames = np.linspace(options.first_frame, frame_count - options.window - 30, options.samples).astype(int)
    for start in start_frames:
        frames = read_frames(path, options.width, int(start), options.window)
        for offset in range(0, len(frames) - gap, max(gap, 1) * 6):
            previous, current = frames[offset], frames[offset + gap]
            middle = frames[offset + gap // 2]
            if np.abs(previous - current).mean() > options.scene_cut:
                continue
            if min(np.abs(previous - middle).mean(), np.abs(middle - current).mean()) < options.duplicate:
                continue
            yield previous, middle, current
