import { LAYER_DEFS, type LayerDef, SLOT_LABELS, type Slot } from "./layer-defs";
import { drawOrder, layerModel, pickLayer, type View, viewProjection } from "./layer-geometry";
import { type QuadDraw, QuadRenderer } from "./quad-renderer";
import type { Scene } from "./scene";

const REST_VIEW: View = { yaw: -0.42, pitch: 0.3, spread: 1 };
const COLLAPSED_SPREAD = 0.12;
const PITCH_LIMIT = 0.95;
const YAW_LIMIT = 1.25;
const DRAG_RADIANS_PER_PIXEL = 0.006;
const CLICK_SLOP_PIXELS = 4;
const SMOOTHING_PER_SECOND = 9;
const SETTLE_EPSILON = 0.0005;
const IDLE_BORDER: QuadDraw["border"] = [0.42, 0.5, 0.62];
const ACTIVE_BORDER: QuadDraw["border"] = [1, 0.48, 0.27];
const DIMMED_ALPHA = 0.34;
const MAX_PIXEL_RATIO = 2;

export interface LayerStackElements {
  stage: HTMLElement;
  canvas: HTMLCanvasElement;
  list: HTMLElement;
  slotButtons: HTMLButtonElement[];
  preview: HTMLImageElement;
  title: HTMLElement;
  text: HTMLElement;
  explode: HTMLInputElement;
  status: HTMLElement;
}

const textureId = (layer: LayerDef, slot: Slot): string => (layer.perSlot ? `${layer.id}:${slot}` : layer.id);

/**
 * The layer stack of one generated frame: every picture Deckito works from, worked out or produces,
 * hung in space. It draws with WebGL2 when it can; the list and the flat preview work without it.
 */
export class LayerStack {
  private readonly renderer: QuadRenderer | null;
  private readonly buttons: HTMLButtonElement[] = [];
  private scene: Scene | null = null;
  private slot: Slot = 1;
  private selected = -1;
  private hovered = -1;
  private readonly view: View = { ...REST_VIEW, spread: COLLAPSED_SPREAD };
  private readonly target: View = { ...REST_VIEW };
  private visible = false;
  private revealed = false;
  private frameRequest = 0;
  private lastTimestamp = 0;
  private loadToken = 0;
  private drag: { pointerId: number; x: number; y: number; moved: boolean } | null = null;
  private readonly reducedMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;

  constructor(private readonly elements: LayerStackElements) {
    this.renderer = this.createRenderer();
    this.buildList();
    this.bindEvents();
    this.select(LAYER_DEFS.length - 1);
    if (!this.renderer) elements.stage.hidden = true;
  }

  setScene(scene: Scene): void {
    this.scene = scene;
    this.loadToken += 1;
    this.renderer?.clearImages();
    this.refreshPreview();
    if (this.visible) void this.loadImages();
    this.requestFrame();
  }

  private createRenderer(): QuadRenderer | null {
    try {
      return QuadRenderer.create(this.elements.canvas);
    } catch (error) {
      console.warn("WebGL2 layer stack unavailable:", error);
      return null;
    }
  }

  private buildList(): void {
    LAYER_DEFS.forEach((layer, index) => {
      const item = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.className = "layer-button";
      button.dataset["shared"] = String(!layer.perSlot);
      button.innerHTML = `<span class="layer-number">${index + 1}</span><span class="layer-name"></span><span class="layer-tag"></span>`;
      (button.querySelector(".layer-name") as HTMLElement).textContent = layer.title;
      (button.querySelector(".layer-tag") as HTMLElement).textContent = layer.perSlot ? "per frame" : "shared";
      button.addEventListener("click", () => this.select(index));
      button.addEventListener("pointerenter", () => this.hover(index));
      button.addEventListener("pointerleave", () => this.hover(-1));
      item.append(button);
      this.elements.list.append(item);
      this.buttons.push(button);
    });
  }

  private select(index: number): void {
    this.selected = index === this.selected ? -1 : index;
    this.buttons.forEach((button, position) => {
      button.setAttribute("aria-pressed", String(position === this.selected));
    });
    const layer = LAYER_DEFS[this.selected];
    this.elements.title.textContent = layer?.title ?? "Pick a layer";
    this.elements.text.textContent = layer?.text ?? "Click a layer in the stack or in the list to see what it holds.";
    this.refreshPreview();
    this.requestFrame();
  }

  private hover(index: number): void {
    if (index === this.hovered) return;
    this.hovered = index;
    this.requestFrame();
  }

  private setSlot(slot: Slot): void {
    this.slot = slot;
    for (const button of this.elements.slotButtons) {
      button.setAttribute("aria-pressed", String(Number(button.dataset["slot"]) === slot));
    }
    this.refreshPreview();
    this.requestFrame();
  }

  private refreshPreview(): void {
    const { preview } = this.elements;
    const layer = LAYER_DEFS[this.selected];
    if (!layer || !this.scene) {
      preview.hidden = true;
      return;
    }
    preview.hidden = false;
    preview.src = layer.url(this.scene, this.slot);
    preview.alt = `${layer.title}${layer.perSlot ? `, frame ${SLOT_LABELS[this.slot]}` : ""}`;
  }

  private async loadImages(): Promise<void> {
    const { scene, renderer } = this;
    if (!scene || !renderer) return;
    const token = this.loadToken;
    const jobs = ([1, 2] as const).flatMap((slot) =>
      LAYER_DEFS.filter((layer) => layer.perSlot || slot === 1).map((layer) => ({ layer, slot })),
    );
    this.elements.status.hidden = false;
    await Promise.all(
      jobs.map(async ({ layer, slot }) => {
        try {
          const response = await fetch(layer.url(scene, slot));
          const bitmap = await createImageBitmap(await response.blob());
          if (token !== this.loadToken) {
            bitmap.close();
            return;
          }
          renderer.setImage(textureId(layer, slot), bitmap);
          this.requestFrame();
        } catch {
          this.elements.status.textContent = "Some layers could not be loaded.";
        }
      }),
    );
    if (token === this.loadToken && this.elements.status.textContent === "Loading layers…") {
      this.elements.status.hidden = true;
    }
  }

  private bindEvents(): void {
    const { stage, canvas, slotButtons, explode } = this.elements;
    for (const button of slotButtons) {
      button.addEventListener("click", () => this.setSlot(Number(button.dataset["slot"]) === 2 ? 2 : 1));
    }
    explode.addEventListener("input", () => {
      this.target.spread = COLLAPSED_SPREAD + (1 - COLLAPSED_SPREAD) * Number(explode.value);
      this.requestFrame();
    });
    canvas.addEventListener("pointerdown", (event) => {
      canvas.setPointerCapture(event.pointerId);
      this.drag = { pointerId: event.pointerId, x: event.clientX, y: event.clientY, moved: false };
    });
    canvas.addEventListener("pointermove", (event) => this.onPointerMove(event));
    canvas.addEventListener("pointerup", (event) => {
      const drag = this.drag;
      this.drag = null;
      if (drag && !drag.moved) this.select(this.pick(event));
    });
    canvas.addEventListener("pointercancel", () => {
      this.drag = null;
    });
    canvas.addEventListener("pointerleave", () => this.hover(-1));
    canvas.addEventListener("webglcontextlost", (event) => {
      event.preventDefault();
    });
    canvas.addEventListener("webglcontextrestored", () => {
      this.renderer?.restore();
      this.requestFrame();
    });
    new IntersectionObserver(
      ([entry]) => {
        this.visible = entry?.isIntersecting ?? false;
        if (!this.visible) return;
        if (!this.revealed) {
          this.revealed = true;
          this.target.spread = 1;
          if (this.reducedMotion) this.view.spread = 1;
          void this.loadImages();
        }
        this.requestFrame();
      },
      { rootMargin: "300px 0px" },
    ).observe(stage);
    new ResizeObserver(() => this.requestFrame()).observe(canvas);
  }

  private onPointerMove(event: PointerEvent): void {
    const { drag } = this;
    if (drag?.pointerId === event.pointerId) {
      const distance = Math.hypot(event.clientX - drag.x, event.clientY - drag.y);
      if (distance > CLICK_SLOP_PIXELS) drag.moved = true;
      if (drag.moved) {
        const clamp = (value: number, limit: number): number => Math.min(limit, Math.max(-limit, value));
        this.target.yaw = clamp(this.target.yaw + (event.clientX - drag.x) * DRAG_RADIANS_PER_PIXEL, YAW_LIMIT);
        this.target.pitch = clamp(this.target.pitch + (event.clientY - drag.y) * DRAG_RADIANS_PER_PIXEL, PITCH_LIMIT);
        drag.x = event.clientX;
        drag.y = event.clientY;
        this.requestFrame();
      }
      return;
    }
    this.hover(this.pick(event));
  }

  private pick(event: PointerEvent): number {
    const box = this.elements.canvas.getBoundingClientRect();
    const point: [number, number] = [
      ((event.clientX - box.left) / box.width) * 2 - 1,
      1 - ((event.clientY - box.top) / box.height) * 2,
    ];
    return pickLayer(point, this.view, box.width / box.height, LAYER_DEFS.length);
  }

  private requestFrame(): void {
    if (this.frameRequest || !this.renderer || !this.visible) return;
    this.frameRequest = requestAnimationFrame((timestamp) => this.frame(timestamp));
  }

  private frame(timestamp: number): void {
    this.frameRequest = 0;
    const elapsed = this.lastTimestamp ? Math.min((timestamp - this.lastTimestamp) / 1000, 0.1) : 0;
    this.lastTimestamp = timestamp;
    const settled = this.ease(this.reducedMotion ? 1 : 1 - Math.exp(-SMOOTHING_PER_SECOND * elapsed));
    this.draw();
    if (settled) this.lastTimestamp = 0;
    else this.requestFrame();
  }

  private ease(amount: number): boolean {
    let settled = true;
    for (const key of ["yaw", "pitch", "spread"] as const) {
      const difference = this.target[key] - this.view[key];
      if (Math.abs(difference) < SETTLE_EPSILON) {
        this.view[key] = this.target[key];
      } else {
        this.view[key] += difference * amount;
        settled = false;
      }
    }
    return settled;
  }

  private draw(): void {
    const { renderer, canvas } = { renderer: this.renderer, canvas: this.elements.canvas };
    if (!renderer) return;
    const ratio = Math.min(window.devicePixelRatio || 1, MAX_PIXEL_RATIO);
    const width = Math.max(1, Math.round(canvas.clientWidth * ratio));
    const height = Math.max(1, Math.round(canvas.clientHeight * ratio));
    renderer.resize(width, height);
    const count = LAYER_DEFS.length;
    const emphasis = this.selected >= 0 || this.hovered >= 0;
    const quads = drawOrder(this.view, width / height, count).flatMap((index): QuadDraw[] => {
      const layer = LAYER_DEFS[index];
      if (!layer) return [];
      const active = index === this.selected;
      const hot = active || index === this.hovered;
      return [
        {
          textureId: textureId(layer, this.slot),
          model: layerModel(index, count, this.view.spread),
          alpha: emphasis && !hot ? DIMMED_ALPHA : 1,
          border: hot ? ACTIVE_BORDER : IDLE_BORDER,
          borderMix: active ? 1 : hot ? 0.8 : 0.35,
        },
      ];
    });
    renderer.draw(viewProjection(this.view, width / height), quads);
  }
}
