import { type Mat4, multiply, perspective, rotationX, rotationY, transform, translation } from "./mat4";

export const QUAD_WIDTH = 1.6;
export const QUAD_HEIGHT = 1;
const LAYER_GAP = 0.46;
const CAMERA_DISTANCE = 7.6;
const DESIGN_ASPECT = 1.25;
const FIELD_OF_VIEW = (30 * Math.PI) / 180;

export interface View {
  yaw: number;
  pitch: number;
  spread: number;
}

export type Point = readonly [number, number];

export interface ProjectedQuad {
  corners: readonly [Point, Point, Point, Point];
  viewDepth: number;
}

export const layerOffset = (index: number, count: number, spread: number): number =>
  (index - (count - 1) / 2) * LAYER_GAP * spread;

export function viewMatrix(view: View): Mat4 {
  return multiply(translation(0, 0, -CAMERA_DISTANCE), multiply(rotationX(view.pitch), rotationY(view.yaw)));
}

export function viewProjection(view: View, aspect: number): Mat4 {
  const widening = Math.max(1, DESIGN_ASPECT / aspect);
  const fieldOfView = 2 * Math.atan(Math.tan(FIELD_OF_VIEW / 2) * widening);
  return multiply(perspective(fieldOfView, aspect, 0.1, 40), viewMatrix(view));
}

export function layerModel(index: number, count: number, spread: number): Mat4 {
  return translation(0, 0, layerOffset(index, count, spread));
}

/** Where a layer lands on screen, in normalised device coordinates, and how far it is from the camera. */
export function projectQuad(view: View, aspect: number, index: number, count: number): ProjectedQuad {
  const projection = multiply(viewProjection(view, aspect), layerModel(index, count, view.spread));
  const halfWidth = QUAD_WIDTH / 2;
  const halfHeight = QUAD_HEIGHT / 2;
  const project = (x: number, y: number): Point => {
    const [clipX, clipY, , clipW] = transform(projection, x, y, 0);
    return [clipX / clipW, clipY / clipW];
  };
  const centre = transform(multiply(viewMatrix(view), layerModel(index, count, view.spread)), 0, 0, 0);
  return {
    corners: [
      project(-halfWidth, -halfHeight),
      project(halfWidth, -halfHeight),
      project(halfWidth, halfHeight),
      project(-halfWidth, halfHeight),
    ],
    viewDepth: centre[2],
  };
}

export function pointInQuad(point: Point, corners: ProjectedQuad["corners"]): boolean {
  let sign = 0;
  for (let index = 0; index < 4; index += 1) {
    const from = corners[index] as Point;
    const to = corners[(index + 1) % 4] as Point;
    const cross = (to[0] - from[0]) * (point[1] - from[1]) - (to[1] - from[1]) * (point[0] - from[0]);
    if (cross === 0) continue;
    const side = Math.sign(cross);
    if (sign !== 0 && side !== sign) return false;
    sign = side;
  }
  return true;
}

/** The nearest layer under the point, or -1. */
export function pickLayer(point: Point, view: View, aspect: number, count: number): number {
  let best = -1;
  let bestDepth = Number.NEGATIVE_INFINITY;
  for (let index = 0; index < count; index += 1) {
    const projected = projectQuad(view, aspect, index, count);
    if (pointInQuad(point, projected.corners) && projected.viewDepth > bestDepth) {
      best = index;
      bestDepth = projected.viewDepth;
    }
  }
  return best;
}

/** Layer indices from farthest to nearest, the order to draw them in. */
export function drawOrder(view: View, aspect: number, count: number): number[] {
  return Array.from({ length: count }, (_, index) => ({
    index,
    depth: projectQuad(view, aspect, index, count).viewDepth,
  }))
    .sort((first, second) => first.depth - second.depth)
    .map(({ index }) => index);
}
