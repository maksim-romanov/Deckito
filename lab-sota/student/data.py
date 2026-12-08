"""Cached training crops: raw frames, classical flows and the true middle frame."""

import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import cv2
import numpy as np
import torch
from torch import Tensor
from torch.nn import functional

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "reference" / "src"))
from fgref.clips import read_frames  # noqa: E402
from fgref.flow import estimate_flow_dis  # noqa: E402

DECK = ROOT / "data" / "deck"
CACHE = ROOT / "data" / "student2"
TRAIN_CLIPS = ("bayou_night", "denis_fp", "denis_rain_night", "denis_winter", "forest_fog", "freeroam",
               "horse_rain", "outskirts", "pc60_a", "pc60_b")
HOLDOUT_CLIPS = ("part2",)
UNRELIABLE_CLIPS = ("town_shootout", "denis_part49")
TRAIN_FRAMES = (30, 1260)
VALIDATION_FRAMES = (1300, 1780)
CROP = 320
SCENE_CUT = 0.25
DUPLICATE = 0.0015
FIELDS = ("previous", "current", "truth", "forward_flow", "backward_flow")


def _sample_clip(arguments: tuple[str, str, int, int, int, int]) -> Path:
    clip, split, low, high, count, seed = arguments
    destination = CACHE / f"{clip}-{split}.npz"
    if destination.exists():
        return destination
    generator = np.random.default_rng(seed)
    collected: dict[str, list[np.ndarray]] = {field: [] for field in FIELDS}
    while len(collected["truth"]) < count:
        start = int(generator.integers(low, high))
        frames = read_frames(DECK / f"{clip}.mp4", 1280, start, 3)
        if len(frames) < 3:
            continue
        previous, truth, current = frames
        if np.abs(previous - current).mean() > SCENE_CUT:
            continue
        if min(np.abs(previous - truth).mean(), np.abs(truth - current).mean()) < DUPLICATE:
            continue
        top = int(generator.integers(0, previous.shape[0] - CROP + 1))
        left = int(generator.integers(0, previous.shape[1] - CROP + 1))
        window = (slice(top, top + CROP), slice(left, left + CROP))
        previous, truth, current = previous[window], truth[window], current[window]
        forward = estimate_flow_dis(previous, current)
        backward = estimate_flow_dis(current, previous)
        half = (CROP // 2, CROP // 2)
        for field, value in zip(FIELDS, (previous, current, truth, cv2.resize(forward, half),
                                         cv2.resize(backward, half))):
            collected[field].append(value)
    CACHE.mkdir(parents=True, exist_ok=True)
    np.savez(destination, **{
        field: (np.stack(values).astype(np.float16) if field.endswith("flow")
                else (np.clip(np.stack(values), 0, 1) * 255 + 0.5).astype(np.uint8))
        for field, values in collected.items()})
    return destination


def build_cache(per_clip_train: int = 200, per_clip_validation: int = 60) -> None:
    jobs = []
    for index, clip in enumerate(TRAIN_CLIPS):
        jobs.append((clip, "train", *TRAIN_FRAMES, per_clip_train, 1000 + index))
        jobs.append((clip, "validation", *VALIDATION_FRAMES, per_clip_validation, 2000 + index))
    with ProcessPoolExecutor() as pool:
        for path in pool.map(_sample_clip, jobs):
            print("cached", path.name, flush=True)


def load_split(split: str, device: torch.device) -> dict[str, Tensor]:
    arrays: dict[str, list[np.ndarray]] = {field: [] for field in FIELDS}
    for clip in TRAIN_CLIPS:
        with np.load(CACHE / f"{clip}-{split}.npz") as stored:
            for field in FIELDS:
                arrays[field].append(stored[field])
    return {field: torch.from_numpy(np.concatenate(values)).to(device) for field, values in arrays.items()}


def make_batch(split: dict[str, Tensor], indices: Tensor, crop: int | None,
               generator: torch.Generator | None) -> tuple[tuple[Tensor, ...], Tensor]:
    size = split["truth"].shape[1]
    top = left = 0
    if crop is not None and generator is not None:
        top = int(torch.randint(0, (size - crop) // 2 + 1, (1,), generator=generator)) * 2
        left = int(torch.randint(0, (size - crop) // 2 + 1, (1,), generator=generator)) * 2
    extent = crop or size

    def image(field: str) -> Tensor:
        return split[field][indices][:, top:top + extent, left:left + extent].permute(0, 3, 1, 2).float() / 255.0

    def flow(field: str) -> Tensor:
        half = split[field][indices][:, top // 2:(top + extent) // 2, left // 2:(left + extent) // 2]
        return functional.interpolate(half.permute(0, 3, 1, 2).float(), scale_factor=2,
                                      mode="bilinear", align_corners=False)

    inputs = (image("previous"), image("current"), flow("forward_flow"), flow("backward_flow"))
    truth = image("truth")
    if generator is not None and bool(torch.randint(0, 2, (1,), generator=generator)):
        previous, current, forward, backward = (tensor.flip(-1) for tensor in inputs)
        forward, backward = forward * torch.tensor([-1.0, 1.0], device=forward.device).view(1, 2, 1, 1), \
            backward * torch.tensor([-1.0, 1.0], device=backward.device).view(1, 2, 1, 1)
        inputs = (previous, current, forward, backward)
        truth = truth.flip(-1)
    return inputs, truth
