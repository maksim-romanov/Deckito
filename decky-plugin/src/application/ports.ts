import type { InstalledGame } from "../domain/games";
import type { State } from "../domain/state";

export interface LaunchOptionAnalysis {
  enabled: boolean;
  editable: boolean;
}

/** The plugin's Python backend. */
export interface Backend {
  getState(): Promise<State>;
  setFactor(factor: number): Promise<void>;
  setAuto(enabled: boolean): Promise<void>;
  setExactFill(enabled: boolean): Promise<void>;
  setTarget(fps: number): Promise<void>;
  setRealLimit(fps: number): Promise<void>;
  setOverlay(visible: boolean): Promise<void>;
  analyzeLaunchOption(options: string): Promise<LaunchOptionAnalysis>;
  changeLaunchOption(options: string, enabled: boolean): Promise<string | null>;
}

/** Steam's own client: the games list and their launch options. */
export interface LaunchOptionsPort {
  isAvailable(): boolean;
  installedGames(): InstalledGame[];
  /** Reports the options now and after every change until the returned function is called. */
  watch(game: InstalledGame, onOptions: (options: string) => void): () => void;
  write(game: InstalledGame, options: string): void;
}

export interface Notifier {
  notify(message: string): void;
}

export interface Logger {
  error(message: string, error: unknown): void;
}

export type Cancel = () => void;

export interface Scheduler {
  after(delayMs: number, run: () => void): Cancel;
  every(periodMs: number, run: () => void): Cancel;
}
