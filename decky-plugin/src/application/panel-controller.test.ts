import { beforeEach, describe, expect, it, vi } from "vitest";
import type { State } from "../domain/state";
import { PanelController } from "./panel-controller";
import type { Backend, Cancel, Logger, Notifier, Scheduler } from "./ports";

const initial: State = {
  state: "supported",
  game: "Game",
  factor: 2,
  auto: false,
  exact_fill: false,
  target_fps: 60,
  real_limit: 45,
  overlay: false,
  real_fps: null,
  shown_fps: null,
  hook_ms: null,
  lost_percent: null,
  started_factor: null,
  auto_level: null,
  layer_installed: true,
};

class FakeScheduler implements Scheduler {
  private clock = 0;
  private readonly jobs: { at: number; run: () => void; every?: number; live: boolean }[] = [];

  after(delayMs: number, run: () => void): Cancel {
    const job = { at: this.clock + delayMs, run, live: true };
    this.jobs.push(job);
    return () => {
      job.live = false;
    };
  }

  every(periodMs: number, run: () => void): Cancel {
    const job = { at: this.clock + periodMs, run, every: periodMs, live: true };
    this.jobs.push(job);
    return () => {
      job.live = false;
    };
  }

  advance(ms: number): void {
    const end = this.clock + ms;
    for (;;) {
      const due = this.jobs
        .filter((job) => job.live && job.at <= end)
        .sort((a, b) => a.at - b.at)[0];
      if (!due) break;
      this.clock = due.at;
      if (due.every) due.at += due.every;
      else due.live = false;
      due.run();
    }
    this.clock = end;
  }
}

const flush = async () => {
  for (let turn = 0; turn < 5; turn++) await Promise.resolve();
};

const makeBackend = (): Backend & { [name: string]: unknown } => ({
  getState: vi.fn(async () => ({ ...initial })),
  setFactor: vi.fn(async () => {}),
  setAuto: vi.fn(async () => {}),
  setExactFill: vi.fn(async () => {}),
  setTarget: vi.fn(async () => {}),
  setRealLimit: vi.fn(async () => {}),
  setOverlay: vi.fn(async () => {}),
  analyzeLaunchOption: vi.fn(async () => ({ enabled: false, editable: true })),
  changeLaunchOption: vi.fn(async () => null),
});

describe("PanelController", () => {
  let scheduler: FakeScheduler;
  let backend: ReturnType<typeof makeBackend>;
  let notifier: { notify: ReturnType<typeof vi.fn<Notifier["notify"]>> };
  let logger: { error: ReturnType<typeof vi.fn<Logger["error"]>> };
  let controller: PanelController;

  beforeEach(() => {
    scheduler = new FakeScheduler();
    backend = makeBackend();
    notifier = { notify: vi.fn<Notifier["notify"]>() };
    logger = { error: vi.fn<Logger["error"]>() };
    controller = new PanelController({ backend, notifier, logger, scheduler });
  });

  it("loads the state when it starts and polls every two seconds", async () => {
    const stop = controller.start();
    await flush();
    expect(controller.getSnapshot()).toEqual(initial);
    scheduler.advance(2000);
    await flush();
    expect(backend.getState).toHaveBeenCalledTimes(2);
    stop();
    expect(controller.getSnapshot()).toBeNull();
  });

  it("shows a change at once and writes it once after the delay, however often it moved", async () => {
    controller.start();
    await flush();
    controller.setTarget(45);
    controller.setTarget(50);
    controller.setTarget(75);
    expect(controller.getSnapshot()?.target_fps).toBe(75);
    expect(backend.setTarget).not.toHaveBeenCalled();
    scheduler.advance(400);
    await flush();
    expect(backend.setTarget).toHaveBeenCalledTimes(1);
    expect(backend.setTarget).toHaveBeenCalledWith(75);
  });

  it("does not let a poll overwrite a state with a write in flight", async () => {
    controller.start();
    await flush();
    controller.setAuto(true);
    scheduler.advance(1000);
    await flush();
    expect(backend.setAuto).toHaveBeenCalledWith(true);
    expect(backend.getState).toHaveBeenCalledTimes(2);
  });

  it("tells the user and the log when a write fails", async () => {
    (backend.setOverlay as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error("no game"));
    controller.start();
    await flush();
    controller.setOverlay(true);
    scheduler.advance(120);
    await flush();
    expect(notifier.notify).toHaveBeenCalledWith("Not applied. Is the game still running?");
    expect(logger.error).toHaveBeenCalledWith("could not change overlay", expect.any(Error));
  });

  it("changing the factor also moves the real limit to what the factor allows", async () => {
    controller.start();
    await flush();
    controller.setFactor(3);
    expect(controller.getSnapshot()).toMatchObject({ factor: 3, real_limit: 30 });
    controller.setFactor(3);
    scheduler.advance(400);
    await flush();
    expect(backend.setFactor).toHaveBeenCalledTimes(1);
  });

  it("notifies subscribers and stops after unsubscribing", async () => {
    const listener = vi.fn();
    const unsubscribe = controller.subscribe(listener);
    controller.start();
    await flush();
    expect(listener).toHaveBeenCalled();
    unsubscribe();
    listener.mockClear();
    controller.setOverlay(true);
    expect(listener).not.toHaveBeenCalled();
  });

  it("keeps the last state and logs when the backend cannot be read", async () => {
    controller.start();
    await flush();
    (backend.getState as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error("down"));
    scheduler.advance(2000);
    await flush();
    expect(logger.error).toHaveBeenCalledWith("could not read state", expect.any(Error));
    expect(controller.getSnapshot()).toEqual(initial);
  });

  it("writes the exact fill and the real limit with their own delays", async () => {
    controller.start();
    await flush();
    controller.setExactFill(true);
    controller.setRealLimit(40);
    expect(controller.getSnapshot()).toMatchObject({ exact_fill: true, real_limit: 40 });
    scheduler.advance(120);
    await flush();
    expect(backend.setExactFill).toHaveBeenCalledWith(true);
    expect(backend.setRealLimit).not.toHaveBeenCalled();
    scheduler.advance(300);
    await flush();
    expect(backend.setRealLimit).toHaveBeenCalledWith(40);
  });
});
