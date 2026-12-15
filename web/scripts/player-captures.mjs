// Captures of the player sheet (1440, 1920, 390): real API, a champion filter, then the mock with ratings.
// `cd web && node scripts/player-captures.mjs [http://127.0.0.1:18080] ["IRONMAN 140"]`
import { mkdirSync } from "node:fs"
import { join } from "node:path"
import { chromium } from "playwright"

const base = process.argv[2] ?? "http://127.0.0.1:18080"
const wanted = process.argv[3] ?? "IRONMAN 140"
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const api = async (path) => (await fetch(`${base}/api${path}`)).json()
const found = (await api(`/players?period=30&q=${encodeURIComponent(wanted)}&limit=5`)).players
const top = found[0] ?? (await api("/players?period=30&sort=games&limit=1")).players[0]
console.log("player:", top.riot_id)
const detail = await api(`/players/${encodeURIComponent(top.puuid)}?period=30`)
const champ = [...detail.champions].sort((a, b) => b.games - a.games)[0].champion_name
const browser = await chromium.launch()
const sizes = [[1440, 900], [1920, 1080], [390, 844]]
const shot = async (w, h, target, name, act) => {
  const ctx = await browser.newContext({
    viewport: { width: w, height: h },
    deviceScaleFactor: w < 500 ? 2 : 1,
    locale: "en-US",
    ...(w < 500 ? { isMobile: true, hasTouch: true } : {})
  })
  const page = await ctx.newPage()
  page.on("pageerror", (e) => console.log("pageerror:", e.message))
  page.on("console", (m) => m.type() === "error" && console.log("console error:", m.text().slice(0, 200)))
  await page.goto(`${base}/${target}`, { waitUntil: "load" })
  await page.waitForSelector(".pl:not(.pending) .ui-mgrid-row", { timeout: 60000 })
  if (act) await act(page)
  await page.waitForTimeout(2500)
  // The page scrolls inside the shell: grow the window to the content for a full capture.
  const height = await page.evaluate(() => document.querySelector(".app-body").scrollHeight + 60)
  await page.setViewportSize({ width: w, height: Math.min(height, 6000) })
  await page.waitForTimeout(500)
  await page.screenshot({ path: join(out, `${name}-${w}.png`) })
  // A phone page is very tall: two readable slices (the top, then the champions and the first metrics).
  if (w < 500) {
    for (const [i, y] of [["top", 0], ["mid", 1000]]) {
      await page.screenshot({
        path: join(out, `${name}-${w}-${i}.png`),
        fullPage: true,
        clip: { x: 0, y, width: w, height: 1000 }
      })
    }
  }
  await ctx.close()
}
// A player of the mock snapshot (`src/mock/player/`): three roles, 123 games, ratings.
const MOCK_PLAYER = "d-xBSZHUDwz_xnKTRmCZhPzPuvDr1U-TJWVHsIMa37TozNfODUK4g-QdB3fu___RlBD3f5A-yOnlHA"
const route = `#/player/${encodeURIComponent(top.puuid)}`
for (const [w, h] of sizes) {
  await shot(w, h, `?lang=en${route}`, "player", null)
  await shot(w, h, `?lang=en${route}`, "player-champion", async (page) => {
    await page.locator(".ui-list tr.link").first().click()
    await page.waitForTimeout(1500)
  })
  await shot(w, h, `?lang=en&mock=1#/player/${MOCK_PLAYER}`, "player-mock", null)
}
await browser.close()
