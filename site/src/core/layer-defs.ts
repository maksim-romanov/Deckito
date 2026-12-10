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
    text: "The older of the two real frames, exactly what the game rendered one step ago.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured)),
  },
  {
    id: "current",
    hue: 170,
    title: "Real frame B",
    text: "The newer real frame, 33 ms later. The generated frames are drawn between A and B.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured + 1)),
  },
  {
    id: "depth",
    hue: 48,
    relief: 0.4,
    hint: "Drag to turn it: the scene rises out of the card by its depth. Click anywhere to put it back.",
    title: "Depth",
    text: "How far each pixel is from the camera, from the game's depth buffer. Near is bright. It tells which object hides which.",
    perSlot: false,
    url: (scene) => layerFile(scene, "depth"),
  },
  {
    id: "edges",
    hue: 28,
    title: "Depth edges",
    text: "Where the depth jumps: silhouettes. Along these lines the picture can tear, so they are handled with care.",
    perSlot: false,
    url: (scene) => layerFile(scene, "edges"),
  },
  {
    id: "flow",
    hue: 135,
    title: "Motion",
    text: "Where every pixel moves between A and B, from the game's motion vectors. Colour is the direction, brightness the distance, scaled to this frame's moment.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `flow_${slot}`),
  },
  {
    id: "from-previous",
    hue: 195,
    title: "A moved forward",
    text: "Frame A pushed along the motion to this frame's moment.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_previous_${slot}`),
  },
  {
    id: "from-current",
    hue: 265,
    title: "B moved back",
    text: "Frame B pulled back along the motion to the same moment. Where it and the layer below agree, the result is trusted.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_current_${slot}`),
  },
  {
    id: "holes",
    hue: 318,
    title: "Holes",
    text: "Pixels nobody covered. Yellow: a thin crack. Orange: something newly uncovered. Magenta: nothing found at all.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `holes_${slot}`),
  },
  {
    id: "fallback",
    hue: 2,
    title: "Where it falls back",
    text: "Red: the two warps disagree. Green: a hidden surface. There Deckito stops trusting the motion and uses the nearest real frame.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `fallback_${slot}`),
  },
  {
    id: "result",
    hue: 18,
    title: "Generated frame",
    text: "The frame that is shown between A and B. At one third of the way it leans on A, at two thirds on B.",
    perSlot: true,
    url: (scene, slot) => scene.url(generatedKey(scene.featured, slot - 1)),
  },
];

export const SLOT_LABELS: Record<Slot, string> = { 1: "1/3", 2: "2/3" };
