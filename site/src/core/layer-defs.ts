import { generatedKey, realKey, type Scene } from "./scene";

export type Slot = 1 | 2;

export interface LayerDef {
  id: string;
  title: string;
  /** Colour of the layer's border, glow and badge, as a hue in degrees. */
  hue: number;
  /** What the picture shows. */
  what: string;
  /** What the algorithm uses it for. */
  why: string;
  /** Where on the time line between the two real frames the picture belongs. */
  time: "start" | "end" | "slot";
  /** True when the picture differs between the two generated frames. */
  perSlot: boolean;
  /** How far the card rises out of its plane by its own depth when pulled out, in card heights. */
  relief?: number;
  /** Replaces the default "drag to turn it" line while the layer is pulled out. */
  hint?: string;
  url: (scene: Scene, slot: Slot) => string;
}

const layerFile = (scene: Scene, name: string): string => {
  const url = scene.layers[name];
  if (url === undefined) throw new Error(`scene ${scene.id} has no layer ${name}`);
  return url;
};

/** Bottom of the stack first: what goes in, what is worked out from it, what comes out. */
export const LAYER_DEFS: readonly LayerDef[] = [
  {
    id: "previous",
    time: "start",
    hue: 215,
    title: "Real frame A",
    what: "The previous frame the game rendered.",
    why: "Colour source for the first part of the way to the new frame.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured)),
  },
  {
    id: "current",
    time: "end",
    hue: 170,
    title: "Real frame B",
    what: "The next frame the game rendered, 33 ms later.",
    why: "Colour source for the second part. The new frame is placed between A and B in time.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured + 1)),
  },
  {
    id: "depth",
    time: "end",
    hue: 48,
    relief: 0.4,
    hint: "Drag to turn · Esc to put back",
    title: "Depth",
    what: "How far each pixel is from the camera. Bright is near.",
    why: "Decides who wins when two pixels land on the same spot: the nearer one.",
    perSlot: false,
    url: (scene) => layerFile(scene, "depth"),
  },
  {
    id: "edges",
    time: "end",
    hue: 28,
    title: "Depth edges",
    what: "Where depth jumps sharply: object outlines.",
    why: "Marks where near and far things move differently, so colour is not smeared across a silhouette.",
    perSlot: false,
    url: (scene) => layerFile(scene, "edges"),
  },
  {
    id: "flow",
    time: "slot",
    hue: 135,
    title: "Motion",
    what: "Where each pixel is heading, scaled to the new frame's time. Hue is direction, brightness is distance.",
    why: "Tells the warp how far to shift every pixel.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `flow_${slot}`),
  },
  {
    id: "from-previous",
    time: "slot",
    hue: 195,
    title: "A moved forward",
    what: "Frame A with each pixel shifted by its motion up to time t.",
    why: "First estimate of the new frame. Right wherever A still shows the surface.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_previous_${slot}`),
  },
  {
    id: "from-current",
    time: "slot",
    hue: 265,
    title: "B moved back",
    what: "Frame B shifted back by the remaining motion.",
    why: "Second estimate. Where it matches A the result is trusted; where not, something is hidden.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_current_${slot}`),
  },
  {
    id: "holes",
    time: "slot",
    hue: 318,
    title: "Holes",
    what: "Pixels no source reached: cracks (yellow), uncovered background (orange), nothing found (magenta).",
    why: "Shows what has to be filled in. Holes take the motion of the background around them.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `holes_${slot}`),
  },
  {
    id: "fallback",
    time: "slot",
    hue: 2,
    title: "Where it falls back",
    what: "Red: the two estimates disagree. Green: surface hidden in one frame.",
    why: "In these pixels the warp is not trusted and colour comes from the nearest real frame.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `fallback_${slot}`),
  },
  {
    id: "result",
    time: "slot",
    hue: 18,
    title: "Generated frame",
    what: "The finished frame at t = 1/3 or 2/3.",
    why: "Reliable warped colour, filled holes and fallbacks combined. This is what reaches the screen.",
    perSlot: true,
    url: (scene, slot) => scene.url(generatedKey(scene.featured, slot - 1)),
  },
];

export const SLOT_LABELS: Record<Slot, string> = { 1: "1/3", 2: "2/3" };
