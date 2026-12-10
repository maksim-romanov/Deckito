export interface ZoomPan {
  zoom: number;
  x: number;
  y: number;
}

export const MAX_STAGE_ZOOM = 6;
export const FIT: ZoomPan = { zoom: 1, x: 0, y: 0 };

const clamp = (value: number, low: number, high: number): number => Math.min(high, Math.max(low, value));

/** Keeps the zoomed picture covering the whole stage. */
export function clampPan(state: ZoomPan, width: number, height: number): ZoomPan {
  return {
    zoom: state.zoom,
    x: clamp(state.x, width - width * state.zoom, 0),
    y: clamp(state.y, height - height * state.zoom, 0),
  };
}

/** Zooms by `factor` keeping the picture point under the anchor (stage pixels) where it is. */
export function zoomAt(
  state: ZoomPan,
  factor: number,
  anchorX: number,
  anchorY: number,
  width: number,
  height: number,
): ZoomPan {
  const zoom = clamp(state.zoom * factor, 1, MAX_STAGE_ZOOM);
  if (zoom === 1) return FIT;
  const pictureX = (anchorX - state.x) / state.zoom;
  const pictureY = (anchorY - state.y) / state.zoom;
  return clampPan({ zoom, x: anchorX - pictureX * zoom, y: anchorY - pictureY * zoom }, width, height);
}
