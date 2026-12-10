import type { Position, SceneData, SceneThumbs } from "./types";

export const REAL_FPS = 30;
export const SHOWN_PER_REAL = 3;

export const realKey = (index: number): string => `r${index}`;
export const generatedKey = (pair: number, slot: number): string => `g${pair}.${slot}`;

/** One recorded clip: real frames, and between every pair of neighbours the frames Deckito generated. */
export class Scene {
  readonly id: string;
  readonly title: string;
  readonly caption: string;
  readonly realCount: number;
  readonly layers: Record<string, string>;
  readonly featured: number;
  readonly thumbs: SceneThumbs;
  private readonly urls = new Map<string, string>();

  constructor(data: SceneData) {
    this.id = data.id;
    this.title = data.title;
    this.caption = data.caption;
    this.realCount = data.real.length;
    this.layers = data.layers;
    this.featured = data.featured;
    this.thumbs = data.thumbs;
    data.real.forEach((url, index) => {
      this.urls.set(realKey(index), url);
    });
    data.generated.forEach((urls, pair) => {
      urls.forEach((url, slot) => {
        this.urls.set(generatedKey(pair, slot), url);
      });
    });
  }

  get pairCount(): number {
    return this.realCount - 1;
  }

  get tickCount(): number {
    return this.pairCount * SHOWN_PER_REAL;
  }

  /** Frames the clip has with the original rate: the real ones. */
  get originalCount(): number {
    return this.realCount;
  }

  /** Frames the clip has on screen with Deckito: the real ones plus every generated one. */
  get shownCount(): number {
    return this.realCount + this.pairCount * (SHOWN_PER_REAL - 1);
  }

  thumbUrl(key: string): string {
    const match = /^(r|g)(\d+)(?:\.(\d+))?$/.exec(key);
    const url =
      match?.[1] === "r"
        ? this.thumbs.real[Number(match[2])]
        : this.thumbs.generated[Number(match?.[2])]?.[Number(match?.[3])];
    if (url === undefined) throw new Error(`no thumbnail for ${key}`);
    return url;
  }

  url(key: string): string {
    const url = this.urls.get(key);
    if (url === undefined) throw new Error(`no frame ${key}`);
    return url;
  }

  position(tick: number): Position {
    const real = Math.min(Math.floor(tick / SHOWN_PER_REAL), this.realCount - 1);
    const slot = tick - real * SHOWN_PER_REAL;
    return { tick, real, slot, t: slot / SHOWN_PER_REAL };
  }

  /** The frames needed to show `ahead` ticks from `tick` on, in the order they are needed. */
  keysFrom(tick: number, ahead: number): string[] {
    const keys = new Set<string>();
    for (let offset = 0; offset <= ahead; offset += 1) {
      const position = this.position((tick + offset) % this.tickCount);
      keys.add(realKey(position.real));
      if (position.slot > 0) {
        keys.add(generatedKey(position.real, position.slot - 1));
        keys.add(realKey(position.real + 1));
      }
    }
    return [...keys];
  }

  allKeysInPlayOrder(): string[] {
    return this.keysFrom(0, this.tickCount - 1);
  }
}
