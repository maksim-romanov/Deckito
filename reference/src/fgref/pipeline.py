import numpy as np

from fgref.flow import estimate_flow, estimate_flow_dis
from fgref.hud import preserve_static, static_mask
from fgref.warp import interpolate


def generate_frame(previous: np.ndarray, current: np.ndarray, t: float = 0.5, *,
                   bidirectional: bool = True, keep_static: bool = True, dense: bool = False) -> np.ndarray:
    flow = estimate_flow_dis if dense else estimate_flow
    flows = [flow(previous, current)]
    if bidirectional:
        flows.append(-flow(current, previous))
    image, _ = interpolate(previous, current, flows, t, smoothing=1 if dense else 9)
    if keep_static:
        image = preserve_static(image, current, static_mask(previous, current))
    return image
