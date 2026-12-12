import { realLimitMax } from "../domain/rules";
import type { State } from "../domain/state";
import type { Backend, Cancel, Logger, Notifier, Scheduler } from "./ports";

const SLIDER_DELAY_MS = 400;
const TOGGLE_DELAY_MS = 120;
const POLL_INTERVAL_MS = 2000;

export interface PanelDependencies {
  backend: Backend;
  notifier: Notifier;
  logger: Logger;
  scheduler: Scheduler;
}

/**
 * Holds the panel's state. Changes show at once and reach the backend after a short delay, one write per setting;
 * polling never overwrites a state that has a write in flight.
 */
export class PanelController {
  private snapshot: State | null = null;
  private readonly listeners = new Set<() => void>();
  private readonly timers = new Map<string, Cancel>();
  private pending = 0;
  private writes = 0;
  private polling = false;

  private readonly dependencies: PanelDependencies;

  constructor(dependencies: PanelDependencies) {
    this.dependencies = dependencies;
  }

  readonly getSnapshot = (): State | null => this.snapshot;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Starts polling; the returned function stops it and forgets what was not written yet. */
  start(): () => void {
    void this.refresh();
    const stopPolling = this.dependencies.scheduler.every(
      POLL_INTERVAL_MS,
      () => void this.refresh(),
    );
    return () => {
      stopPolling();
      for (const cancel of this.timers.values()) cancel();
      this.timers.clear();
      this.pending = 0;
      this.snapshot = null;
    };
  }

  async refresh(): Promise<void> {
    if (this.polling || this.pending > 0) return;
    this.polling = true;
    const writesBefore = this.writes;
    try {
      const next = await this.dependencies.backend.getState();
      if (this.writes === writesBefore && this.pending === 0) this.publish(next);
    } catch (error) {
      this.dependencies.logger.error("could not read state", error);
    } finally {
      this.polling = false;
    }
  }

  setAuto(enabled: boolean): void {
    this.change(
      "auto",
      { auto: enabled },
      () => this.dependencies.backend.setAuto(enabled),
      TOGGLE_DELAY_MS,
    );
  }

  setExactFill(enabled: boolean): void {
    this.change(
      "exact",
      { exact_fill: enabled },
      () => this.dependencies.backend.setExactFill(enabled),
      TOGGLE_DELAY_MS,
    );
  }

  setOverlay(visible: boolean): void {
    this.change(
      "overlay",
      { overlay: visible },
      () => this.dependencies.backend.setOverlay(visible),
      TOGGLE_DELAY_MS,
    );
  }

  setTarget(fps: number): void {
    if (fps === this.snapshot?.target_fps) return;
    this.change(
      "target",
      { target_fps: fps },
      () => this.dependencies.backend.setTarget(fps),
      SLIDER_DELAY_MS,
    );
  }

  setRealLimit(fps: number): void {
    this.change(
      "limit",
      { real_limit: fps },
      () => this.dependencies.backend.setRealLimit(fps),
      SLIDER_DELAY_MS,
    );
  }

  setFactor(factor: State["factor"]): void {
    if (factor === this.snapshot?.factor) return;
    this.change(
      "factor",
      { factor, real_limit: realLimitMax(factor) },
      () => this.dependencies.backend.setFactor(factor),
      SLIDER_DELAY_MS,
    );
  }

  private change(
    key: string,
    patch: Partial<State>,
    write: () => Promise<void>,
    delayMs: number,
  ): void {
    if (this.snapshot) this.publish({ ...this.snapshot, ...patch });
    this.writes += 1;
    const waiting = this.timers.get(key);
    if (waiting === undefined) this.pending += 1;
    else waiting();
    this.timers.set(
      key,
      this.dependencies.scheduler.after(delayMs, () => void this.flush(key, write)),
    );
  }

  private async flush(key: string, write: () => Promise<void>): Promise<void> {
    try {
      await write();
    } catch (error) {
      this.dependencies.logger.error(`could not change ${key}`, error);
      this.dependencies.notifier.notify("Not applied. Is the game still running?");
    } finally {
      this.timers.delete(key);
      this.pending -= 1;
      void this.refresh();
    }
  }

  private publish(next: State): void {
    this.snapshot = next;
    for (const listener of this.listeners) listener();
  }
}
