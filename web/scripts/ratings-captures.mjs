// Captures of the ratings screens on the mock (`?mock=1&lang=en`), at 1440, 1920 and 390:
// scouting sorted by rating, scouting on a champion, a player sheet with the rating's detail open, the comparison.
// `cd web && npm run build && node scripts/ratings-captures.mjs`.
import { createReadStream, existsSync, mkdirSync, readFileSync, statSync } from "node:fs"
import { createServer } from "node:http"
import { extname, join, normalize } from "node:path"
import { chromium } from "playwright"

const dist = join(process.cwd(), "dist")
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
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
await new Promise((r) => server.listen(4181, "127.0.0.1", r))
const base = "http://127.0.0.1:4181/?mock=1&lang=en"
const players = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8")).players
const A = players.find((p) => p.main_role === "MIDDLE").puuid
const B = players.filter((p) => p.main_role === "MIDDLE")[1].puuid
const CHAMPION = process.argv[2] ?? "Ahri"

const browser = await chromium.launch()
const open = async (w, h) => {
  const ctx = await browser.newContext({
    viewport: { width: w, height: h },
    deviceScaleFactor: w < 500 ? 2 : 1,
    locale: "en-US",
    ...(w < 500 ? { isMobile: true, hasTouch: true } : {})
  })
  const page = await ctx.newPage()
  page.on("pageerror", (e) => console.log("pageerror:", e.message))
  page.on("console", (m) => m.type() === "error" && console.log("console error:", m.text().slice(0, 200)))
  return { ctx, page }
}
const grow = async (page, w) => {
  const height = await page.evaluate(() => document.querySelector(".app-body").scrollHeight + 80)
  await page.setViewportSize({ width: w, height: Math.min(Math.max(height, 500), 3200) })
  await page.waitForTimeout(400)
}

for (const [w, h] of [[1440, 900], [1920, 1080], [390, 844]]) {
  {
    const { ctx, page } = await open(w, h)
    await page.goto(`${base}#/`, { waitUntil: "load" })
    await page.waitForSelector(".ui-dt-row", { timeout: 30000 })
    await page.waitForTimeout(1200)
    await page.screenshot({ path: join(out, `ratings-scouting-${w}.png`) })
    await page.getByRole("button", { name: "Champion", exact: true }).click()
    await page.waitForTimeout(500)
    await page.screenshot({ path: join(out, `ratings-picker-${w}.png`) })
    await page.keyboard.type(CHAMPION)
    await page.waitForTimeout(300)
    await page.keyboard.press("Enter")
    await page.waitForTimeout(1500)
    await page.screenshot({ path: join(out, `ratings-champion-${w}.png`) })
    await ctx.close()
  }
  {
    const { ctx, page } = await open(w, h)
    await page.goto(`${base}#/player/${encodeURIComponent(A)}`, { waitUntil: "load" })
    await page.waitForSelector(".pl:not(.pending) .ui-tile", { timeout: 30000 })
    await page.waitForTimeout(1500)
    await grow(page, w)
    const tile = page.locator(".ui-tile.has-pop").first()
    if (w < 500) await tile.focus()
    else await tile.hover()
    await page.waitForTimeout(500)
    await page.screenshot({ path: join(out, `ratings-player-${w}.png`) })
    // The champion table (one call), then the sheet on a champion.
    await page.mouse.move(0, 0)
    await page.locator(".ui-list tr.link, .ui-list [role=row].link").first().click().catch(() => {})
    await page.waitForTimeout(1200)
    await tile.hover().catch(() => {})
    await page.screenshot({ path: join(out, `ratings-player-champion-${w}.png`) })
    await ctx.close()
  }
  {
    const { ctx, page } = await open(w, h)
    await page.goto(`${base}#/compare/${encodeURIComponent(A)}/${encodeURIComponent(B)}`, { waitUntil: "load" })
    await page.waitForSelector(".app-head.compact", { timeout: 30000 })
    await page.waitForFunction(() => !document.querySelector(".ui-skeleton"), null, { timeout: 30000 })
    await page.waitForTimeout(1200)
    await page.screenshot({ path: join(out, `ratings-compare-${w}.png`) })
    await ctx.close()
  }
}
await browser.close()
server.close()
