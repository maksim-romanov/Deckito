import { generatedKey, realKey, type Scene } from "./scene";

export type Slot = 1 | 2;

export interface LayerDef {
  id: string;
  title: string;
  /** What the layer is, in one or two plain sentences. */
  text: string;
  /** True when the picture differs between the two generated frames. */
  perSlot: boolean;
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
    title: "Real frame A",
    text: "What the game rendered first. The generated frames start from this picture.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured)),
  },
  {
    id: "current",
    title: "Real frame B",
    text: "What the game rendered 33 ms later. Both real frames are all the picture data Deckito uses.",
    perSlot: false,
    url: (scene) => scene.url(realKey(scene.featured + 1)),
  },
  {
    id: "depth",
    title: "Depth",
    text: "How far each pixel is from the camera, from the game's depth buffer. Near is bright. It tells which object hides which.",
    perSlot: false,
    url: (scene) => layerFile(scene, "depth"),
  },
  {
    id: "edges",
    title: "Depth edges",
    text: "Where the depth jumps: silhouettes. Along these lines the picture can tear, so they are handled with care.",
    perSlot: false,
    url: (scene) => layerFile(scene, "edges"),
  },
  {
    id: "flow",
    title: "Motion",
    text: "Where every pixel moves between A and B. Colour is the direction, brightness is the distance. It is scaled to this frame's position in time.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `flow_${slot}`),
  },
  {
    id: "from-previous",
    title: "A moved forward",
    text: "Frame A pushed along the motion to this frame's moment.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_previous_${slot}`),
  },
  {
    id: "from-current",
    title: "B moved back",
    text: "Frame B pulled back along the motion to the same moment. Where it and the layer below agree, the result is trusted.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `from_current_${slot}`),
  },
  {
    id: "holes",
    title: "Holes",
    text: "Pixels nobody covered. Yellow: a thin crack. Orange: something newly uncovered. Magenta: nothing found at all.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `holes_${slot}`),
  },
  {
    id: "fallback",
    title: "Where it falls back",
    text: "Red: the two warps disagree. Green: a hidden surface. There Deckito stops trusting the motion and uses the nearest real frame.",
    perSlot: true,
    url: (scene, slot) => layerFile(scene, `fallback_${slot}`),
  },
  {
    id: "result",
    title: "Generated frame",
    text: "The frame that is shown between A and B. At one third of the way it leans on A, at two thirds on B.",
    perSlot: true,
    url: (scene, slot) => scene.url(generatedKey(scene.featured, slot - 1)),
  },
];

export const SLOT_LABELS: Record<Slot, string> = { 1: "1/3", 2: "2/3" };
