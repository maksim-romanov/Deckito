import { all, required } from "../dom";
import { lockSelection } from "./selection-lock";
import { clampPan, FIT, type ZoomPan, zoomAt } from "./zoom-pan";

const KEYBOARD_STEP = 0.02;
const ZOOM_STEP = 1.5;
const WHEEL_SENSITIVITY = 0.0035;
const ANNOUNCE_DELAY_MS = 250;
const DRAG_SLOP_PIXELS = 3;

type Drag = { kind: "divider" } | { kind: "pan"; x: number; y: number };

/** The divider between the two pictures, plus zoom and pan of both at once. */
export class SplitView {
  split = 0.5;
  private view: ZoomPan = FIT;
  private drag: Drag | null = null;
  private activePointer: number | null = null;
  private unlockSelection: (() => void) | null = null;
  private pressed: { x: number; y: number } | null = null;
  private announceTimer = 0;
  private readonly divider: HTMLElement;
  private readonly zoomLabel: HTMLElement;

  constructor(private readonly stage: HTMLElement) {
    this.divider = required(stage, ".divider");
    this.zoomLabel = required(stage, "[data-zoom-label]");
    this.bind();
    this.apply();
    for (const type of ["pointerdown", "keydown", "wheel"]) {
      stage.addEventListener(type, () => (this.touchedByUser = true), { capture: true, passive: true });
    }
  }

  touchedByUser = false;

  setSplit(value: number): void {
    this.split = Math.min(1, Math.max(0, value));
    this.stage.style.setProperty("--split", `${this.split * 100}%`);
    window.clearTimeout(this.announceTimer);
    this.announceTimer = window.setTimeout(() => {
      const percent = Math.round(this.split * 100);
      this.divider.setAttribute("aria-valuenow", String(percent));
      this.divider.setAttribute("aria-valuetext", `${percent}% original, ${100 - percent}% with Deckito`);
    }, ANNOUNCE_DELAY_MS);
  }

  private apply(): void {
    const { zoom, x, y } = this.view;
    this.stage.style.setProperty("--zoom", String(zoom));
    this.stage.style.setProperty("--pan-x", `${x}px`);
    this.stage.style.setProperty("--pan-y", `${y}px`);
    this.stage.dataset["zoomed"] = String(zoom > 1);
    this.zoomLabel.textContent = `${Math.round(zoom * 10) / 10}×`;
  }

  private zoomBy(factor: number, anchorX: number, anchorY: number): void {
    this.view = zoomAt(this.view, factor, anchorX, anchorY, this.stage.clientWidth, this.stage.clientHeight);
    this.apply();
  }

  private zoomAtCentre(factor: number): void {
    this.zoomBy(factor, this.stage.clientWidth / 2, this.stage.clientHeight / 2);
  }

  private splitFromPointer(event: PointerEvent): number {
    const box = this.stage.getBoundingClientRect();
    return (event.clientX - box.left) / box.width;
  }

  private bind(): void {
    const { stage, divider } = this;
    stage.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || this.activePointer !== null) return;
      if ((event.target as Element).closest("button, [data-controls]")) return;
      const onDivider = (event.target as Element).closest(".divider") !== null;
      if (event.pointerType === "touch" && !onDivider && this.view.zoom === 1) return;
      stage.setPointerCapture(event.pointerId);
      this.unlockSelection = lockSelection();
      this.activePointer = event.pointerId;
      this.pressed = { x: event.clientX, y: event.clientY };
      this.drag =
        onDivider || this.view.zoom === 1 ? { kind: "divider" } : { kind: "pan", x: event.clientX, y: event.clientY };
      if (this.drag.kind === "divider") this.setSplit(this.splitFromPointer(event));
    });
    stage.addEventListener("pointermove", (event) => {
      const { drag, pressed } = this;
      if (!drag || !pressed || event.pointerId !== this.activePointer) return;
      if (drag.kind === "divider") {
        this.setSplit(this.splitFromPointer(event));
      } else if (Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) > DRAG_SLOP_PIXELS) {
        this.view = clampPan(
          { ...this.view, x: this.view.x + event.clientX - drag.x, y: this.view.y + event.clientY - drag.y },
          stage.clientWidth,
          stage.clientHeight,
        );
        drag.x = event.clientX;
        drag.y = event.clientY;
        this.apply();
      }
    });
    const release = (event: PointerEvent): void => {
      if (event.pointerId !== this.activePointer) return;
      this.drag = null;
      this.pressed = null;
      this.activePointer = null;
      this.unlockSelection?.();
      this.unlockSelection = null;
    };
    stage.addEventListener("pointerup", release);
    stage.addEventListener("pointercancel", release);
    stage.addEventListener("lostpointercapture", release);
    stage.addEventListener(
      "wheel",
      (event) => {
        if (!event.ctrlKey && !event.metaKey) return;
        event.preventDefault();
        const box = stage.getBoundingClientRect();
        this.zoomBy(Math.exp(-event.deltaY * WHEEL_SENSITIVITY), event.clientX - box.left, event.clientY - box.top);
      },
      { passive: false },
    );
    divider.addEventListener("keydown", (event) => {
      const moves: Record<string, number> = {
        ArrowLeft: -KEYBOARD_STEP,
        ArrowDown: -KEYBOARD_STEP,
        ArrowRight: KEYBOARD_STEP,
        ArrowUp: KEYBOARD_STEP,
      };
      const move = moves[event.key];
      if (move !== undefined) this.setSplit(this.split + move);
      else if (event.key === "Home") this.setSplit(0);
      else if (event.key === "End") this.setSplit(1);
      else return;
      event.preventDefault();
    });
    for (const button of all<HTMLButtonElement>(stage, "[data-zoom]")) {
      button.addEventListener("click", () => {
        const action = button.dataset["zoom"];
        if (action === "in") this.zoomAtCentre(ZOOM_STEP);
        else if (action === "out") this.zoomAtCentre(1 / ZOOM_STEP);
        else {
          this.view = FIT;
          this.apply();
        }
      });
    }
  }
}
