"""Half-vector warp of both frames and consistency-based fallback."""

import cv2
import numpy as np


def _sample(image: np.ndarray, map_x: np.ndarray, map_y: np.ndarray) -> np.ndarray:
    return cv2.remap(image, map_x, map_y, interpolation=cv2.INTER_LINEAR,
                     borderMode=cv2.BORDER_REPLICATE)


def _candidate(previous: np.ndarray, current: np.ndarray, flow: np.ndarray, t: float,
               smoothing: int) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    height, width = previous.shape[:2]
    if smoothing > 1:
        flow = cv2.blur(flow, (smoothing, smoothing))
    xs, ys = np.meshgrid(np.arange(width, dtype=np.float32), np.arange(height, dtype=np.float32))
    from_previous = _sample(previous, xs - t * flow[..., 0], ys - t * flow[..., 1])
    from_current = _sample(current, xs + (1 - t) * flow[..., 0], ys + (1 - t) * flow[..., 1])
    disagreement = cv2.blur(np.abs(from_previous - from_current).mean(axis=2), (5, 5))
    return from_previous, from_current, disagreement


def warp_pair(previous: np.ndarray, current: np.ndarray, flows: np.ndarray | list[np.ndarray],
              t: float = 0.5, *, smoothing: int = 9) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Both frames warped to time `t`; per pixel the flow candidate whose samples agree best wins.

    Returns the two warped frames and their remaining disagreement.
    """
    candidates = [flows] if isinstance(flows, np.ndarray) else list(flows)
    results = [_candidate(previous, current, flow, t, smoothing) for flow in candidates]
    best_disagreement = results[0][2]
    from_previous, from_current = results[0][0], results[0][1]
    for sample_previous, sample_current, disagreement in results[1:]:
        better = (disagreement < best_disagreement)[..., None]
        from_previous = np.where(better, sample_previous, from_previous)
        from_current = np.where(better, sample_current, from_current)
        best_disagreement = np.minimum(best_disagreement, disagreement)
    return from_previous, from_current, best_disagreement


def interpolate(previous: np.ndarray, current: np.ndarray, flows: np.ndarray | list[np.ndarray],
                t: float = 0.5, *, smoothing: int = 9, consistency_low: float = 0.03,
                consistency_high: float = 0.12) -> tuple[np.ndarray, np.ndarray]:
    """Frame at time `t` between `previous` (t=0) and `current` (t=1).

    `flows` is one flow field or several candidates. Returns the image and the fallback weight
    (1 where even the best candidate disagrees and the plain blend is used instead).
    """
    from_previous, from_current, disagreement = warp_pair(previous, current, flows, t, smoothing=smoothing)
    fallback_weight = np.clip((disagreement - consistency_low) / (consistency_high - consistency_low),
                              0.0, 1.0)[..., None]
    warped = (1 - t) * from_previous + t * from_current
    fallback = (1 - t) * previous + t * current
    return (1 - fallback_weight) * warped + fallback_weight * fallback, fallback_weight[..., 0]
