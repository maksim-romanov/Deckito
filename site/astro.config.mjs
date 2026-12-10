import { defineConfig } from "astro/config";

export default defineConfig({
  site: "https://maksim-romanov.github.io",
  base: "/Deckito",
  output: "static",
  compressHTML: true,
  build: { inlineStylesheets: "always" },
  vite: { build: { assetsInlineLimit: 0 } },
});
