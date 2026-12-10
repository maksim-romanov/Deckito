import { hslToRgb } from "./color";
import { all, prefersReducedMotion, required } from "./dom";
import { LAYER_DEFS, type LayerDef, type Slot } from "./layer-defs";
import {
  drawOrder,
  frameContext,
  type LayerPose,
  pickPose,
  poseLayer,
  QUAD_HEIGHT,
  type StackState,
} from "./layer-geometry";
import { type QuadDraw, QuadRenderer } from "./quad-renderer";
import type { Scene } from "./scene";

const REST_YAW = -0.44;
const REST_PITCH = 0.3;
const YAW_LIMIT = 1.2;
const PITCH_LIMIT = 0.8;
const CARD_YAW_LIMIT = 1.15;
const CARD_PITCH_LIMIT = 0.8;
const DRAG_RADIANS_PER_PIXEL = 0.006;
const CLICK_SLOP_PIXELS = 4;
const SMOOTHING_PER_SECOND = 9;
const SETTLE_EPSILON = 0.002;
const BUILD_STAGGER_MS = 95;
const BUILD_DURATION_MS = 620;
const DIMMED_ALPHA = 0.22;
const MAX_PIXEL_RATIO = 1.5;
const UPLOADS_PER_FRAME = 2;
const SATURATION = 0.85;
const LIGHTNESS = 0.62;

const DEFAULT_HINT = "Drag to turn · Esc to put back";
const BORDER_COLOURS = LAYER_DEFS.map((layer) => hslToRgb(layer.hue, SATURATION, LIGHTNESS));
const textureId = (layer: LayerDef, slot: Slot): string => (layer.perSlot ? `${layer.id}:${slot}` : layer.id);
const easeOutCubic = (amount: number): number => 1 - (1 - amount) ** 3;
const approach = (current: number, target: number, amount: number): number =>
  Math.abs(target - current) < SETTLE_EPSILON ? target : current + (target - current) * amount;
const clamp = (value: number, limit: number): number => Math.min(limit, Math.max(-limit, value));

/**
 * The layer stack of one generated frame: every picture Deckito works from, works out or produces,
 * hung in space. Hovering lights a layer, clicking pulls it out in front, dragging turns the stack
 * or the pulled card. Without WebGL2 the list and a flat picture do the same job.
 */
export class LayerStack {
  private readonly renderer: QuadRenderer | null;
  private readonly canvas: HTMLCanvasElement;
  private readonly stage: HTMLElement;
  private readonly buttons: HTMLButtonElement[] = [];
  private readonly badges: HTMLElement[] = [];
  private readonly chip: HTMLElement;
  private readonly putBack: HTMLButtonElement;
  private readonly flat: HTMLImageElement;
  private readonly status: HTMLElement;
  private readonly announce: HTMLElement;
  private readonly info: { eyebrow: HTMLElement; title: HTMLElement; text: HTMLElement; hint: HTMLElement };
  private scene: Scene | null = null;
  private slot: Slot = 1;
  private selected = -1;
  private hovered = -1;
  private readonly state: StackState;
  private target = { yaw: REST_YAW, pitch: REST_PITCH, cardYaw: 0, cardPitch: 0 };
  private poses: LayerPose[] = [];
  private visible = false;
  private near = false;
  private uploadScheduled = false;
  private readonly uploadQueue: { id: string; bitmap: ImageBitmap }[] = [];
  private built = false;
  private needsLoad = true;
  private shownChip = "";
  private buildStart = 0;
  private frameRequest = 0;
  private lastTimestamp = 0;
  private loadToken = 0;
  private drag: { pointerId: number; x: number; y: number; moved: boolean; touch: boolean } | null = null;
  private readonly reducedMotion = prefersReducedMotion();

  constructor(private readonly root: HTMLElement) {
    this.stage = required(root, "[data-stack-stage]");
    this.canvas = required(this.stage, "canvas");
    this.chip = required(this.stage, "[data-chip]");
    this.putBack = required(this.stage, "[data-put-back]");
    this.flat = required(this.stage, "[data-flat]");
    this.status = required(this.stage, "[data-status]");
    this.announce = required(this.stage, "[data-announce]");
    this.info = {
      eyebrow: required(this.stage, "[data-info-eyebrow]"),
      title: required(this.stage, "[data-info-title]"),
      text: required(this.stage, "[data-info-text]"),
      hint: required(this.stage, "[data-info-hint]"),
    };
    const count = LAYER_DEFS.length;
    const zeros = (): number[] => Array.from({ length: count }, () => 0);
    this.state = {
      view: { yaw: REST_YAW, pitch: REST_PITCH, spread: 1 },
      focus: 0,
      cardYaw: 0,
      cardPitch: 0,
      reveal: zeros(),
      hover: zeros(),
      pull: zeros(),
    };
    this.renderer = this.createRenderer();
    this.buildList();
    this.bind();
    this.showInfo(count - 1);
    if (!this.renderer) {
      this.canvas.hidden = true;
      this.flat.hidden = false;
      (this.state.reveal as number[]).fill(1);
    }
  }

  setScene(scene: Scene): void {
    this.scene = scene;
    this.loadToken += 1;
    this.renderer?.clearImages();
    this.needsLoad = true;
    for (const queued of this.uploadQueue) queued.bitmap.close();
    this.uploadQueue.length = 0;
    this.refreshFlat();
    if (this.near) this.startLoading();
    this.requestFrame();
  }

  private startLoading(): void {
    this.needsLoad = false;
    void this.loadImages();
  }

  private scheduleUploads(): void {
    if (this.uploadScheduled) return;
    this.uploadScheduled = true;
    requestAnimationFrame(() => {
      this.uploadScheduled = false;
      for (let count = 0; count < UPLOADS_PER_FRAME; count += 1) {
        const next = this.uploadQueue.shift();
        if (next) this.renderer?.setImage(next.id, next.bitmap);
      }
      this.requestFrame();
      if (this.uploadQueue.length > 0) this.scheduleUploads();
    });
  }

  rebuild(): void {
    this.built = true;
    this.buildStart = performance.now();
    this.requestFrame();
  }

  private createRenderer(): QuadRenderer | null {
    try {
      return QuadRenderer.create(this.canvas);
    } catch (error) {
      console.warn("WebGL2 layer stack unavailable:", error);
      return null;
    }
  }

  private buildList(): void {
    const list = required<HTMLElement>(this.stage, "[data-list]");
    const badgeHost = required<HTMLElement>(this.stage, "[data-badges]");
    LAYER_DEFS.forEach((layer, index) => {
      const item = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.className = "layer-button";
      button.style.setProperty("--hue", String(layer.hue));
      button.innerHTML = '<span class="dot"></span><span class="layer-name"></span>';
      required<HTMLElement>(button, ".dot").textContent = String(index + 1);
      required<HTMLElement>(button, ".layer-name").textContent = layer.title;
      button.setAttribute("aria-label", `Layer ${index + 1}: ${layer.title}`);
      button.addEventListener("click", () => this.toggle(index));
      button.addEventListener("pointerenter", () => this.hover(index));
      button.addEventListener("pointerleave", () => this.hover(-1));
      button.addEventListener("focus", () => this.hover(index));
      button.addEventListener("blur", () => this.hover(-1));
      item.append(button);
      list.append(item);
      this.buttons.push(button);
      const badge = document.createElement("span");
      badge.className = "badge dot";
      badge.style.setProperty("--hue", String(layer.hue));
      badge.textContent = String(index + 1);
      badgeHost.append(badge);
      this.badges.push(badge);
    });
  }

  private toggle(index: number): void {
    this.select(index === this.selected ? -1 : index);
  }

  private select(index: number, restoreFocus = false): void {
    const previous = this.selected;
    this.selected = index;
    this.target.cardYaw = 0;
    this.target.cardPitch = 0;
    this.buttons.forEach((button, position) => {
      button.setAttribute("aria-pressed", String(position === index));
    });
    const hadFocus = document.activeElement === this.putBack;
    this.putBack.hidden = index < 0;
    if ((restoreFocus || hadFocus) && index < 0) this.buttons[previous]?.focus();
    this.announce.textContent = index >= 0 ? `${LAYER_DEFS[index]?.title ?? ""} pulled out` : "Layer put back";
    this.stage.dataset["pulled"] = String(index >= 0);
    this.showInfo(index >= 0 ? index : this.hovered >= 0 ? this.hovered : LAYER_DEFS.length - 1);
    this.refreshFlat();
    this.requestFrame();
  }

  private hover(index: number): void {
    if (index === this.hovered) return;
    this.hovered = index;
    if (this.selected < 0) this.showInfo(index >= 0 ? index : LAYER_DEFS.length - 1);
    this.requestFrame();
  }

  private showInfo(index: number): void {
    const layer = LAYER_DEFS[index];
    if (!layer) return;
    this.info.eyebrow.style.setProperty("--hue", String(layer.hue));
    this.info.eyebrow.textContent = `Layer ${index + 1} of ${LAYER_DEFS.length}`;
    this.info.title.textContent = layer.title;
    this.info.text.textContent = layer.text;
    this.info.hint.hidden = this.selected < 0;
    this.info.hint.textContent = layer.hint ?? DEFAULT_HINT;
  }

  private setSlot(slot: Slot): void {
    this.slot = slot;
    for (const button of all<HTMLButtonElement>(this.root, "[data-slot]")) {
      button.setAttribute("aria-pressed", String(Number(button.dataset["slot"]) === slot));
    }
    this.refreshFlat();
    this.requestFrame();
  }

  private refreshFlat(): void {
    if (this.renderer || !this.scene) return;
    const layer = LAYER_DEFS[this.selected >= 0 ? this.selected : LAYER_DEFS.length - 1];
    if (!layer) return;
    this.flat.src = layer.url(this.scene, this.slot);
    this.flat.alt = layer.title;
  }

  private async loadImages(): Promise<void> {
    const { scene } = this;
    if (!scene || !this.renderer) return;
    const token = this.loadToken;
    const jobs = ([1, 2] as const).flatMap((slot) =>
      LAYER_DEFS.filter((layer) => layer.perSlot || slot === 1).map((layer) => ({ layer, slot })),
    );
    this.status.hidden = false;
    this.status.textContent = "Loading layers…";
    let failed = false;
    await Promise.all(
      jobs.map(async ({ layer, slot }) => {
        try {
          const response = await fetch(layer.url(scene, slot));
          if (!response.ok) throw new Error(String(response.status));
          const bitmap = await createImageBitmap(await response.blob());
          if (token !== this.loadToken) {
            bitmap.close();
            return;
          }
          this.uploadQueue.push({ id: textureId(layer, slot), bitmap });
          this.scheduleUploads();
        } catch {
          failed = true;
        }
      }),
    );
    if (token !== this.loadToken) return;
    this.status.hidden = !failed;
    if (failed) this.status.textContent = "Some layers could not be loaded.";
  }

  private bind(): void {
    const { canvas } = this;
    for (const button of all<HTMLButtonElement>(this.root, "[data-slot]")) {
      button.addEventListener("click", () => this.setSlot(Number(button.dataset["slot"]) === 2 ? 2 : 1));
    }
    required<HTMLButtonElement>(this.root, "[data-rebuild]").addEventListener("click", () => this.rebuild());
    this.putBack.addEventListener("click", () => this.select(-1, true));
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && this.selected >= 0 && this.visible) this.select(-1, true);
    });
    canvas.addEventListener("pointerdown", (event) => {
      if (this.drag || event.button !== 0) return;
      canvas.setPointerCapture(event.pointerId);
      this.drag = {
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        moved: false,
        touch: event.pointerType === "touch",
      };
    });
    canvas.addEventListener("pointermove", (event) => this.onPointerMove(event));
    canvas.addEventListener("pointerup", (event) => {
      const drag = this.drag;
      if (!drag || drag.pointerId !== event.pointerId) return;
      this.drag = null;
      if (drag.moved) return;
      if (this.selected >= 0) this.select(-1);
      else {
        const picked = this.pick(event);
        if (picked >= 0) this.select(picked);
      }
    });
    canvas.addEventListener("pointercancel", () => {
      this.drag = null;
    });
    canvas.addEventListener("pointerleave", () => {
      if (!this.drag) this.hover(-1);
    });
    canvas.addEventListener("webglcontextlost", (event) => {
      event.preventDefault();
    });
    canvas.addEventListener("webglcontextrestored", () => {
      this.renderer?.restore();
      this.requestFrame();
    });
    new IntersectionObserver(
      ([entry]) => {
        this.near = entry?.isIntersecting ?? false;
        if (this.near && this.needsLoad && this.scene) this.startLoading();
      },
      { rootMargin: "100% 0px 100% 0px" },
    ).observe(this.root);
    new IntersectionObserver(
      ([entry]) => {
        this.visible = entry?.isIntersecting ?? false;
        if (!this.visible) return;
        if (!this.built) this.rebuild();
        this.requestFrame();
      },
      { threshold: 0.3 },
    ).observe(this.root);
    new ResizeObserver(() => this.requestFrame()).observe(canvas);
  }

  private onPointerMove(event: PointerEvent): void {
    const { drag } = this;
    if (drag?.pointerId === event.pointerId) {
      if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) > CLICK_SLOP_PIXELS) drag.moved = true;
      if (!drag.moved) return;
      const dx = (event.clientX - drag.x) * DRAG_RADIANS_PER_PIXEL;
      const dy = drag.touch ? 0 : (event.clientY - drag.y) * DRAG_RADIANS_PER_PIXEL;
      if (this.selected >= 0) {
        this.target.cardYaw = clamp(this.target.cardYaw + dx, CARD_YAW_LIMIT);
        this.target.cardPitch = clamp(this.target.cardPitch - dy, CARD_PITCH_LIMIT);
      } else {
        this.target.yaw = clamp(this.target.yaw + dx, YAW_LIMIT);
        this.target.pitch = clamp(this.target.pitch + dy, PITCH_LIMIT);
      }
      drag.x = event.clientX;
      drag.y = event.clientY;
      this.requestFrame();
      return;
    }
    if (this.selected < 0) this.hover(this.pick(event));
  }

  /** Picks against the resting poses, so a card that lifts under the pointer cannot flicker the hover. */
  private pick(event: PointerEvent): number {
    const box = this.canvas.getBoundingClientRect();
    const aspect = box.width / box.height;
    const count = LAYER_DEFS.length;
    const resting: StackState = { ...this.state, hover: this.state.hover.map(() => 0) };
    const context = frameContext(resting, aspect);
    const poses = Array.from({ length: count }, (_, index) => poseLayer(index, count, resting, aspect, context));
    return pickPose(
      [((event.clientX - box.left) / box.width) * 2 - 1, 1 - ((event.clientY - box.top) / box.height) * 2],
      poses,
    );
  }

  private requestFrame(): void {
    if (this.frameRequest || !this.visible) return;
    this.frameRequest = requestAnimationFrame((timestamp) => this.frame(timestamp));
  }

  private frame(timestamp: number): void {
    this.frameRequest = 0;
    const elapsed = this.lastTimestamp ? Math.min((timestamp - this.lastTimestamp) / 1000, 0.1) : 0;
    this.lastTimestamp = timestamp;
    const settled = this.step(this.reducedMotion ? 1 : 1 - Math.exp(-SMOOTHING_PER_SECOND * elapsed));
    this.draw();
    if (settled) this.lastTimestamp = 0;
    else this.requestFrame();
  }

  /** Moves every animated value toward its target; true when nothing is left to animate. */
  private step(amount: number): boolean {
    const { state, target } = this;
    let settled = true;
    const move = (current: number, goal: number): number => {
      const next = approach(current, goal, amount);
      if (next !== goal) settled = false;
      return next;
    };
    state.view.yaw = move(state.view.yaw, target.yaw);
    state.view.pitch = move(state.view.pitch, target.pitch);
    state.cardYaw = move(state.cardYaw, target.cardYaw);
    state.cardPitch = move(state.cardPitch, target.cardPitch);
    state.focus = move(state.focus, this.selected >= 0 ? 1 : 0);
    const now = performance.now();
    const reveal = state.reveal as number[];
    const hover = state.hover as number[];
    const pull = state.pull as number[];
    for (let index = 0; index < LAYER_DEFS.length; index += 1) {
      const progress =
        this.reducedMotion || !this.renderer
          ? 1
          : Math.min(1, Math.max(0, (now - this.buildStart - index * BUILD_STAGGER_MS) / BUILD_DURATION_MS));
      reveal[index] = this.built || !this.renderer ? easeOutCubic(progress) : 0;
      if (this.built && reveal[index] !== 1) settled = false;
      hover[index] = move(hover[index] ?? 0, index === this.hovered || index === this.selected ? 1 : 0);
      pull[index] = move(pull[index] ?? 0, index === this.selected ? 1 : 0);
    }
    return settled;
  }

  private draw(): void {
    const { renderer, canvas } = this;
    if (!renderer) return;
    const ratio = Math.min(window.devicePixelRatio || 1, MAX_PIXEL_RATIO);
    const width = Math.max(1, Math.round(canvas.clientWidth * ratio));
    const height = Math.max(1, Math.round(canvas.clientHeight * ratio));
    renderer.resize(width, height);
    const aspect = width / height;
    const count = LAYER_DEFS.length;
    const context = frameContext(this.state, aspect);
    this.poses = Array.from({ length: count }, (_, index) => poseLayer(index, count, this.state, aspect, context));
    const quads = drawOrder(this.poses, this.state.pull).flatMap((index): QuadDraw[] => {
      const layer = LAYER_DEFS[index];
      const pose = this.poses[index];
      if (!layer || !pose) return [];
      const lit = Math.max(this.state.hover[index] ?? 0, this.state.pull[index] ?? 0);
      const pulled = this.state.pull[index] ?? 0;
      const dim = this.state.focus * (1 - pulled);
      return [
        {
          textureId: textureId(layer, this.slot),
          mvp: pose.mvp,
          alpha: (this.state.reveal[index] ?? 1) * (1 - dim * (1 - DIMMED_ALPHA)),
          border: BORDER_COLOURS[index] ?? [1, 1, 1],
          borderMix: 0.45 + 0.55 * lit,
          glow: Math.max(0.08, lit * 0.42),
          ...(layer.relief === undefined
            ? {}
            : {
                relief: {
                  albedoId: "current",
                  amount: pulled,
                  depth: layer.relief * QUAD_HEIGHT,
                  tint: BORDER_COLOURS[index] ?? [1, 1, 1],
                },
              }),
        },
      ];
    });
    renderer.draw(quads);
    this.placeBadges(canvas.clientWidth, canvas.clientHeight);
  }

  private placeBadges(width: number, height: number): void {
    this.poses.forEach((pose, index) => {
      const badge = this.badges[index];
      if (!badge) return;
      const corner = pose.corners[3];
      const dim = this.state.focus * (1 - (this.state.pull[index] ?? 0));
      badge.style.transform = `translate(${(corner[0] * 0.5 + 0.5) * width - 14}px, ${(0.5 - corner[1] * 0.5) * height - 14}px)`;
      badge.style.opacity = String((this.state.reveal[index] ?? 1) * (1 - dim * 0.7));
    });
    const focus = this.selected >= 0 ? this.selected : this.hovered;
    const pose = this.poses[focus];
    const layer = LAYER_DEFS[focus];
    this.chip.hidden = !pose || !layer;
    if (!pose || !layer) return;
    const corner = pose.corners[3];
    if (this.shownChip !== layer.title) {
      this.shownChip = layer.title;
      this.chip.textContent = layer.title;
    }
    this.chip.style.transform = `translate(${(corner[0] * 0.5 + 0.5) * width + 18}px, ${(0.5 - corner[1] * 0.5) * height - 14}px)`;
  }
}
