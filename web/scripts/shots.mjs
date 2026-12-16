// The README's screenshots (docs/img/), taken on the mock snapshot (`?mock=1`, fictional players) in a real Chromium.
// `cd web && npm run shots` (it builds first). Champion icons come from CommunityDragon: the network is needed.
import { createReadStream, existsSync, statSync } from "node:fs"
import { createServer } from "node:http"
import { extname, join, normalize } from "node:path"
import { chromium } from "playwright"

const dist = join(process.cwd(), "dist")
const out = join(process.cwd(), "..", "docs", "img")
const PLAYER = "mock-puuid-5t7Ct3B_kWKSJCiYs1zX6LzPalrJnUNPv_j9ELESWq4cbo9v78-GuKugTq-pU0NjPFv"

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
const shot = async (name, route, viewport) => {
  const page = await browser.newPage({ viewport, deviceScaleFactor: 2 })
  await page.goto(`${base}${route}`, { waitUntil: "networkidle" })
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, `${name}.png`) })
  await page.close()
  console.log(`docs/img/${name}.png`)
}

await shot("scouting", "#/", { width: 1440, height: 810 })
await shot("player", `#/player/${PLAYER}`, { width: 1440, height: 1100 })
await shot("player-phone", `#/player/${PLAYER}`, { width: 390, height: 1100 })
await browser.close()
server.close()
