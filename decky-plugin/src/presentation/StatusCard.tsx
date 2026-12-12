import { PanelSectionRow } from "@decky/ui";
import { addedFps, modeLine, restartNeeded } from "../domain/rules";
import type { State } from "../domain/state";

const UNKNOWN = "–";

export const StatusCard = ({ state }: { state: State }) => (
  <>
    <PanelSectionRow>
      <div>
        Now: <b>{modeLine(state)}</b>
      </div>
    </PanelSectionRow>
    {restartNeeded(state) && (
      <PanelSectionRow>
        <div>Restart the game to use this setting.</div>
      </PanelSectionRow>
    )}
    <PanelSectionRow>
      <div>
        Real {state.real_fps ?? UNKNOWN} · Shown {state.shown_fps ?? UNKNOWN} · Added{" "}
        {addedFps(state) ?? UNKNOWN} FPS
      </div>
    </PanelSectionRow>
    <PanelSectionRow>
      <div>
        Present hook {state.hook_ms ?? UNKNOWN} ms · Lost frames {state.lost_percent ?? UNKNOWN}%
      </div>
    </PanelSectionRow>
  </>
);
