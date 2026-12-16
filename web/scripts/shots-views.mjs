// Screenshots of the Explore point cloud and Metric page (docs/img/proto-*.png), taken on the mock plane
// (`?mock=1`, fictional players) in a real Chromium from the built `dist/`.
// `cd web && npm run build && node scripts/shots-views.mjs` (or `rrun` on the build machine).
import { createReadStream, existsSync, statSync } from "node:fs"
import { createServer } from "node:http"
import { extname, join, normalize } from "node:path"
import { chromium } from "playwright"

const dist = join(process.cwd(), "dist")
const out = join(process.cwd(), "..", "docs", "img")

const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".webp": "image/webp",
  ".png": "image/png",
  ".json": "application/json"
}
const server = createServer((req, res) => {
  const path = normalize(decodeURIComponent((req.url ?? "/").split("?")[0])).replace(/^(\.\.[/\\])+/, "")
  let file = join(dist, path)
  if (!existsSync(file) || statSync(file).isDirectory()) file = join(dist, "index.html")
  res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" })
  createReadStream(file).pipe(res)
})
const port = await new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)))
const base = `http://127.0.0.1:${port}/?mock=1&lang=en`

const browser = await chromium.launch()
const shot = async (name, route, viewport, wait, prepare) => {
  const page = await browser.newPage({ viewport, deviceScaleFactor: 2 })
  page.on("pageerror", (e) => console.error("pageerror:", e.message))
  page.on("console", (m) => {
    if (m.type() === "error") console.error("console error:", m.text().slice(0, 300))
  })
  await page.goto(`${base}${route}`, { waitUntil: "load" })
  await page.waitForSelector(wait, { timeout: 20000 })
  if (wait.includes("ui-pointcloud")) {
    await page.waitForFunction(
      () => {
        const el = document.querySelector(".ui-pointcloud")
        return el !== null && el.dataset.draws !== undefined && Number(el.dataset.draws) > 0
      },
      null,
      { timeout: 20000 }
    )
  }
  if (prepare !== undefined) await prepare(page)
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, `${name}.png`) })
  await page.close()
  console.log(`docs/img/${name}.png`)
}

await shot("proto-explore", "#/explore", { width: 1440, height: 900 }, ".app-page.explore .ui-pointcloud canvas")
await shot(
  "proto-explore-brush",
  "#/explore",
  { width: 1440, height: 900 },
  ".app-page.explore .ui-pointcloud canvas",
  async (page) => {
    const box = await page.locator(".app-page.explore .ui-pointcloud").boundingBox()
    if (box === null) throw new Error("explore canvas box")
    await page.keyboard.down("Shift")
    await page.mouse.move(box.x + box.width * 0.22, box.y + box.height * 0.22)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width * 0.58, box.y + box.height * 0.56, { steps: 8 })
    await page.mouse.up()
    await page.keyboard.up("Shift")
    await page.waitForFunction(
      () => document.querySelector(".app-page.explore .ui-panel-title")?.textContent === "Selection",
      null,
      { timeout: 10000 }
    )
  }
)
await shot(
  "proto-metric",
  "#/metric/gold_diff_15",
  { width: 1440, height: 1100 },
  ".app-page.metric .ui-chart-svg.histogram"
)
await shot(
  "proto-explore-phone",
  "#/explore",
  { width: 390, height: 1100 },
  ".app-page.explore .ui-pointcloud canvas"
)
await browser.close()
server.close()
