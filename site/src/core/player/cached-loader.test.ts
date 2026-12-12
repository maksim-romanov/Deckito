import { describe, expect, it, vi } from "vitest";
import { createCachedLoader } from "./cached-loader";

describe("createCachedLoader", () => {
  it("loads an id once and shares the result", async () => {
    const load = vi.fn(async (id: string) => `scene ${id}`);
    const cached = createCachedLoader(load);
    const [first, second] = await Promise.all([cached("run"), cached("run")]);
    expect(first).toBe("scene run");
    expect(second).toBe("scene run");
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("keeps ids apart", async () => {
    const load = vi.fn(async (id: string) => id);
    const cached = createCachedLoader(load);
    await cached("run");
    await cached("turn");
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("forgets a failed load so the next call retries", async () => {
    const load = vi
      .fn<(id: string) => Promise<string>>()
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValueOnce("ok");
    const cached = createCachedLoader(load);
    await expect(cached("run")).rejects.toThrow("offline");
    await Promise.resolve();
    await expect(cached("run")).resolves.toBe("ok");
    expect(load).toHaveBeenCalledTimes(2);
  });
});
