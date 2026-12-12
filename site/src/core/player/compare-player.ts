import { all, prefersReducedMotion, required } from "../dom";
import { generatedKey, realKey, type Scene, SHOWN_PER_REAL } from "../model/scene";
import { FramePainter } from "../render/frame-painter";
import { PlaybackClock } from "./clock";
import { Filmstrip } from "./filmstrip";
import { FrameStore } from "./frame-store";
import { SplitView } from "./split-view";

const LOOK_AHEAD_TICKS = 9;
const START_READY_TICKS = 4;
const TICKS_PER_SECOND = 90;
const DEFAULT_SPEED = 0.25;
const INTRO_SWEEP_MS = 2600;
const MAX_FRAME_GAP_SECONDS = 0.1;

/**
 * The before and after view. Two canvases sit on top of each other: the real frames held at their own
 * rate underneath, the stream with the generated frames above, cut at the divider.
 */
export class ComparePlayer {
  private readonly split: SplitView;
  private readonly original: FramePainter;
  private readonly deckito: FramePainter;
  private readonly filmstrip: Filmstrip;
  private readonly poster: HTMLImageElement;
  private readonly status: HTMLElement;
  private readonly retry: HTMLButtonElement;
  private readonly counter: HTMLElement;
  private readonly leftMeta: HTMLElement;
  private readonly rightMeta: HTMLElement;
  private readonly playButton: HTMLButtonElement;
  private readonly note: HTMLElement;
  private readonly stage: HTMLElement;
  private scene: Scene | null = null;
  private clock: PlaybackClock | null = null;
  private store: FrameStore | null = null;
  private stopStoreListener = (): void => {};
  private speed = DEFAULT_SPEED;
  private refreshRate = 0;
  private visible = false;
  private started = false;
  private buffering = false;
  private introStarted = false;
  private paintedTick = -1;
  private wantedTick = -1;
  private frameRequest = 0;
  private lastTimestamp = 0;
  private readonly reducedMotion = prefersReducedMotion();
  private readonly thrifty = this.reducedMotion || navigator.connection?.saveData === true;

  constructor(private readonly root: HTMLElement) {
    this.stage = required(root, "[data-stage]");
    this.split = new SplitView(this.stage);
    this.original = new FramePainter(required(this.stage, "[data-pane=original] canvas"));
    this.deckito = new FramePainter(required(this.stage, "[data-pane=deckito] canvas"));
    this.filmstrip = new Filmstrip(required(root, "[data-timeline]"), { seek: (tick) => this.seek(tick) });
    this.poster = required(this.stage, "[data-poster]");
    this.status = required(this.stage, "[data-status]");
    this.retry = required(this.stage, "[data-retry]");
    this.counter = required(this.stage, "[data-counter]");
    this.leftMeta = required(this.stage, "[data-left-meta]");
    this.rightMeta = required(this.stage, "[data-right-meta]");
    this.playButton = required(this.stage, "[data-play]");
    this.note = required(root, "[data-note]");
    this.bind();
  }

  setScene(scene: Scene): void {
    this.stopStoreListener();
    this.store?.close();
    const clock = new PlaybackClock(scene);
    clock.speed = this.speed;
    const store = new FrameStore(scene);
    this.scene = scene;
    this.clock = clock;
    this.store = store;
    this.started = false;
    this.buffering = false;
    this.paintedTick = -1;
    this.wantedTick = -1;
    this.original.forget();
    this.deckito.forget();
    this.poster.src = scene.url(realKey(0));
    this.poster.hidden = false;
    this.rightMeta.textContent = `${scene.shownCount} frames · 90 fps`;
    this.leftMeta.textContent = `${scene.originalCount} frames · 30 fps`;
    this.filmstrip.setScene(scene);
    this.showStatus("Loading frames…");
    this.setPlayingState(false);
    this.stopStoreListener = store.onChange(() => this.onStoreChange());
    store.fetchInOrder(this.thrifty ? scene.keysFrom(0, LOOK_AHEAD_TICKS) : scene.allKeysInPlayOrder());
  }

  showStatus(message: string, isError = false): void {
    this.status.hidden = false;
    this.status.textContent = message;
    this.status.setAttribute("role", isError ? "alert" : "status");
    this.retry.hidden = !isError;
  }

  setRefreshRate(rate: number): void {
    this.refreshRate = rate;
    this.updateNote();
  }

  private startIntroSweep(): void {
    if (this.introStarted) return;
    this.introStarted = true;
    const started = performance.now();
    const sweep = (now: number): void => {
      if (this.split.touchedByUser) return;
      const progress = Math.min((now - started) / INTRO_SWEEP_MS, 1);
      this.split.setSplit(0.5 + 0.3 * Math.sin(progress * Math.PI * 2) * (1 - progress * 0.2));
      if (progress < 1) requestAnimationFrame(sweep);
      else this.split.setSplit(0.5);
    };
    requestAnimationFrame(sweep);
  }

  private setSpeed(speed: number): void {
    this.speed = speed;
    if (this.clock) this.clock.speed = speed;
    for (const button of all<HTMLButtonElement>(this.root, "[data-speed]")) {
      button.setAttribute("aria-pressed", String(Number(button.dataset["speed"]) === speed));
    }
    this.updateNote();
  }

  private updateNote(): void {
    const skipsFrames = this.refreshRate > 0 && TICKS_PER_SECOND * this.speed > this.refreshRate;
    this.note.hidden = !skipsFrames;
    if (skipsFrames)
      this.note.textContent = `Display ${this.refreshRate} Hz: frames are skipped at this speed. Pick a slower one.`;
  }

  private setPlayingState(playing: boolean): void {
    if (this.clock) this.clock.playing = playing;
    this.playButton.setAttribute("aria-pressed", String(playing));
    this.playButton.setAttribute("aria-label", playing ? "Pause" : "Play");
    this.stage.dataset["playing"] = String(playing);
  }

  private toggle(): void {
    this.setPlayingState(!this.clock?.playing);
    this.requestFrame();
  }

  private seek(tick: number): void {
    const { clock, store, scene } = this;
    if (!clock || !store || !scene) return;
    this.setPlayingState(false);
    clock.stepTo(tick);
    const needed = scene.keysFrom(clock.tick, LOOK_AHEAD_TICKS);
    store.prioritize(needed);
    store.want(needed);
    this.requestFrame();
  }

  private step(direction: number): void {
    if (this.clock) this.seek(this.clock.tick + direction);
  }

  private onStoreChange(): void {
    const { store, scene, clock } = this;
    if (!store || !scene || !clock) return;
    if (store.failed) {
      this.showStatus("Could not load the frames.", true);
    } else if (this.started && !this.buffering) {
      this.status.hidden = true;
      this.retry.hidden = true;
    }
    store.want(scene.keysFrom(clock.tick, LOOK_AHEAD_TICKS));
    if (this.started) {
      this.requestFrame();
      return;
    }
    if (store.failed) return;
    if (!store.hasAll(scene.keysFrom(clock.tick, START_READY_TICKS))) return;
    this.started = true;
    this.status.hidden = true;
    this.retry.hidden = true;
    this.paint();
    this.poster.hidden = true;
    if (!this.reducedMotion) {
      this.setPlayingState(true);
      this.startIntroSweep();
    }
    this.requestFrame();
  }

  private requestFrame(): void {
    if (this.frameRequest || !this.started || !this.clock) return;
    if (!this.visible && !this.clock.playing) return;
    this.frameRequest = requestAnimationFrame((timestamp) => this.frame(timestamp));
  }

  private frame(timestamp: number): void {
    const { clock, store, scene } = this;
    this.frameRequest = 0;
    if (!clock || !store || !scene) return;
    const elapsed = this.lastTimestamp ? Math.min((timestamp - this.lastTimestamp) / 1000, MAX_FRAME_GAP_SECONDS) : 0;
    this.lastTimestamp = timestamp;
    const ready = store.hasAll(scene.keysFrom(clock.tick, 1));
    if (ready) {
      clock.advance(elapsed);
      if (this.buffering) {
        this.buffering = false;
        if (!store.failed) this.status.hidden = true;
      }
    } else if (clock.playing && !this.buffering && !store.failed) {
      this.buffering = true;
      this.showStatus("Loading frames…");
    }
    this.paint();
    if (clock.tick !== this.wantedTick) {
      this.wantedTick = clock.tick;
      const ahead = scene.keysFrom(clock.tick, LOOK_AHEAD_TICKS);
      if (this.thrifty) store.fetchInOrder(ahead);
      store.want(ahead);
    }
    if (clock.playing && this.visible) this.requestFrame();
    else this.lastTimestamp = 0;
  }

  private paint(): void {
    const { clock, store, scene } = this;
    if (!clock || !store || !scene) return;
    const position = clock.position();
    const progress = (clock.seconds * 90) % 1;
    this.filmstrip.update(position.tick + progress, clock.playing);
    const rightKey = position.slot === 0 ? realKey(position.real) : generatedKey(position.real, position.slot - 1);
    this.deckito.paint(rightKey, (context) => {
      const bitmap = store.bitmap(rightKey);
      if (!bitmap) return false;
      context.drawImage(bitmap, 0, 0);
      return true;
    });
    this.original.paint(realKey(position.real), (context) => {
      const bitmap = store.bitmap(realKey(position.real));
      if (!bitmap) return false;
      context.drawImage(bitmap, 0, 0);
      return true;
    });
    if (position.tick !== this.paintedTick) {
      this.paintedTick = position.tick;
      const generated = position.slot > 0;
      this.counter.textContent = generated ? `new ${position.slot}/${SHOWN_PER_REAL}` : `real ${position.real}`;
      this.stage.dataset["frame"] = generated ? "generated" : "real";
    }
  }

  private bind(): void {
    this.stage.addEventListener("keydown", (event) => {
      if ((event.target as Element).closest("button, [role=slider]")) return;
      if (event.key === " ") {
        event.preventDefault();
        this.toggle();
      } else if (event.key === "," || event.key === ".") {
        this.step(event.key === "," ? -1 : 1);
      }
    });
    this.playButton.addEventListener("click", () => this.toggle());
    for (const button of all<HTMLButtonElement>(this.root, "[data-speed]")) {
      button.addEventListener("click", () => this.setSpeed(Number(button.dataset["speed"])));
    }
    this.retry.addEventListener("click", () => this.store?.retry());
    new IntersectionObserver(([entry]) => {
      this.visible = entry?.isIntersecting ?? false;
      if (this.visible) this.requestFrame();
    }).observe(this.stage);
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) this.lastTimestamp = 0;
    });
  }
}
