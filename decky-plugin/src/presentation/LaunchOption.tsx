import { ButtonItem, PanelSection, PanelSectionRow, showModal } from "@decky/ui";
import type { Backend, LaunchOptionsPort } from "../application/ports";
import { LaunchOptionModal } from "./LaunchOptionModal";

export const LaunchOption = ({
  backend,
  launchOptions,
}: {
  backend: Backend;
  launchOptions: LaunchOptionsPort;
}) => (
  <PanelSection title="Launch option">
    <PanelSectionRow>
      <ButtonItem
        layout="below"
        description="Adds or removes the Deckito argument for a game. Applies on the next launch."
        onClick={() =>
          showModal(<LaunchOptionModal backend={backend} launchOptions={launchOptions} />)
        }
      >
        Add launch option
      </ButtonItem>
    </PanelSectionRow>
  </PanelSection>
);
