"""Procedural test scenes with known ground truth: frames at t=0, 1, 2 plus the exact flow."""

from dataclasses import dataclass

import cv2
import numpy as np

Velocity = tuple[float, float]

OBJECT_ALPHA_THRESHOLD = 0.5


@dataclass(frozen=True)
class SceneSpec:
    width: int = 320
    height: int = 192
    background_velocity: Velocity = (4.0, -2.0)
    object_velocity: Velocity | None = (-10.0, 6.0)
    object_radius: int = 28
    hud: bool = False
    seed: int = 7


@dataclass(frozen=True)
class Triplet:
    previous: np.ndarray
    middle: np.ndarray
    current: np.ndarray
    flow: np.ndarray
    occlusion_zone: np.ndarray
    hud_mask: np.ndarray


def _texture(height: int, width: int, random_generator: np.random.Generator) -> np.ndarray:
    image = np.zeros((height, width, 3), dtype=np.float32)
    total = 0.0
    for cell in (4, 8, 16, 32, 64):
        weight = 1.0 / np.sqrt(cell)
        noise = random_generator.random((height // cell + 2, width // cell + 2, 3)).astype(np.float32)
        image += weight * cv2.resize(noise, (width, height), interpolation=cv2.INTER_CUBIC)
        total += weight
    image /= total
    low, high = np.percentile(image, (1, 99))
    return np.clip((image - low) / (high - low), 0.0, 1.0).astype(np.float32)


def _translate(image: np.ndarray, shift_x: float, shift_y: float) -> np.ndarray:
    matrix = np.array([[1, 0, shift_x], [0, 1, shift_y]], dtype=np.float32)
    height, width = image.shape[:2]
    return cv2.warpAffine(image, matrix, (width, height), flags=cv2.INTER_CUBIC, borderMode=cv2.BORDER_REFLECT_101)


def _disc_alpha(spec: SceneSpec, step: int) -> np.ndarray:
    if spec.object_velocity is None:
        msg = "scene spec has no object_velocity"
        raise ValueError(msg)
    center_x = spec.width * 0.5 + step * spec.object_velocity[0]
    center_y = spec.height * 0.5 + step * spec.object_velocity[1]
    ys, xs = np.mgrid[0 : spec.height, 0 : spec.width].astype(np.float32)
    distance = np.hypot(xs - center_x, ys - center_y)
    return np.clip(spec.object_radius - distance + 0.5, 0.0, 1.0).astype(np.float32)


def _hud(spec: SceneSpec) -> tuple[np.ndarray, np.ndarray]:
    mask = np.zeros((spec.height, spec.width), dtype=np.uint8)
    cv2.rectangle(mask, (8, 8), (88, 22), 1, -1)
    cv2.rectangle(mask, (spec.width - 60, spec.height - 24), (spec.width - 8, spec.height - 8), 1, -1)
    cv2.line(mask, (spec.width // 2 - 8, spec.height // 2), (spec.width // 2 + 8, spec.height // 2), 1, 1)
    cv2.line(mask, (spec.width // 2, spec.height // 2 - 8), (spec.width // 2, spec.height // 2 + 8), 1, 1)
    gradient = np.linspace(0.25, 0.95, spec.width, dtype=np.float32)[None, :, None]
    color = np.broadcast_to(gradient, (spec.height, spec.width, 3)).copy()
    return mask.astype(bool), color


def make_triplet(spec: SceneSpec = SceneSpec()) -> Triplet:
    """Builds a synthetic triplet with known velocity, occlusion zone and optional HUD from `spec`.

    Deterministic for a given `spec.seed`.
    """
    random_generator = np.random.default_rng(spec.seed)
    background = _texture(spec.height, spec.width, random_generator)
    object_texture = _texture(spec.height, spec.width, random_generator)
    hud_mask, hud_color = _hud(spec)

    frames = []
    alphas = []
    for step in range(3):
        frame = _translate(background, step * spec.background_velocity[0], step * spec.background_velocity[1])
        if spec.object_velocity is not None:
            alpha = _disc_alpha(spec, step)
            texture = _translate(object_texture, step * spec.object_velocity[0], step * spec.object_velocity[1])
            frame = frame * (1 - alpha[..., None]) + texture * alpha[..., None]
        else:
            alpha = np.zeros((spec.height, spec.width), dtype=np.float32)
        if spec.hud:
            frame = np.where(hud_mask[..., None], hud_color, frame)
        frames.append(frame.astype(np.float32))
        alphas.append(alpha)

    flow = np.empty((spec.height, spec.width, 2), dtype=np.float32)
    flow[..., 0] = 2 * spec.background_velocity[0]
    flow[..., 1] = 2 * spec.background_velocity[1]
    if spec.object_velocity is not None:
        inside = alphas[0] > OBJECT_ALPHA_THRESHOLD
        flow[inside, 0] = 2 * spec.object_velocity[0]
        flow[inside, 1] = 2 * spec.object_velocity[1]

    changed = ((alphas[0] > OBJECT_ALPHA_THRESHOLD) ^ (alphas[2] > OBJECT_ALPHA_THRESHOLD)).astype(np.uint8)
    occlusion_zone = cv2.dilate(changed, np.ones((7, 7), np.uint8)).astype(bool)
    if spec.hud:
        occlusion_zone &= ~hud_mask

    return Triplet(frames[0], frames[1], frames[2], flow, occlusion_zone, hud_mask & spec.hud)
