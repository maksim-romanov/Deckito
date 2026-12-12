import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { makeScene } from "../model/fixtures";
import { FrameStore } from "./frame-store";

const closed: ImageBitmap[] = [];

beforeEach(() => {
  closed.length = 0;
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => ({ ok: true, blob: async () => new Blob(["x"]) })),
  );
  vi.stubGlobal(
    "createImageBitmap",
    vi.fn(async () => {
      const bitmap = { close: () => closed.push(bitmap) } as unknown as ImageBitmap;
      return bitmap;
    }),
  );
});

afterEach(() => vi.unstubAllGlobals());

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("FrameStore", () => {
  it("downloads the frames of a scene", async () => {
    const scene = makeScene(5);
    const store = new FrameStore(scene);
    store.fetchInOrder(scene.allKeysInPlayOrder());
    await settle();
    expect(store.downloaded).toBe(5 + 4 * 2);
  });

  it("decodes only what is asked for and keeps the decoded count bounded", async () => {
    const scene = makeScene(31);
    const store = new FrameStore(scene);
    const all = scene.allKeysInPlayOrder();
    store.fetchInOrder(all);
    await settle();
    await settle();
    store.want(all.slice(0, 20));
    await settle();
    store.want(all.slice(60, 91));
    await settle();
    expect(store.bitmap(all[0] ?? "")).toBeUndefined();
    expect(closed.length).toBeGreaterThan(0);
  });

  it("never evicts a frame the latest request still needs", async () => {
    const scene = makeScene(31);
    const store = new FrameStore(scene);
    const all = scene.allKeysInPlayOrder();
    store.fetchInOrder(all);
    await settle();
    await settle();
    store.want(all.slice(0, 40));
    store.want(all.slice(30, 60));
    await settle();
    await settle();
    expect(store.hasAll(all.slice(30, 60))).toBe(true);
  });

  it("downloads prioritised frames before the rest of the queue", async () => {
    const order: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (url: string) => {
        order.push(url);
        return { ok: true, blob: async () => new Blob(["x"]) };
      }),
    );
    const scene = makeScene(31);
    const store = new FrameStore(scene);
    const all = scene.allKeysInPlayOrder();
    store.fetchInOrder(all);
    const late = all.slice(-3);
    store.prioritize(late);
    await settle();
    const lateUrls = late.map((key) => scene.url(key));
    expect(order.slice(6, 9).sort()).toEqual([...lateUrls].sort());
  });

  it("reports a failed download", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ({ ok: false })),
    );
    const scene = makeScene(3);
    const store = new FrameStore(scene);
    store.fetchInOrder(scene.allKeysInPlayOrder());
    await settle();
    expect(store.failed).toBe(true);
  });

  it("closes every decoded frame when it is closed", async () => {
    const scene = makeScene(3);
    const store = new FrameStore(scene);
    const keys = scene.allKeysInPlayOrder();
    store.fetchInOrder(keys);
    await settle();
    store.want(keys);
    await settle();
    store.close();
    expect(closed).toHaveLength(keys.length);
  });
});
