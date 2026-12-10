export const MIN_TIMELINE_ZOOM = 1;
export const MAX_TIMELINE_ZOOM = 12;
const FOLLOW_MARGIN = 0.22;

export const clampTimelineZoom = (zoom: number): number =>
  Math.min(MAX_TIMELINE_ZOOM, Math.max(MIN_TIMELINE_ZOOM, zoom));

/** The (fractional) tick under a horizontal offset measured from the start of the track. */
export const tickAtOffset = (offset: number, tickWidth: number, tickCount: number): number =>
  Math.min(tickCount - 1e-6, Math.max(0, offset / tickWidth));

/** The scroll position that keeps `targetX` inside the viewport, away from its edges. */
export function scrollToFollow(scrollLeft: number, viewportWidth: number, targetX: number): number {
  const low = scrollLeft + viewportWidth * FOLLOW_MARGIN;
  const high = scrollLeft + viewportWidth * (1 - FOLLOW_MARGIN);
  if (targetX < low) return Math.max(0, targetX - viewportWidth * FOLLOW_MARGIN);
  if (targetX > high) return targetX - viewportWidth * (1 - FOLLOW_MARGIN);
  return scrollLeft;
}

/** The scroll position that keeps the content under `anchorX` (in the viewport) fixed while the track resizes. */
export function scrollAfterZoom(scrollLeft: number, anchorX: number, oldWidth: number, newWidth: number): number {
  const anchoredFraction = (scrollLeft + anchorX) / oldWidth;
  return Math.max(0, anchoredFraction * newWidth - anchorX);
}
