import { describe, expect, it, vi } from "vitest";
import { lockSelection } from "./selection-lock";

const fakeHost = () => {
  const listeners = new Set<(event: Event) => void>();
  const attributes = new Set<string>();
  const removeAllRanges = vi.fn();
  return {
    attributes,
    listeners,
    removeAllRanges,
    host: {
      documentElement: {
        toggleAttribute: (name: string, force: boolean) => {
          if (force) attributes.add(name);
          else attributes.delete(name);
          return force;
        },
      },
      addEventListener: (_type: "selectstart", listener: (event: Event) => void) => listeners.add(listener),
      removeEventListener: (_type: "selectstart", listener: (event: Event) => void) => listeners.delete(listener),
      getSelection: () => ({ removeAllRanges }),
    },
  };
};

describe("lockSelection", () => {
  it("marks the page, refuses selection and clears what was selected", () => {
    const { host, attributes, listeners, removeAllRanges } = fakeHost();
    lockSelection(host);
    expect(attributes.has("data-selection-locked")).toBe(true);
    expect(removeAllRanges).toHaveBeenCalledTimes(1);
    const preventDefault = vi.fn();
    for (const listener of listeners) listener({ preventDefault } as unknown as Event);
    expect(preventDefault).toHaveBeenCalledTimes(1);
  });

  it("lifts the lock", () => {
    const { host, attributes, listeners } = fakeHost();
    lockSelection(host)();
    expect(attributes.size).toBe(0);
    expect(listeners.size).toBe(0);
  });
});
