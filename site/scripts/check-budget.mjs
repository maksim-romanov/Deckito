import { readdirSync, readFileSync, statSync } from "node:fs";
import { gzipSync } from "node:zlib";

const DIST = new URL("../dist/", import.meta.url);
const BASE = "/Deckito/";
const BUDGET_KB = { script: 14, html: 12, firstLoad: 150 };

const kilobytes = (bytes) => bytes / 1024;
const gzipped = (path) => gzipSync(readFileSync(path)).length;

const html = readFileSync(new URL("index.html", DIST), "utf8");
const posterPath = html.match(/<link rel="preload" as="image" href="([^"]+)"/)?.[1];
const assets = new URL("_astro/", DIST);
const scripts = readdirSync(assets).filter((name) => name.endsWith(".js"));

const scriptBytes = scripts.reduce((sum, name) => sum + gzipped(new URL(name, assets)), 0);
const htmlBytes = gzipSync(html).length;
const posterBytes = posterPath ? statSync(new URL(posterPath.replace(BASE, ""), DIST)).size : 0;
const firstLoadBytes = scriptBytes + htmlBytes + posterBytes;

const rows = [
  ["scripts (gzip)", scriptBytes, BUDGET_KB.script],
  ["html (gzip)", htmlBytes, BUDGET_KB.html],
  ["first load: html + scripts + poster", firstLoadBytes, BUDGET_KB.firstLoad],
];
let failed = false;
for (const [label, bytes, limit] of rows) {
  const over = kilobytes(bytes) > limit;
  failed ||= over;
  console.log(`${over ? "FAIL" : "ok  "} ${label}: ${kilobytes(bytes).toFixed(1)} KB (budget ${limit} KB)`);
}
if (!posterPath) {
  console.log("FAIL no preloaded poster found");
  failed = true;
}
process.exit(failed ? 1 : 0);
