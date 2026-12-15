// Captures of the LP curve on the player sheet (1440, 390, French, real data).
// `cd web && node scripts/lp-captures.mjs [http://127.0.0.1:18080]`
import { mkdirSync } from "node:fs"
import { join } from "node:path"
import { chromium } from "playwright"

const base = process.argv[2] ?? "http://127.0.0.1:18080"
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const api = async (path) => (await fetch(`${base}/api${path}`)).json()
const wanted = process.argv[3] ?? "TwTv Hawkella"
const found = (await api(`/players?period=30&q=${encodeURIComponent(wanted)}&limit=5`)).players
const top = found[0] ?? (await api("/players?period=30&sort=games&limit=1")).players[0]
console.log("player:", top.riot_id)
const browser = await chromium.launch()
for (const [w, h, touch] of [[1440, 900, false], [390, 844, true]]) {
  const ctx = await browser.newContext({
    viewport: { width: w, height: h },
    deviceScaleFactor: 2,
    locale: "fr-FR",
    ...(touch ? { isMobile: true, hasTouch: true } : {})
  })
  const page = await ctx.newPage()
  page.on("pageerror", (e) => console.log("pageerror:", e.message))
  page.on("console", (m) => m.type() === "error" && console.log("console error:", m.text().slice(0, 200)))
  await page.goto(`${base}/?lang=fr#/player/${encodeURIComponent(top.puuid)}`, { waitUntil: "load" })
  await page.waitForSelector(".pl:not(.pending) .ui-mgrid-row", { timeout: 60000 })
  await page.waitForTimeout(2500)
  const height = await page.evaluate(() => {
    const body = document.querySelector(".pl").closest(".app-body")
    return body.scrollHeight + body.getBoundingClientRect().top + 60
  })
  console.log(`content height ${w}: ${height}`)
  await page.setViewportSize({ width: w, height: Math.min(height, 8000) })
  await page.waitForTimeout(600)
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)
  if (overflow > 0) console.log(`overflow ${w}: ${overflow}px`)
  await page.screenshot({ path: join(out, `lp-player-${w}.png`) })
  const panel = page.locator(".pl .ui-panel", { hasText: "LP au fil du temps" }).first()
  await panel.scrollIntoViewIfNeeded()
  await page.waitForTimeout(300)
  await panel.screenshot({ path: join(out, `lp-panel-${w}.png`) })
  const recent = page.locator(".pl .ui-panel", { hasText: "Dernières parties" }).first()
  await recent.scrollIntoViewIfNeeded()
  await page.waitForTimeout(300)
  await recent.screenshot({ path: join(out, `lp-recent-${w}.png`) })
  if (w === 1440) {
    await page.locator(".pl-lp-stats").hover()
    const hits = page.locator(".ui-chart-svg.lp .ui-hit")
    console.log("hover zones:", await hits.count())
    await hits.nth(Math.max(0, (await hits.count()) - 1)).hover({ force: true })
    await page.waitForTimeout(400)
    await panel.screenshot({ path: join(out, "lp-panel-1440-hover.png") })
  }
  await ctx.close()
}
await browser.close()
