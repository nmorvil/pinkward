// Render the sections of charts.html (written by scripts/ratings-impact.py) as PNG files with Playwright.
// Run on the build machine: cd web && node ../scripts/ratings-impact-charts.mjs <charts.html> <img dir>
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const [htmlPath, imgDir] = process.argv.slice(2);
if (!htmlPath || !imgDir) {
  console.error("usage: node scripts/ratings-impact-charts.mjs <charts.html> <img dir>");
  process.exit(1);
}
const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
let playwright;
for (const candidate of [
  path.resolve(here, "..", "web", "node_modules", "playwright"),
  path.resolve(process.cwd(), "node_modules", "playwright"),
]) {
  try {
    playwright = require(candidate);
    break;
  } catch {}
}
if (!playwright) {
  console.error("playwright not found (run npm install in web/)");
  process.exit(1);
}
fs.mkdirSync(imgDir, { recursive: true });
const browser = await playwright.chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1000, height: 900 }, deviceScaleFactor: 2 });
await page.goto(pathToFileURL(path.resolve(htmlPath)).href);
await page.evaluate(() => document.fonts.ready);
const sections = await page.locator("section.chart").all();
for (const section of sections) {
  const file = await section.getAttribute("data-file");
  const out = path.resolve(imgDir, file);
  await section.screenshot({ path: out });
  console.log(out);
}
await browser.close();
