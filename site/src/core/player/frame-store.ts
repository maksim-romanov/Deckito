import type { Scene } from "../model/scene";

const FETCH_CONCURRENCY = 6;
const BITMAP_LIMIT = 28;

type Listener = () => void;

/**
 * Keeps every frame of a scene compressed and decodes only the ones about to be shown, so the
 * decoded memory stays near BITMAP_LIMIT frames however long the clip is.
 */
export class FrameStore {
  failed = false;
  private readonly blobs = new Map<string, Blob>();
  private readonly bitmaps = new Map<string, ImageBitmap>();
  private readonly decoding = new Set<string>();
  private readonly listeners = new Set<Listener>();
  private readonly queue: string[] = [];
  private wanted: ReadonlySet<string> = new Set();
  private active = 0;
  private closed = false;
  private readonly abort = new AbortController();

  constructor(private readonly scene: Scene) {}

  get downloaded(): number {
    return this.blobs.size;
  }

  onChange(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  fetchInOrder(keys: readonly string[]): void {
    for (const key of keys) {
      if (!this.blobs.has(key) && !this.queue.includes(key)) this.queue.push(key);
    }
    this.pump();
  }

  want(keys: readonly string[]): void {
    this.wanted = new Set(keys);
    for (const key of keys) {
      const blob = this.blobs.get(key);
      if (!blob || this.bitmaps.has(key) || this.decoding.has(key)) continue;
      this.decoding.add(key);
      createImageBitmap(blob)
        .then((bitmap) => {
          if (this.closed) {
            bitmap.close();
            return;
          }
          this.bitmaps.set(key, bitmap);
          this.evict();
          this.notify();
        })
        .catch(() => this.fail())
        .finally(() => this.decoding.delete(key));
    }
  }

  bitmap(key: string): ImageBitmap | undefined {
    return this.bitmaps.get(key);
  }

  hasAll(keys: readonly string[]): boolean {
    return keys.every((key) => this.bitmaps.has(key));
  }

  /** Puts these frames at the front of the download queue, for a jump to somewhere not loaded yet. */
  prioritize(keys: readonly string[]): void {
    const missing = keys.filter((key) => !this.blobs.has(key));
    const rest = this.queue.filter((key) => !missing.includes(key));
    this.queue.length = 0;
    this.queue.push(...missing, ...rest);
    this.pump();
  }

  retry(): void {
    this.failed = false;
    this.fetchInOrder(this.scene.allKeysInPlayOrder());
    this.notify();
  }

  close(): void {
    this.closed = true;
    this.abort.abort();
    this.queue.length = 0;
    for (const bitmap of this.bitmaps.values()) bitmap.close();
    this.bitmaps.clear();
    this.listeners.clear();
  }

  private pump(): void {
    while (this.active < FETCH_CONCURRENCY && !this.closed) {
      const key = this.queue.shift();
      if (key === undefined) return;
      this.active += 1;
      this.download(key).finally(() => {
        this.active -= 1;
        this.pump();
      });
    }
  }

  private async download(key: string): Promise<void> {
    try {
      const response = await fetch(this.scene.url(key), { signal: this.abort.signal });
      if (!response.ok) throw new Error(String(response.status));
      this.blobs.set(key, await response.blob());
      this.notify();
    } catch {
      if (!this.closed) this.fail();
    }
  }

  private evict(): void {
    for (const [key, bitmap] of this.bitmaps) {
      if (this.bitmaps.size <= BITMAP_LIMIT) return;
      if (this.wanted.has(key)) continue;
      bitmap.close();
      this.bitmaps.delete(key);
    }
  }

  private fail(): void {
    this.failed = true;
    this.notify();
  }

  private notify(): void {
    for (const listener of this.listeners) listener();
  }
}
