import { REAL_FPS, type Scene, SHOWN_PER_REAL } from "../model/scene";
import type { Position } from "../model/types";

const SHOWN_FPS = REAL_FPS * SHOWN_PER_REAL;

/** Content time of the clip, advanced by elapsed wall time scaled by the playback speed. */
export class PlaybackClock {
  seconds = 0;
  speed = 1;
  playing = false;

  constructor(private readonly scene: Scene) {}

  get duration(): number {
    return this.scene.pairCount / REAL_FPS;
  }

  get tick(): number {
    return Math.min(Math.floor(this.seconds * SHOWN_FPS), this.scene.tickCount - 1);
  }

  advance(elapsedSeconds: number): void {
    if (!this.playing) return;
    this.seconds = (this.seconds + elapsedSeconds * this.speed) % this.duration;
  }

  position(): Position {
    return this.scene.position(this.tick);
  }

  stepTo(tick: number): void {
    const count = this.scene.tickCount;
    const wrapped = ((tick % count) + count) % count;
    this.seconds = (wrapped + 0.5) / SHOWN_FPS;
  }
}
