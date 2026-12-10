import { callable } from "@decky/api";
import {
  ButtonItem,
  DialogBody,
  DialogControlsSection,
  DialogHeader,
  Focusable,
  ModalRoot,
  PanelSectionRow,
  Router,
  TextField,
  ToggleField,
} from "@decky/ui";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  filterGames,
  getInstalledGames,
  type InstalledGame,
  isSteamLaunchOptionApiAvailable,
  watchLaunchOptions,
  writeLaunchOptions,
} from "./steamLaunchOptions";

interface Analysis {
  enabled: boolean;
  editable: boolean;
}

const analyzeLaunchOption = callable<[options: string], Analysis>("analyze_launch_option");
const changeLaunchOption = callable<[options: string, enabled: boolean], string | null>(
  "change_launch_option",
);

const READ_TIMEOUT_MS = 4000;
const WRITE_CONFIRM_TIMEOUT_MS = 4000;
const MUTED_COLOR = "#b9cbd0";
const ATTENTION_COLOR = "#c89558";
const ERROR_COLOR = "#d96d79";

const noteStyle = {
  marginTop: "4px",
  fontSize: "12px",
  lineHeight: 1.35,
  overflowWrap: "anywhere" as const,
};
const optionsStyle = {
  display: "inline-block",
  maxWidth: "100%",
  marginTop: "6px",
  padding: "3px 7px",
  borderRadius: "4px",
  background: "rgba(0, 0, 0, 0.3)",
  fontFamily: "monospace",
  fontSize: "11px",
  overflowWrap: "anywhere" as const,
};

const runningAppId = (): number | null => {
  const appId = Number(Router.MainRunningApp?.appid);
  return Number.isInteger(appId) && appId > 0 ? appId : null;
};

const GameRow = ({ game, running }: { game: InstalledGame; running: boolean }) => {
  const [options, setOptions] = useState<string | null>(null);
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [unreadable, setUnreadable] = useState(false);
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const expected = useRef<{ options: string; timer: ReturnType<typeof setTimeout> } | null>(null);

  useEffect(() => {
    const readTimer = setTimeout(() => setUnreadable(true), READ_TIMEOUT_MS);
    let stop: () => void = () => {};
    try {
      stop = watchLaunchOptions(game, (next) => {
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
  }, [game]);

  useEffect(() => {
    if (options === null) return;
    let alive = true;
    analyzeLaunchOption(options)
      .then((result) => {
        if (alive) setAnalysis(result);
      })
      .catch((error) => console.error("Deckito: could not analyse launch options", error));
    return () => {
      alive = false;
    };
  }, [options]);

  const toggle = async (enabled: boolean) => {
    if (options === null || pending) return;
    let next: string | null;
    try {
      next = await changeLaunchOption(options, enabled);
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error));
      return;
    }
    if (next === null) {
      setFailure("Cannot place the argument safely; edit the launch options in Steam Properties");
      return;
    }
    if (next === options.trim()) return;
    setFailure(null);
    setPending(true);
    const timer = setTimeout(() => {
      expected.current = null;
      setPending(false);
      setFailure("Steam did not confirm the change");
    }, WRITE_CONFIRM_TIMEOUT_MS);
    expected.current = { options: next, timer };
    try {
      writeLaunchOptions(game, next);
    } catch (error) {
      clearTimeout(timer);
      expected.current = null;
      setPending(false);
      setFailure(error instanceof Error ? error.message : String(error));
    }
  };

  const description = (
    <div>
      {running && (
        <div style={{ ...noteStyle, color: MUTED_COLOR }}>
          Running now: restart the game to apply changes
        </div>
      )}
      {unreadable ? (
        <div style={{ ...noteStyle, color: ERROR_COLOR }}>Launch options could not be read</div>
      ) : options === null ? null : options ? (
        <div style={optionsStyle}>{options}</div>
      ) : (
        <div style={{ ...noteStyle, color: MUTED_COLOR }}>No launch options</div>
      )}
      {analysis && !analysis.editable && !failure && (
        <div style={{ ...noteStyle, color: ATTENTION_COLOR }}>
          Cannot place the argument safely; edit the launch options in Steam Properties
        </div>
      )}
      {failure && <div style={{ ...noteStyle, color: ERROR_COLOR }}>{failure}</div>}
    </div>
  );

  return (
    <ToggleField
      label={game.isShortcut ? `${game.name} (non-Steam)` : game.name}
      description={description}
      checked={analysis?.enabled ?? false}
      disabled={
        unreadable || analysis === null || pending || (!analysis.editable && !analysis.enabled)
      }
      onChange={toggle}
    />
  );
};

export const LaunchOptionModal = ({ closeModal }: { closeModal?: () => void }) => {
  const runningId = useMemo(runningAppId, []);
  const games = useMemo(() => {
    if (!isSteamLaunchOptionApiAvailable()) return [];
    const installed = getInstalledGames();
    return runningId === null
      ? installed
      : [
          ...installed.filter((game) => game.appId === runningId),
          ...installed.filter((game) => game.appId !== runningId),
        ];
  }, [runningId]);
  const [query, setQuery] = useState("");
  const shown = useMemo(() => filterGames(games, query), [games, query]);

  return (
    <ModalRoot closeModal={closeModal}>
      <DialogHeader>Add launch option</DialogHeader>
      <DialogBody>
        <Focusable flow-children="column">
          <div
            style={{ color: MUTED_COLOR, fontSize: "12px", lineHeight: 1.4, marginBottom: "12px" }}
          >
            Turn a game on to add the Deckito argument to its Steam launch options. Turning it off
            removes only that argument and keeps the game's other options. Changes apply the next
            time the game starts.
          </div>
          <div
            style={{
              color: ATTENTION_COLOR,
              fontSize: "12px",
              lineHeight: 1.4,
              marginBottom: "12px",
            }}
          >
            Do not enable the layer for games with anti-cheat or online modes. It is loaded into the
            game process and the publisher may treat it as cheating.
          </div>
          {games.length > 0 && (
            <TextField
              aria-label="Search for a game"
              {...{ placeholder: "Search for a game" }}
              value={query}
              bShowClearAction
              onChange={(event) => setQuery(event.target.value)}
            />
          )}
          {games.length === 0 && <div>No installed games found.</div>}
          {games.length > 0 && shown.length === 0 && <div>No games match "{query.trim()}".</div>}
          {shown.map((game) => (
            <GameRow key={game.appId} game={game} running={game.appId === runningId} />
          ))}
          <DialogControlsSection>
            <PanelSectionRow>
              <ButtonItem layout="below" onClick={closeModal}>
                Close
              </ButtonItem>
            </PanelSectionRow>
          </DialogControlsSection>
        </Focusable>
      </DialogBody>
    </ModalRoot>
  );
};
