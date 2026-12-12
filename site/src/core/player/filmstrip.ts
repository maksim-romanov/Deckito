import { all, required } from "../dom";
import { clampTimelineZoom, scrollAfterZoom, scrollToFollow, tickAtOffset } from "../math/timeline-math";
import { generatedKey, realKey, type Scene, SHOWN_PER_REAL } from "../model/scene";
import { lockSelection } from "./selection-lock";

const DEFAULT_ZOOM = 3;
const ZOOM_STEP = 1.5;
const WHEEL_SENSITIVITY = 0.0035;
const CLICK_SLOP_PIXELS = 4;
const FOLLOW_PAUSE_MS = 1800;
const LABELS_MIN_TICK_WIDTH = 30;

export interface FilmstripCallbacks {
  seek(tick: number): void;
}

/**
 * The two rows of thumbnails under the player: the real frames held for three ticks each, and every
 * frame shown with Deckito. Both share one time axis, so a real frame sits above the three it covers.
 */
export class Filmstrip {
  private readonly scroller: HTMLElement;
  private readonly track: HTMLElement;
  private readonly originalRow: HTMLElement;
  private readonly deckitoRow: HTMLElement;
  private readonly zoomLabel: HTMLElement;
  private readonly seeker: HTMLElement;
  private readonly playhead: HTMLElement;
  private scene: Scene | null = null;
  private zoom = DEFAULT_ZOOM;
  private tickWidth = 1;
  private followPausedUntil = 0;
  private pressed: { x: number; scroll: number; moved: boolean } | null = null;
  private scrubbing = false;
  private unlockSelection: (() => void) | null = null;
  private lastPosition = 0;
  private announcedTick = -1;

  constructor(
    private readonly root: HTMLElement,
    private readonly callbacks: FilmstripCallbacks,
  ) {
    this.scroller = required(root, "[data-scroller]");
    this.track = required(root, "[data-track]");
    this.originalRow = required(root, "[data-row=original]");
    this.deckitoRow = required(root, "[data-row=deckito]");
    this.zoomLabel = required(root, "[data-timeline-zoom-label]");
    this.seeker = required(root, "[data-seeker]");
    this.playhead = required(root, "[data-playhead]");
    this.bind();
    new ResizeObserver(() => this.layout()).observe(this.scroller);
  }

  setScene(scene: Scene): void {
    this.scene = scene;
    const ticks = this.trackTicks();
    this.track.style.setProperty("--ticks", String(ticks));
    this.originalRow.replaceChildren(...this.originalCells(scene));
    this.deckitoRow.replaceChildren(...this.deckitoCells());
    required(this.root, "[data-original-count]").textContent = `${scene.originalCount} frames`;
    required(this.root, "[data-deckito-count]").textContent = `${scene.shownCount} frames`;
    this.seeker.setAttribute("aria-valuemax", String(scene.tickCount - 1));
    this.scroller.scrollLeft = 0;
    this.announcedTick = -1;
    this.layout();
  }

  /** `position` is the tick on screen plus how far into it we are. */
  update(position: number, playing: boolean): void {
    this.lastPosition = position;
    this.movePlayhead();
    const tick = Math.floor(position);
    if (tick !== this.announcedTick) {
      this.announcedTick = tick;
      this.seeker.setAttribute("aria-valuenow", String(tick));
      this.seeker.setAttribute("aria-valuetext", this.describeTick(tick));
    }
    if (playing && !this.scrubbing && performance.now() > this.followPausedUntil) {
      this.scroller.scrollLeft = scrollToFollow(
        this.scroller.scrollLeft,
        this.scroller.clientWidth,
        position * this.tickWidth,
      );
    }
  }

  private describeTick(tick: number): string {
    const slot = tick % SHOWN_PER_REAL;
    const frame = slot === 0 ? `real frame ${tick / SHOWN_PER_REAL}` : `generated ${slot}/${SHOWN_PER_REAL}`;
    return `${frame}, step ${tick + 1} of ${this.scene?.tickCount ?? 0}`;
  }

  private movePlayhead(): void {
    this.playhead.style.transform = `translateX(${this.lastPosition * this.tickWidth}px)`;
  }

  private trackTicks(): number {
    return (this.scene?.tickCount ?? 0) + 1;
  }

  private layout(): void {
    const ticks = this.trackTicks();
    const fitWidth = this.scroller.clientWidth / ticks;
    this.tickWidth = fitWidth * this.zoom;
    this.track.style.setProperty("--tick-w", `${this.tickWidth}px`);
    this.track.dataset["labels"] = String(this.tickWidth >= LABELS_MIN_TICK_WIDTH);
    this.zoomLabel.textContent = `${Math.round(this.zoom * 10) / 10}×`;
    this.movePlayhead();
  }

  private setZoom(zoom: number, anchorX = this.scroller.clientWidth / 2): void {
    const next = clampTimelineZoom(zoom);
    const oldWidth = this.tickWidth * this.trackTicks();
    this.zoom = next;
    this.layout();
    this.scroller.scrollLeft = scrollAfterZoom(
      this.scroller.scrollLeft,
      anchorX,
      oldWidth,
      this.tickWidth * this.trackTicks(),
    );
    this.followPausedUntil = performance.now() + FOLLOW_PAUSE_MS;
  }

  private cell(
    row: "original" | "deckito",
    index: number,
    span: number,
    key: string,
    label: string,
    generated: boolean,
  ): HTMLElement {
    const cell = document.createElement("div");
    cell.className = "film-cell";
    cell.dataset["kind"] = generated ? "generated" : "real";
    cell.style.setProperty("--index", String(index));
    cell.style.setProperty("--span", String(span));
    const image = document.createElement("img");
    image.src = (this.scene as Scene).thumbUrl(key);
    image.alt = "";
    image.width = 192;
    image.height = 120;
    image.loading = "lazy";
    image.decoding = "async";
    image.draggable = false;
    const tag = document.createElement("span");
    tag.className = "film-tag";
    tag.textContent = label;
    cell.append(image, tag);
    cell.dataset["row"] = row;
    return cell;
  }

  private originalCells(scene: Scene): HTMLElement[] {
    return Array.from({ length: scene.realCount }, (_, real) =>
      this.cell(
        "original",
        real * SHOWN_PER_REAL,
        real === scene.pairCount ? 1 : SHOWN_PER_REAL,
        realKey(real),
        `real ${real}`,
        false,
      ),
    );
  }

  private deckitoCells(): HTMLElement[] {
    return Array.from({ length: this.trackTicks() }, (_, tick) => {
      const real = Math.floor(tick / SHOWN_PER_REAL);
      const slot = tick % SHOWN_PER_REAL;
      return slot === 0
        ? this.cell("deckito", tick, 1, realKey(real), `real ${real}`, false)
        : this.cell("deckito", tick, 1, generatedKey(real, slot - 1), `new ${slot}/${SHOWN_PER_REAL}`, true);
    });
  }

  private tickFromPointer(event: PointerEvent): number {
    const box = this.track.getBoundingClientRect();
    return Math.floor(tickAtOffset(event.clientX - box.left, this.tickWidth, this.scene?.tickCount ?? 1));
  }

  private bind(): void {
    const { scroller, seeker } = this;
    for (const button of all<HTMLButtonElement>(this.root, "[data-timeline-zoom]")) {
      button.addEventListener("click", () => {
        const action = button.dataset["timelineZoom"];
        if (action === "in") this.setZoom(this.zoom * ZOOM_STEP);
        else if (action === "out") this.setZoom(this.zoom / ZOOM_STEP);
        else this.setZoom(1);
      });
    }
    scroller.addEventListener(
      "wheel",
      (event) => {
        if (event.ctrlKey || event.metaKey) {
          event.preventDefault();
          const box = scroller.getBoundingClientRect();
          this.setZoom(this.zoom * Math.exp(-event.deltaY * WHEEL_SENSITIVITY), event.clientX - box.left);
        } else {
          this.followPausedUntil = performance.now() + FOLLOW_PAUSE_MS;
        }
      },
      { passive: false },
    );
    scroller.addEventListener("pointerdown", (event) => {
      this.unlockSelection = lockSelection();
      if ((event.target as Element).closest("[data-playhead]")) {
        this.scrubbing = true;
        scroller.setPointerCapture(event.pointerId);
        this.callbacks.seek(this.tickFromPointer(event));
        return;
      }
      scroller.setPointerCapture(event.pointerId);
      this.pressed = { x: event.clientX, scroll: scroller.scrollLeft, moved: false };
    });
    scroller.addEventListener("pointermove", (event) => {
      if (this.scrubbing) {
        this.callbacks.seek(this.tickFromPointer(event));
        return;
      }
      const { pressed } = this;
      if (!pressed) return;
      if (Math.abs(event.clientX - pressed.x) > CLICK_SLOP_PIXELS) pressed.moved = true;
      if (pressed.moved) {
        scroller.scrollLeft = pressed.scroll - (event.clientX - pressed.x);
        this.followPausedUntil = performance.now() + FOLLOW_PAUSE_MS;
      }
    });
    const finish = (event: PointerEvent): void => {
      if (this.pressed && !this.pressed.moved && event.type === "pointerup")
        this.callbacks.seek(this.tickFromPointer(event));
      this.pressed = null;
      this.scrubbing = false;
      this.unlockSelection?.();
      this.unlockSelection = null;
    };
    scroller.addEventListener("pointerup", finish);
    scroller.addEventListener("pointercancel", finish);
    seeker.addEventListener("keydown", (event) => {
      const tick = Math.floor(this.lastPosition);
      const last = (this.scene?.tickCount ?? 1) - 1;
      const targets: Record<string, number> = {
        ArrowLeft: tick - 1,
        ArrowRight: tick + 1,
        PageUp: tick - SHOWN_PER_REAL,
        PageDown: tick + SHOWN_PER_REAL,
        Home: 0,
        End: last,
      };
      const target = targets[event.key];
      if (target === undefined) return;
      event.preventDefault();
      this.callbacks.seek(Math.min(last, Math.max(0, target)));
    });
  }
}
