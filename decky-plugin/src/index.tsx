import { definePlugin } from "@decky/api";
import { staticClasses } from "@decky/ui";
import { FaFilm } from "react-icons/fa";
import { composeApp } from "./composition";
import { Content } from "./presentation/Content";

export default definePlugin(() => {
  const app = composeApp();
  return {
    name: "Deckito",
    titleView: (
      <div className={staticClasses.Title}>
        Deckito <small>v{app.version}</small>
      </div>
    ),
    content: <Content app={app} />,
    icon: <FaFilm />,
    onDismount() {},
  };
});
