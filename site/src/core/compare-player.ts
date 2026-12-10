import { PlaybackClock } from "./clock";
import { FrameStore } from "./frame-store";
import { generatedKey, realKey, type Scene, SHOWN_PER_REAL } from "./scene";
import { Timeline } from "./timeline";
import type { Position } from "./types";

const FRAME_WIDTH = 960;
const FRAME_HEIGHT = 600;
const LOOK_AHEAD_TICKS = 9;
const START_READY_TICKS = 4;
const SLOW_SPEED = 0.25;
const INTRO_SWEEP_MS = 2600;
const KEYBOARD_STEP = 0.02;
const ANNOUNCE_DELAY_MS = 250;
const MIN_LABEL_ROOM = 110;

export type LeftMode = "original" | "blend";

export interface PlayerElements {
  root: HTMLElement;
  stage: HTMLElement;
  canvas: HTMLCanvasElement;
  poster: HTMLImageElement;
  status: HTMLElement;
  retry: HTMLButtonElement;
  divider: HTMLElement;
  leftLabel: HTMLElement;
  counter: HTMLElement;
  caption: HTMLElement;
  strip: HTMLElement;
  holdPlayhead: HTMLElement;
  playButton: HTMLButtonElement;
  previousButton: HTMLButtonElement;
  nextButton: HTMLButtonElement;
  speedButtons: HTMLButtonElement[];
  modeButtons: HTMLButtonElement[];
  slowNote: HTMLElement;
}

export interface PlayerOptions {
  speed: number;
  reducedMotion: boolean;
}

/**
 * The before and after view: one canvas and a draggable divider. Left of it the real frames, held
 * at their own rate; right of it the stream with the generated frames.
 */
export class ComparePlayer {
  private readonly context: CanvasRenderingContext2D;
  private readonly timeline: Timeline;
  private scene: Scene | null = null;
  private clock: PlaybackClock | null = null;
  private store: FrameStore | null = null;
  private stopStoreListener = (): void => {};
  private split = 0.5;
  private leftMode: LeftMode = "original";
  private visible = false;
  private started = false;
  private frameRequest = 0;
  private lastTimestamp = 0;
  private drawnKey = "";
  private userMovedDivider = false;
  private introStarted = false;
  private announceTimer = 0;

  constructor(
    private readonly elements: PlayerElements,
    private readonly options: PlayerOptions,
  ) {
    const context = elements.canvas.getContext("2d", { alpha: false });
    if (!context) throw new Error("2d canvas is not available");
    this.context = context;
    this.timeline = new Timeline(elements.strip, elements.holdPlayhead);
    this.bindEvents();
  }

  setScene(scene: Scene): void {
    this.stopStoreListener();
    this.store?.close();
    const clock = new PlaybackClock(scene);
    clock.speed = this.options.speed;
    clock.playing = false;
    const store = new FrameStore(scene);
    this.scene = scene;
    this.clock = clock;
    this.store = store;
    this.drawnKey = "";
    this.started = false;
    this.elements.poster.hidden = false;
    this.elements.caption.textContent = scene.caption;
    this.showStatus("Loading frames…");
    this.stopStoreListener = store.onChange(() => this.onStoreChange());
    store.fetchInOrder(scene.allKeysInPlayOrder());
  }

  showStatus(message: string, isError = false): void {
    const { status, retry } = this.elements;
    status.hidden = false;
    status.textContent = message;
    status.setAttribute("role", isError ? "alert" : "status");
    retry.hidden = !isError;
  }

  setSpeed(speed: number): void {
    this.options.speed = speed;
    if (this.clock) this.clock.speed = speed;
    for (const button of this.elements.speedButtons) {
      button.setAttribute("aria-pressed", String(Number(button.dataset["speed"]) === speed));
    }
    this.elements.slowNote.hidden = speed !== SLOW_SPEED;
  }

  private setLeftMode(mode: LeftMode): void {
    this.leftMode = mode;
    for (const button of this.elements.modeButtons) {
      button.setAttribute("aria-pressed", String(button.dataset["mode"] === mode));
    }
    this.elements.leftLabel.textContent = mode === "original" ? "Without Deckito · 30 FPS" : "Plain blend · 90 FPS";
    this.drawnKey = "";
    this.requestFrame();
  }

  private onStoreChange(): void {
    const { store, scene, clock } = this;
    if (!store || !scene || !clock) return;
    if (store.failed) {
      this.showStatus("Could not load the frames.", true);
      return;
    }
    store.want(scene.keysFrom(clock.tick, LOOK_AHEAD_TICKS));
    if (this.started) {
      this.requestFrame();
      return;
    }
    if (!store.hasAll(scene.keysFrom(clock.tick, START_READY_TICKS))) return;
    this.started = true;
    this.elements.status.hidden = true;
    this.elements.retry.hidden = true;
    this.elements.poster.hidden = true;
    this.draw();
    if (!this.options.reducedMotion) {
      this.play();
      this.startIntroSweep();
    }
  }

  private play(): void {
    if (!this.clock) return;
    this.clock.playing = true;
    this.elements.playButton.setAttribute("aria-pressed", "true");
    this.elements.playButton.textContent = "Pause";
    this.requestFrame();
  }

  private pause(): void {
    if (!this.clock) return;
    this.clock.playing = false;
    this.elements.playButton.setAttribute("aria-pressed", "false");
    this.elements.playButton.textContent = "Play";
    this.requestFrame();
  }

  private toggle(): void {
    if (this.clock?.playing) this.pause();
    else this.play();
  }

  private step(direction: number): void {
    const { clock, store, scene } = this;
    if (!clock || !store || !scene) return;
    this.pause();
    clock.stepTo(clock.tick + direction);
    store.want(scene.keysFrom(clock.tick, LOOK_AHEAD_TICKS));
    this.requestFrame();
  }

  private setSplit(value: number): void {
    this.split = Math.min(1, Math.max(0, value));
    this.elements.divider.style.setProperty("--split", `${this.split * 100}%`);
    this.elements.stage.style.setProperty("--split", `${this.split * 100}%`);
    this.elements.leftLabel.hidden = this.split * this.elements.stage.clientWidth < MIN_LABEL_ROOM;
    window.clearTimeout(this.announceTimer);
    this.announceTimer = window.setTimeout(() => {
      this.elements.divider.setAttribute("aria-valuenow", String(Math.round(this.split * 100)));
    }, ANNOUNCE_DELAY_MS);
    this.drawnKey = "";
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
    const elapsed = this.lastTimestamp ? Math.min((timestamp - this.lastTimestamp) / 1000, 0.1) : 0;
    this.lastTimestamp = timestamp;
    clock.advance(elapsed);
    this.draw();
    store.want(scene.keysFrom(clock.tick, LOOK_AHEAD_TICKS));
    if (clock.playing && this.visible) this.requestFrame();
    else this.lastTimestamp = 0;
  }

  private draw(): void {
    const { clock, store } = this;
    if (!clock || !store) return;
    const position = clock.position();
    this.timeline.update(position, clock.seconds);
    const drawKey = `${position.tick}|${this.split}|${this.leftMode}`;
    if (drawKey === this.drawnKey) return;
    const right = store.bitmap(
      position.slot === 0 ? realKey(position.real) : generatedKey(position.real, position.slot - 1),
    );
    const left = store.bitmap(realKey(position.real));
    if (!right || !left) return;
    this.drawnKey = drawKey;
    const boundary = Math.round(this.split * FRAME_WIDTH);
    if (boundary > 0) this.paintLeft(left, position, boundary);
    if (boundary < FRAME_WIDTH) {
      const width = FRAME_WIDTH - boundary;
      this.context.drawImage(right, boundary, 0, width, FRAME_HEIGHT, boundary, 0, width, FRAME_HEIGHT);
    }
    const kind = position.slot === 0 ? "real" : "generated";
    this.elements.counter.textContent = kind === "real" ? "real frame" : `generated ${position.slot}/${SHOWN_PER_REAL}`;
    this.elements.stage.dataset["frame"] = kind;
  }

  private paintLeft(base: ImageBitmap, position: Position, boundary: number): void {
    const context = this.context;
    context.drawImage(base, 0, 0, boundary, FRAME_HEIGHT, 0, 0, boundary, FRAME_HEIGHT);
    if (this.leftMode !== "blend" || position.slot === 0) return;
    const next = this.store?.bitmap(realKey(position.real + 1));
    if (!next) return;
    context.globalAlpha = position.t;
    context.drawImage(next, 0, 0, boundary, FRAME_HEIGHT, 0, 0, boundary, FRAME_HEIGHT);
    context.globalAlpha = 1;
  }

  private startIntroSweep(): void {
    if (this.introStarted) return;
    this.introStarted = true;
    const started = performance.now();
    const sweep = (now: number): void => {
      if (this.userMovedDivider) return;
      const progress = Math.min((now - started) / INTRO_SWEEP_MS, 1);
      this.setSplit(0.5 + 0.3 * Math.sin(progress * Math.PI * 2) * (1 - progress * 0.2));
      if (progress < 1) requestAnimationFrame(sweep);
      else this.setSplit(0.5);
    };
    requestAnimationFrame(sweep);
  }

  private bindEvents(): void {
    const { stage, divider, root } = this.elements;
    const moveFromPointer = (event: PointerEvent): void => {
      const box = stage.getBoundingClientRect();
      this.userMovedDivider = true;
      this.setSplit((event.clientX - box.left) / box.width);
    };
    stage.addEventListener("pointerdown", (event) => {
      stage.setPointerCapture(event.pointerId);
      moveFromPointer(event);
    });
    stage.addEventListener("pointermove", (event) => {
      if (stage.hasPointerCapture(event.pointerId)) moveFromPointer(event);
    });
    divider.addEventListener("keydown", (event) => {
      const moves: Record<string, number> = { ArrowLeft: -KEYBOARD_STEP, ArrowRight: KEYBOARD_STEP };
      const move = moves[event.key];
      if (move !== undefined) this.setSplit(this.split + move);
      else if (event.key === "Home") this.setSplit(0);
      else if (event.key === "End") this.setSplit(1);
      else return;
      this.userMovedDivider = true;
      event.preventDefault();
    });
    root.addEventListener("keydown", (event) => {
      if ((event.target as Element).closest("[role=slider]")) return;
      if (event.key === " " && event.target === stage) {
        event.preventDefault();
        this.toggle();
      } else if (event.key === "," || event.key === ".") {
        this.step(event.key === "," ? -1 : 1);
      }
    });
    this.elements.playButton.addEventListener("click", () => this.toggle());
    this.elements.previousButton.addEventListener("click", () => this.step(-1));
    this.elements.nextButton.addEventListener("click", () => this.step(1));
    for (const button of this.elements.speedButtons) {
      button.addEventListener("click", () => this.setSpeed(Number(button.dataset["speed"])));
    }
    for (const button of this.elements.modeButtons) {
      button.addEventListener("click", () => this.setLeftMode(button.dataset["mode"] as LeftMode));
    }
    this.elements.retry.addEventListener("click", () => this.store?.retry());
    new IntersectionObserver(([entry]) => {
      this.visible = entry?.isIntersecting ?? false;
      if (this.visible) this.requestFrame();
    }).observe(stage);
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) this.lastTimestamp = 0;
    });
  }
}
