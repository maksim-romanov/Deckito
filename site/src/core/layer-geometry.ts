import { type Mat4, multiply, perspective, rotationX, rotationY, scaling, transform, translation } from "./mat4";

export const QUAD_WIDTH = 1.6;
export const QUAD_HEIGHT = 1;
export const GLOW_MARGIN = 0.26;
const LAYER_GAP = 0.5;
const CAMERA_DISTANCE = 6.3;
const LIST_CLEARANCE = 0.6;
const FIELD_OF_VIEW = (30 * Math.PI) / 180;
const TAN_HALF_FIELD = Math.tan(FIELD_OF_VIEW / 2);
const DESIGN_ASPECT = 1.7;
const GROUP_SHIFT = 1.9;
const PULL_DEPTH = 5.6;
const HOVER_LIFT = 0.3;

export interface View {
  yaw: number;
  pitch: number;
  spread: number;
}

export type Point = readonly [number, number];
export type Corners = readonly [Point, Point, Point, Point];

/** Everything that decides where one layer is drawn. Animated values run from 0 to 1. */
export interface StackState {
  view: View;
  /** How far the stack has moved aside to make room for a pulled-out card. */
  focus: number;
  cardYaw: number;
  cardPitch: number;
  reveal: readonly number[];
  hover: readonly number[];
  pull: readonly number[];
}

export interface LayerPose {
  mvp: Mat4;
  /** Distance in front of the camera, negative; larger is nearer. */
  viewDepth: number;
  /** Place along the stack's own axis; cards are drawn and picked in this order whatever the view angle. */
  order: number;
  corners: Corners;
}

export const layerOffset = (index: number, count: number, spread: number): number =>
  (index - (count - 1) / 2) * LAYER_GAP * spread;

const lerp = (from: number, to: number, amount: number): number => from + (to - from) * amount;

export function viewMatrix(view: Pick<View, "yaw" | "pitch">): Mat4 {
  return multiply(translation(0, 0, -CAMERA_DISTANCE), multiply(rotationX(view.pitch), rotationY(view.yaw)));
}

const widening = (aspect: number): number => Math.max(1, (aspect < 1.1 ? 1 : DESIGN_ASPECT) / aspect);

export function projection(aspect: number): Mat4 {
  const fieldOfView = 2 * Math.atan(TAN_HALF_FIELD * widening(aspect));
  return perspective(fieldOfView, aspect, 0.1, 40);
}

/** Where a pulled-out card sits in front of the camera, and how big it is. */
export function pulledPlacement(aspect: number): { x: number; y: number; scale: number } {
  const halfHeight = TAN_HALF_FIELD * PULL_DEPTH * widening(aspect);
  const halfWidth = halfHeight * aspect;
  const wide = aspect >= 1.5;
  const widthFit = ((wide ? 0.44 : 0.86) * 2 * halfWidth) / QUAD_WIDTH;
  const heightFit = (0.5 * 2 * halfHeight) / QUAD_HEIGHT;
  return { x: wide ? halfWidth * 0.42 : 0, y: halfHeight * 0.2, scale: Math.min(widthFit, heightFit) };
}

/** What is the same for every layer in one frame; computing it once saves repeated matrix work. */
export interface FrameContext {
  camera: Mat4;
  projection: Mat4;
  placement: ReturnType<typeof pulledPlacement>;
}

export function frameContext(state: StackState, aspect: number): FrameContext {
  return { camera: viewMatrix(state.view), projection: projection(aspect), placement: pulledPlacement(aspect) };
}

/** The pose of layer `index`, blending from its place in the stack to the pulled-out card. */
export function poseLayer(
  index: number,
  count: number,
  state: StackState,
  aspect: number,
  context: FrameContext = frameContext(state, aspect),
): LayerPose {
  const { view } = state;
  const reveal = state.reveal[index] ?? 1;
  const hover = state.hover[index] ?? 0;
  const pull = state.pull[index] ?? 0;
  const order = layerOffset(index, count, view.spread) * reveal + hover * HOVER_LIFT;
  const stacked = transform(
    context.camera,
    -state.focus * GROUP_SHIFT + hover * 0.14,
    (1 - reveal) * -0.5 + hover * 0.1,
    order,
  );
  const { placement } = context;
  const yaw = lerp(view.yaw, state.cardYaw, pull);
  const pitch = lerp(view.pitch, state.cardPitch, pull);
  const x = lerp(stacked[0] + (aspect >= 1.1 ? LIST_CLEARANCE : 0), placement.x, pull);
  const y = lerp(stacked[1], placement.y, pull);
  const z = lerp(stacked[2], -PULL_DEPTH, pull);
  const scale = lerp(1, placement.scale, pull);
  const pose = multiply(
    translation(x, y, z),
    multiply(rotationX(pitch), multiply(rotationY(yaw), scaling(scale, scale, scale))),
  );
  const mvp = multiply(context.projection, pose);
  return { mvp, viewDepth: z, order, corners: projectCorners(mvp) };
}

export function projectCorners(mvp: Mat4): Corners {
  const halfWidth = QUAD_WIDTH / 2;
  const halfHeight = QUAD_HEIGHT / 2;
  const project = (x: number, y: number): Point => {
    const [clipX, clipY, , clipW] = transform(mvp, x, y, 0);
    return [clipX / clipW, clipY / clipW];
  };
  return [
    project(-halfWidth, -halfHeight),
    project(halfWidth, -halfHeight),
    project(halfWidth, halfHeight),
    project(-halfWidth, halfHeight),
  ];
}

export function pointInQuad(point: Point, corners: Corners): boolean {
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

/** The nearest pose under the point, or -1. */
export function pickPose(point: Point, poses: readonly LayerPose[]): number {
  let best = -1;
  let bestDepth = Number.NEGATIVE_INFINITY;
  poses.forEach((pose, index) => {
    if (pointInQuad(point, pose.corners) && pose.order > bestDepth) {
      best = index;
      bestDepth = pose.order;
    }
  });
  return best;
}

/** Layer indices from farthest to nearest, the order to draw them in; a pulled card always comes last. */
export function drawOrder(poses: readonly LayerPose[], pull: readonly number[]): number[] {
  return poses
    .map((pose, index) => ({ index, key: pose.order + (pull[index] ?? 0) * 100 }))
    .sort((first, second) => first.key - second.key)
    .map(({ index }) => index);
}
