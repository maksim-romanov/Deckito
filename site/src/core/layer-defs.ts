import { generatedKey, realKey, type Scene } from "./scene";

export type Slot = 1 | 2;

export interface LayerDef {
  id: string;
  title: string;
  /** Colour of the layer's border, glow and badge, as a hue in degrees. */
  hue: number;
  /** What the layer is, in one or two plain sentences. */
  text: string;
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
    hue: 215,
    title: "Real frame A",
    text: "Previous real frame.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured)),
  },
  {
    id: "current",
    hue: 170,
    title: "Real frame B",
    text: "Next real frame, 33 ms later.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured + 1)),
  },
  {
    id: "depth",
    hue: 48,
    relief: 0.4,
    hint: "Drag to turn · Esc to put back",
    title: "Depth",
    text: "Game depth buffer. Near is bright.",
    perSlot: false,
    url: (scene) => layerFile(scene, "depth"),
  },
  {
    id: "edges",
    hue: 28,
    title: "Depth edges",
    text: "Depth discontinuities: silhouettes.",
    perSlot: false,
    url: (scene) => layerFile(scene, "edges"),
  },
  {
    id: "flow",
    hue: 135,
    title: "Motion",
    text: "Motion vectors scaled to t. Hue is direction, brightness is distance.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `flow_${slot}`),
  },
  {
    id: "from-previous",
    hue: 195,
    title: "A moved forward",
    text: "A warped forward to t.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_previous_${slot}`),
  },
  {
    id: "from-current",
    hue: 265,
    title: "B moved back",
    text: "B warped back to t. Agreement with A is trusted.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_current_${slot}`),
  },
  {
    id: "holes",
    hue: 318,
    title: "Holes",
    text: "Uncovered pixels. Yellow: crack, orange: disocclusion, magenta: none found.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `holes_${slot}`),
  },
  {
    id: "fallback",
    hue: 2,
    title: "Where it falls back",
    text: "Red: warps disagree. Green: hidden surface. Falls back to the nearest real frame.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `fallback_${slot}`),
  },
  {
    id: "result",
    hue: 18,
    title: "Generated frame",
    text: "Output at t = 1/3 or 2/3.",
    perSlot: true,
    url: (scene, slot) => scene.url(generatedKey(scene.featured, slot - 1)),
  },
];

export const SLOT_LABELS: Record<Slot, string> = { 1: "1/3", 2: "2/3" };
