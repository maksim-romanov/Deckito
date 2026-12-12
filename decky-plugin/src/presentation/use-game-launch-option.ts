import { useEffect, useRef, useState } from "react";
import type { Backend, LaunchOptionAnalysis, LaunchOptionsPort } from "../application/ports";
import type { InstalledGame } from "../domain/games";

const READ_TIMEOUT_MS = 4000;
const WRITE_CONFIRM_TIMEOUT_MS = 4000;

export const UNSAFE_PLACEMENT =
  "Cannot place the argument safely; edit the launch options in Steam Properties";

type Change =
  | { kind: "none" }
  | { kind: "write"; next: string }
  | { kind: "failed"; reason: string };

const messageOf = (error: unknown): string =>
  error instanceof Error ? error.message : String(error);

const planChange = async (backend: Backend, options: string, enabled: boolean): Promise<Change> => {
  let next: string | null;
  try {
    next = await backend.changeLaunchOption(options, enabled);
  } catch (error) {
    return { kind: "failed", reason: messageOf(error) };
  }
  if (next === null) return { kind: "failed", reason: UNSAFE_PLACEMENT };
  if (next === options.trim()) return { kind: "none" };
  return { kind: "write", next };
};

/** One game's launch options: what Steam reports, what the backend says about them, and a confirmed write. */
export const useGameLaunchOption = (
  game: InstalledGame,
  backend: Backend,
  launchOptions: LaunchOptionsPort,
) => {
  const [options, setOptions] = useState<string | null>(null);
  const [analysis, setAnalysis] = useState<LaunchOptionAnalysis | null>(null);
  const [unreadable, setUnreadable] = useState(false);
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const expected = useRef<{ options: string; timer: ReturnType<typeof setTimeout> } | null>(null);

  useEffect(() => {
    const readTimer = setTimeout(() => setUnreadable(true), READ_TIMEOUT_MS);
    let stop: () => void = () => {};
    try {
      stop = launchOptions.watch(game, (next) => {
        clearTimeout(readTimer);
        setUnreadable(false);
        setOptions(next);
        if (expected.current?.options === next.trim()) {
          clearTimeout(expected.current.timer);
          expected.current = null;
          setPending(false);
        }
      });
    } catch {
      setUnreadable(true);
    }
    return () => {
      clearTimeout(readTimer);
      if (expected.current) clearTimeout(expected.current.timer);
      stop();
    };
  }, [game, launchOptions]);

  useEffect(() => {
    if (options === null) return;
    let alive = true;
    backend
      .analyzeLaunchOption(options)
      .then((result) => {
        if (alive) setAnalysis(result);
      })
      .catch((error) => console.error("Deckito: could not analyze launch options", error));
    return () => {
      alive = false;
    };
  }, [options, backend]);

  const write = (next: string) => {
    setFailure(null);
    setPending(true);
    const timer = setTimeout(() => {
      expected.current = null;
      setPending(false);
      setFailure("Steam did not confirm the change");
    }, WRITE_CONFIRM_TIMEOUT_MS);
    expected.current = { options: next, timer };
    try {
      launchOptions.write(game, next);
    } catch (error) {
      clearTimeout(timer);
      expected.current = null;
      setPending(false);
      setFailure(messageOf(error));
    }
  };

  const toggle = async (enabled: boolean) => {
    if (options === null || pending) return;
    const change = await planChange(backend, options, enabled);
    if (change.kind === "failed") setFailure(change.reason);
    else if (change.kind === "write") write(change.next);
  };

  return { options, analysis, unreadable, pending, failure, toggle };
};
