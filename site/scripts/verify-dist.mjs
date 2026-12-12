import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const DIST = new URL("../dist/", import.meta.url).pathname;
const BASE = "/Deckito-LFG/";
const failures = [];

const walk = (directory) =>
  readdirSync(directory).flatMap((name) => {
    const path = join(directory, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });

const pages = walk(DIST).filter((path) => path.endsWith(".html"));
for (const required of ["index.html", "404.html", "favicon.svg", "og.jpg"]) {
  if (!existsSync(join(DIST, required))) failures.push(`missing ${required}`);
}

for (const page of pages) {
  const html = readFileSync(page, "utf8");
  for (const [, value] of html.matchAll(/\b(?:href|src)="(\/[^"]*)"/g)) {
    if (value.startsWith("//")) continue;
    if (!value.startsWith(BASE)) {
      failures.push(`${page.replace(DIST, "")}: link outside base: ${value}`);
      continue;
    }
    const target = value.slice(BASE.length).split(/[?#]/)[0];
    const path = join(DIST, target || "index.html");
    if (!existsSync(path)) failures.push(`${page.replace(DIST, "")}: broken ${value}`);
  }
}

if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log(`verify-dist: ${pages.length} pages ok`);
