import { SHOWN_PER_REAL } from "./scene";
import type { Position } from "./types";

const WINDOW_CELLS = 9;
const HOLD_WINDOW_SECONDS = 0.2;

const cellLabel = (slot: number): string => (slot === 0 ? "R" : `G ${slot}/${SHOWN_PER_REAL}`);

/** The strip of frames around the one on screen, and the playhead of the hold-time bars. */
export class Timeline {
  private readonly cells: HTMLElement[];
  private shownTick = -1;

  constructor(
    strip: HTMLElement,
    private readonly holdPlayhead: HTMLElement,
  ) {
    this.cells = Array.from({ length: WINDOW_CELLS }, () => {
      const cell = document.createElement("span");
      cell.className = "cell";
      strip.append(cell);
      return cell;
    });
  }

  update(position: Position, seconds: number): void {
    const progress = (seconds % HOLD_WINDOW_SECONDS) / HOLD_WINDOW_SECONDS;
    this.holdPlayhead.style.transform = `translateX(${progress * 100}%)`;
    if (position.tick === this.shownTick) return;
    this.shownTick = position.tick;
    const middle = Math.floor(WINDOW_CELLS / 2);
    this.cells.forEach((cell, index) => {
      const tick = position.tick + index - middle;
      const slot = ((tick % SHOWN_PER_REAL) + SHOWN_PER_REAL) % SHOWN_PER_REAL;
      cell.textContent = cellLabel(slot);
      cell.dataset.kind = slot === 0 ? "real" : "generated";
      cell.dataset.current = String(index === middle);
    });
  }
}
