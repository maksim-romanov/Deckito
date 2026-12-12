import { defineConfig } from "astro/config";

export default defineConfig({
  site: "https://maksim-romanov.github.io",
  base: "/Deckito-LFG",
  output: "static",
  compressHTML: true,
  build: { inlineStylesheets: "always" },
  vite: {
    build: { assetsInlineLimit: 0 },
    define: { __BUILD_ID__: JSON.stringify((process.env.GITHUB_SHA ?? "dev").slice(0, 8)) },
  },
});
