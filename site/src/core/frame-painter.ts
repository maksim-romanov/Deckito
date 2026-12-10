/** One canvas that shows one picture at a time and repaints only when the picture changes. */
export class FramePainter {
  private readonly context: CanvasRenderingContext2D;
  private paintedKey = "";

  constructor(readonly canvas: HTMLCanvasElement) {
    const context = canvas.getContext("2d", { alpha: false, desynchronized: true });
    if (!context) throw new Error("2d canvas is not available");
    this.context = context;
  }

  forget(): void {
    this.paintedKey = "";
  }

  /** `draw` returns false when a picture it needs is not decoded yet; the previous one then stays. */
  paint(key: string, draw: (context: CanvasRenderingContext2D) => boolean): void {
    if (key === this.paintedKey) return;
    if (draw(this.context)) this.paintedKey = key;
  }
}
