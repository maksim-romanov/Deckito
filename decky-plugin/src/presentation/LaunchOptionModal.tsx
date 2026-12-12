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
import { useMemo, useState } from "react";
import type { Backend, LaunchOptionsPort } from "../application/ports";
import { filterGames, type InstalledGame } from "../domain/games";
import { UNSAFE_PLACEMENT, useGameLaunchOption } from "./use-game-launch-option";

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

interface GameRowProps {
  game: InstalledGame;
  running: boolean;
  backend: Backend;
  launchOptions: LaunchOptionsPort;
}

const CurrentOptions = ({
  options,
  unreadable,
}: {
  options: string | null;
  unreadable: boolean;
}) => {
  if (unreadable) {
    return <div style={{ ...noteStyle, color: ERROR_COLOR }}>Launch options could not be read</div>;
  }
  if (options === null) return null;
  if (options === "")
    return <div style={{ ...noteStyle, color: MUTED_COLOR }}>No launch options</div>;
  return <div style={optionsStyle}>{options}</div>;
};

const GameRow = ({ game, running, backend, launchOptions }: GameRowProps) => {
  const { options, analysis, unreadable, pending, failure, toggle } = useGameLaunchOption(
    game,
    backend,
    launchOptions,
  );

  const description = (
    <div>
      {running && (
        <div style={{ ...noteStyle, color: MUTED_COLOR }}>
          Running now: restart the game to apply changes
        </div>
      )}
      <CurrentOptions options={options} unreadable={unreadable} />
      {analysis && !analysis.editable && !failure && (
        <div style={{ ...noteStyle, color: ATTENTION_COLOR }}>{UNSAFE_PLACEMENT}</div>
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

interface LaunchOptionModalProps {
  backend: Backend;
  launchOptions: LaunchOptionsPort;
  closeModal?: () => void;
}

export const LaunchOptionModal = ({
  backend,
  launchOptions,
  closeModal,
}: LaunchOptionModalProps) => {
  const runningId = useMemo(runningAppId, []);
  const games = useMemo(() => {
    if (!launchOptions.isAvailable()) return [];
    const installed = launchOptions.installedGames();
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
            <GameRow
              key={game.appId}
              game={game}
              running={game.appId === runningId}
              backend={backend}
              launchOptions={launchOptions}
            />
          ))}
          <DialogControlsSection>
            <PanelSectionRow>
              <ButtonItem layout="below" {...(closeModal ? { onClick: closeModal } : {})}>
                Close
              </ButtonItem>
            </PanelSectionRow>
          </DialogControlsSection>
        </Focusable>
      </DialogBody>
    </ModalRoot>
  );
};
