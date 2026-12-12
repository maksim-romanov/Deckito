import { all, prefersReducedMotion, required } from "../dom";
import { hslToRgb } from "../math/color";
import {
  drawOrder,
  frameContext,
  type LayerPose,
  pickPose,
  poseLayer,
  QUAD_HEIGHT,
  type StackState,
} from "../math/layer-geometry";
import { stepSpring } from "../math/spring";
import { LAYER_DEFS, type LayerDef, type Slot } from "../model/layer-defs";
import { REAL_FPS, type Scene, SHOWN_PER_REAL } from "../model/scene";
import { type QuadDraw, QuadRenderer } from "./quad-renderer";

const REST_YAW = -0.44;
const REST_PITCH = 0.3;
const YAW_LIMIT = 1.2;
const PITCH_LIMIT = 0.8;
const CARD_YAW_LIMIT = 1.15;
const CARD_PITCH_LIMIT = 0.8;
const DRAG_RADIANS_PER_PIXEL = 0.006;
const CLICK_SLOP_PIXELS = 4;
const VIEW_OMEGA = 15;
const CARD_OMEGA = 13;
const FOCUS_OMEGA = 11;
const HOVER_OMEGA = 22;
const PULL_OMEGA = 12;
const PULL_DAMPING = 0.72;
const HOVER_DAMPING = 0.8;
const MAX_STEP_SECONDS = 0.05;
const PARALLAX_YAW = 0.1;
const PARALLAX_PITCH = 0.06;
const CARD_PARALLAX = 0.12;
const INERTIA_SECONDS = 0.16;
const MIN_INERTIA_SPEED = 0.4;
const SLOW_FRAME_MS = 22;
const FAST_FRAME_MS = 12;
const FRAME_WINDOW = 24;
const MIN_PIXEL_RATIO = 1.25;
const FAR_DEPTH = 9.2;
const DEPTH_RANGE = 5.4;
const FAR_SHADE = 0.68;
const VELOCITY_SLOTS = 5;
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
const easeOutBack = (amount: number): number => 1 + 2.1 * (amount - 1) ** 3 + 1.1 * (amount - 1) ** 2;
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
  private readonly info: {
    root: HTMLElement;
    flag: HTMLElement;
    dot: HTMLElement;
    endLabel: HTMLElement;
    eyebrow: HTMLElement;
    title: HTMLElement;
    what: HTMLElement;
    why: HTMLElement;
    hint: HTMLElement;
  };
  private scene: Scene | null = null;
  private slot: Slot = 1;
  private selected = -1;
  private hovered = -1;
  private readonly state: StackState;
  private target = { yaw: REST_YAW, pitch: REST_PITCH, cardYaw: 0, cardPitch: 0 };
  private readonly aim = { yaw: REST_YAW, pitch: REST_PITCH, cardYaw: 0, cardPitch: 0 };
  private readonly look = { x: 0, y: 0 };
  private readonly velocities: number[];
  private motionSettled = true;
  private pixelRatio = MAX_PIXEL_RATIO;
  private frameTimes: number[] = [];
  private averageFrame = 0;
  private readonly debugOutput: HTMLElement | null;
  private poses: LayerPose[] = [];
  private visible = false;
  private near = false;
  private ready = false;
  private finishAfterUploads = false;
  private uploadScheduled = false;
  private readonly uploadQueue: { id: string; bitmap: ImageBitmap }[] = [];
  private built = false;
  private needsLoad = true;
  private shownChip = "";
  private shownInfo = -1;
  private readonly compact = matchMedia("(max-width: 760px)");
  private buildStart = 0;
  private frameRequest = 0;
  private lastTimestamp = 0;
  private loadToken = 0;
  private drag: {
    pointerId: number;
    x: number;
    y: number;
    moved: boolean;
    touch: boolean;
    speedYaw: number;
    speedPitch: number;
    time: number;
  } | null = null;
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
      root: required(this.stage, ".layer-info"),
      flag: required(this.stage, "[data-timing-flag]"),
      dot: required(this.stage, "[data-timing-dot]"),
      endLabel: required(this.stage, "[data-timing-end]"),
      eyebrow: required(this.stage, "[data-info-eyebrow]"),
      title: required(this.stage, "[data-info-title]"),
      what: required(this.stage, "[data-info-what]"),
      why: required(this.stage, "[data-info-why]"),
      hint: required(this.stage, "[data-info-hint]"),
    };
    const count = LAYER_DEFS.length;
    const zeros = (): number[] => Array.from({ length: count }, () => 0);
    this.velocities = Array.from({ length: VELOCITY_SLOTS + 2 * count }, () => 0);
    this.debugOutput = new URLSearchParams(location.search).has("debug") ? this.createDebugOutput() : null;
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
      else if (this.finishAfterUploads) {
        this.finishAfterUploads = false;
        this.ready = true;
        if (this.visible) this.rebuild();
      }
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
    this.aim.cardYaw = 0;
    this.aim.cardPitch = 0;
    this.syncTarget();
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
    this.info.what.textContent = layer.what;
    this.info.why.textContent = layer.why;
    this.info.hint.hidden = this.selected < 0;
    this.info.hint.textContent = layer.hint ?? DEFAULT_HINT;
    this.showTiming(layer);
    if (index !== this.shownInfo) {
      this.shownInfo = index;
      this.info.root.classList.remove("swap");
      void this.info.root.offsetWidth;
      this.info.root.classList.add("swap");
    }
  }

  private showTiming(layer: LayerDef): void {
    const frameMilliseconds = 1000 / REAL_FPS;
    const position = layer.time === "start" ? 0 : layer.time === "end" ? 1 : this.slot / SHOWN_PER_REAL;
    const milliseconds = (position * frameMilliseconds).toFixed(1);
    const fraction = layer.time === "slot" ? `${this.slot}/${SHOWN_PER_REAL}` : String(position);
    this.info.root.style.setProperty("--time", String(position));
    this.info.flag.textContent = `t = ${fraction} · ${milliseconds} ms`;
    this.info.endLabel.textContent = `B · ${frameMilliseconds.toFixed(1)} ms`;
  }

  private refreshInfo(): void {
    const index = this.selected >= 0 ? this.selected : this.hovered >= 0 ? this.hovered : LAYER_DEFS.length - 1;
    this.showInfo(index);
  }

  /** While a card is pulled out its description follows it, directly underneath. */
  private placeInfo(width: number, height: number): void {
    const { root } = this.info;
    const pulls = this.state.pull;
    let docked = -1;
    let strongest = 0.02;
    pulls.forEach((amount, index) => {
      if (amount > strongest) {
        strongest = amount;
        docked = index;
      }
    });
    const pose = this.poses[docked];
    if (docked < 0 || !pose || this.compact.matches) {
      if (root.classList.contains("docked")) {
        root.classList.remove("docked");
        root.removeAttribute("style");
        this.refreshInfo();
      }
      return;
    }
    const [bottomLeft, bottomRight] = pose.corners;
    const cardWidth = Math.abs(bottomRight[0] - bottomLeft[0]) * 0.5 * width;
    const panelWidth = Math.min(560, Math.max(340, cardWidth));
    const centre = ((bottomLeft[0] + bottomRight[0]) * 0.25 + 0.5) * width;
    const edge = (0.5 - Math.min(bottomLeft[1], bottomRight[1]) * 0.5) * height;
    const left = Math.min(width - panelWidth - 8, Math.max(8, centre - panelWidth / 2));
    const top = Math.min(height - root.offsetHeight - 8, edge + 26);
    const arrived = Math.min(1, Math.max(0, strongest));
    root.classList.add("docked");
    root.style.setProperty("--time", String(this.timeOf(LAYER_DEFS[docked])));
    root.style.cssText += `;left:${left.toFixed(1)}px;top:${top.toFixed(1)}px;width:${panelWidth.toFixed(1)}px;opacity:${(arrived * arrived).toFixed(3)}`;
  }

  private timeOf(layer: LayerDef | undefined): number {
    if (!layer) return 1;
    return layer.time === "start" ? 0 : layer.time === "end" ? 1 : this.slot / SHOWN_PER_REAL;
  }

  private setSlot(slot: Slot): void {
    this.slot = slot;
    for (const button of all<HTMLButtonElement>(this.root, "[data-slot]")) {
      button.setAttribute("aria-pressed", String(Number(button.dataset["slot"]) === slot));
    }
    this.refreshFlat();
    this.refreshInfo();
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
    const loaded: { id: string; bitmap: ImageBitmap }[] = [];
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
          loaded.push({ id: textureId(layer, slot), bitmap });
        } catch {
          failed = true;
        }
      }),
    );
    if (token !== this.loadToken) {
      for (const item of loaded) item.bitmap.close();
      return;
    }
    this.built = false;
    if (this.selected >= 0) this.select(-1);
    this.state.focus = 0;
    (this.state.pull as number[]).fill(0);
    this.uploadQueue.push(...loaded);
    this.finishAfterUploads = true;
    this.scheduleUploads();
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
        speedYaw: 0,
        speedPitch: 0,
        time: event.timeStamp,
      };
    });
    canvas.addEventListener("pointermove", (event) => this.onPointerMove(event));
    canvas.addEventListener("pointerup", (event) => {
      const drag = this.drag;
      if (!drag || drag.pointerId !== event.pointerId) return;
      this.drag = null;
      if (drag.moved) {
        this.coast(drag);
        return;
      }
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
      this.look.x = 0;
      this.look.y = 0;
      this.syncTarget();
      if (!this.drag) this.hover(-1);
      this.requestFrame();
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
        if (this.ready && !this.built) this.rebuild();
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
      const seconds = Math.max(0.004, (event.timeStamp - drag.time) / 1000);
      const dx = (event.clientX - drag.x) * DRAG_RADIANS_PER_PIXEL;
      const dy = drag.touch ? 0 : (event.clientY - drag.y) * DRAG_RADIANS_PER_PIXEL;
      drag.speedYaw = drag.speedYaw * 0.6 + (dx / seconds) * 0.4;
      drag.speedPitch = drag.speedPitch * 0.6 + (dy / seconds) * 0.4;
      drag.time = event.timeStamp;
      if (this.selected >= 0) {
        this.aim.cardYaw = clamp(this.aim.cardYaw + dx, CARD_YAW_LIMIT);
        this.aim.cardPitch = clamp(this.aim.cardPitch - dy, CARD_PITCH_LIMIT);
      } else {
        this.aim.yaw = clamp(this.aim.yaw + dx, YAW_LIMIT);
        this.aim.pitch = clamp(this.aim.pitch + dy, PITCH_LIMIT);
      }
      this.syncTarget();
      this.followTarget();
      drag.x = event.clientX;
      drag.y = event.clientY;
      this.requestFrame();
      return;
    }
    if (event.pointerType !== "touch") {
      const box = this.canvas.getBoundingClientRect();
      this.look.x = ((event.clientX - box.left) / box.width) * 2 - 1;
      this.look.y = ((event.clientY - box.top) / box.height) * 2 - 1;
      this.syncTarget();
      this.requestFrame();
    }
    if (this.selected < 0) this.hover(this.pick(event));
  }

  private syncTarget(): void {
    const { aim, look, target } = this;
    const parallax = this.reducedMotion ? 0 : 1;
    target.yaw = clamp(aim.yaw + look.x * PARALLAX_YAW * parallax, YAW_LIMIT + PARALLAX_YAW);
    target.pitch = clamp(aim.pitch + look.y * PARALLAX_PITCH * parallax, PITCH_LIMIT + PARALLAX_PITCH);
    target.cardYaw = aim.cardYaw + look.x * CARD_PARALLAX * parallax;
    target.cardPitch = aim.cardPitch - look.y * CARD_PARALLAX * 0.6 * parallax;
  }

  /** While the pointer drags, the view sits exactly under it instead of trailing behind. */
  private followTarget(): void {
    const { state, target, velocities } = this;
    if (this.selected >= 0) {
      state.cardYaw = target.cardYaw;
      state.cardPitch = target.cardPitch;
      velocities[2] = 0;
      velocities[3] = 0;
    } else {
      state.view.yaw = target.yaw;
      state.view.pitch = target.pitch;
      velocities[0] = 0;
      velocities[1] = 0;
    }
  }

  /** Carries a fast drag a little further, so letting go feels like releasing something with weight. */
  private coast(drag: { speedYaw: number; speedPitch: number; touch: boolean }): void {
    const speed = Math.hypot(drag.speedYaw, drag.speedPitch);
    if (speed < MIN_INERTIA_SPEED || this.reducedMotion) return;
    const dx = drag.speedYaw * INERTIA_SECONDS;
    const dy = drag.touch ? 0 : drag.speedPitch * INERTIA_SECONDS;
    if (this.selected >= 0) {
      this.aim.cardYaw = clamp(this.aim.cardYaw + dx, CARD_YAW_LIMIT);
      this.aim.cardPitch = clamp(this.aim.cardPitch - dy, CARD_PITCH_LIMIT);
    } else {
      this.aim.yaw = clamp(this.aim.yaw + dx, YAW_LIMIT);
      this.aim.pitch = clamp(this.aim.pitch + dy, PITCH_LIMIT);
    }
    this.syncTarget();
    this.requestFrame();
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
    const elapsed = this.lastTimestamp ? Math.min((timestamp - this.lastTimestamp) / 1000, MAX_STEP_SECONDS) : 0;
    if (this.lastTimestamp) this.trackFrameTime(timestamp - this.lastTimestamp);
    this.lastTimestamp = timestamp;
    const settled = this.step(elapsed);
    const drawStart = performance.now();
    this.draw();
    this.reportDebug(performance.now() - drawStart);
    if (settled) {
      this.lastTimestamp = 0;
      this.frameTimes.length = 0;
    } else this.requestFrame();
  }

  private advance(value: number, slot: number, goal: number, seconds: number, omega: number, zeta: number): number {
    if (this.reducedMotion) return goal;
    const next = stepSpring({ value, velocity: this.velocities[slot] ?? 0 }, goal, seconds, omega, zeta);
    this.velocities[slot] = next.velocity;
    if (next.value !== goal) this.motionSettled = false;
    return next.value;
  }

  /** Moves every animated value toward its goal; true when nothing is left to animate. */
  private step(seconds: number): boolean {
    const { state, target } = this;
    const count = LAYER_DEFS.length;
    this.motionSettled = true;
    state.view.yaw = this.advance(state.view.yaw, 0, target.yaw, seconds, VIEW_OMEGA, 1);
    state.view.pitch = this.advance(state.view.pitch, 1, target.pitch, seconds, VIEW_OMEGA, 1);
    state.cardYaw = this.advance(state.cardYaw, 2, target.cardYaw, seconds, CARD_OMEGA, 0.9);
    state.cardPitch = this.advance(state.cardPitch, 3, target.cardPitch, seconds, CARD_OMEGA, 0.9);
    state.focus = this.advance(state.focus, 4, this.selected >= 0 ? 1 : 0, seconds, FOCUS_OMEGA, 0.9);
    const now = performance.now();
    const reveal = state.reveal as number[];
    const hover = state.hover as number[];
    const pull = state.pull as number[];
    let settled = true;
    for (let index = 0; index < count; index += 1) {
      const progress =
        this.reducedMotion || !this.renderer
          ? 1
          : Math.min(1, Math.max(0, (now - this.buildStart - index * BUILD_STAGGER_MS) / BUILD_DURATION_MS));
      reveal[index] = this.built || !this.renderer ? easeOutBack(progress) : 0;
      if (this.built && progress !== 1) settled = false;
      const lit = index === this.hovered || index === this.selected ? 1 : 0;
      hover[index] = this.advance(hover[index] ?? 0, VELOCITY_SLOTS + index, lit, seconds, HOVER_OMEGA, HOVER_DAMPING);
      pull[index] = this.advance(
        pull[index] ?? 0,
        VELOCITY_SLOTS + count + index,
        index === this.selected ? 1 : 0,
        seconds,
        PULL_OMEGA,
        PULL_DAMPING,
      );
    }
    return settled && this.motionSettled;
  }

  private trackFrameTime(milliseconds: number): void {
    this.frameTimes.push(milliseconds);
    if (this.frameTimes.length < FRAME_WINDOW) return;
    const average = this.frameTimes.reduce((sum, value) => sum + value, 0) / this.frameTimes.length;
    this.frameTimes.length = 0;
    const ceiling = Math.min(window.devicePixelRatio || 1, MAX_PIXEL_RATIO);
    if (average > SLOW_FRAME_MS && this.pixelRatio > MIN_PIXEL_RATIO)
      this.pixelRatio = Math.max(MIN_PIXEL_RATIO, this.pixelRatio - 0.25);
    else if (average < FAST_FRAME_MS && this.pixelRatio < ceiling)
      this.pixelRatio = Math.min(ceiling, this.pixelRatio + 0.25);
    this.averageFrame = average;
  }

  private createDebugOutput(): HTMLElement {
    const output = document.createElement("pre");
    output.className = "debug-output";
    this.stage.append(output);
    return output;
  }

  private reportDebug(drawMilliseconds: number): void {
    if (!this.debugOutput) return;
    const frame = this.averageFrame
      ? `${this.averageFrame.toFixed(1)} ms (${(1000 / this.averageFrame).toFixed(0)} fps)`
      : "…";
    this.debugOutput.textContent = `frame ${frame}\ndraw ${drawMilliseconds.toFixed(2)} ms\nratio ${this.pixelRatio.toFixed(2)}`;
  }

  private draw(): void {
    const { renderer, canvas } = this;
    if (!renderer) return;
    const ratio = Math.min(window.devicePixelRatio || 1, this.pixelRatio);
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
      const hoverAmount = Math.min(1, this.state.hover[index] ?? 0);
      const pulled = Math.min(1, Math.max(0, this.state.pull[index] ?? 0));
      const lit = Math.max(hoverAmount, pulled);
      const nearness = Math.min(1, Math.max(0, (pose.viewDepth + FAR_DEPTH) / DEPTH_RANGE));
      const dim = this.state.focus * (1 - pulled);
      return [
        {
          textureId: textureId(layer, this.slot),
          mvp: pose.mvp,
          alpha: Math.min(1, this.state.reveal[index] ?? 1) * (1 - dim * (1 - DIMMED_ALPHA)),
          border: BORDER_COLOURS[index] ?? [1, 1, 1],
          borderMix: 0.5 + 0.5 * lit,
          glow: lit * 0.4,
          shade: (FAR_SHADE + (1 - FAR_SHADE) * nearness) * (1 + 0.12 * lit),
          sheen: [-0.3 + 1.8 * hoverAmount, Math.sin(Math.PI * hoverAmount)],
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
    this.placeInfo(canvas.clientWidth, canvas.clientHeight);
  }

  private placeBadges(width: number, height: number): void {
    this.poses.forEach((pose, index) => {
      const badge = this.badges[index];
      if (!badge) return;
      const corner = pose.corners[3];
      const dim = this.state.focus * (1 - (this.state.pull[index] ?? 0));
      badge.style.transform = `translate(${(corner[0] * 0.5 + 0.5) * width - 14}px, ${(0.5 - corner[1] * 0.5) * height - 14}px)`;
      badge.style.opacity = String((this.state.reveal[index] ?? 1) * (1 - dim));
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
