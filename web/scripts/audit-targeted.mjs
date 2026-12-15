import { mkdirSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { chromium } from "playwright"
const base = "http://127.0.0.1:4179"
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const players = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8")).players
const [a, b] = players.map((p) => p.puuid)
const browser = await chromium.launch()
const open = async (w, h, touch, hash) => {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 2, locale: "fr-FR", ...(touch ? { isMobile: true, hasTouch: true } : {}) })
  const now = Date.now()
  const wl = JSON.stringify({ pinkward: "watchlist", version: 1, players: players.slice(0, 4).map((p, i) => ({ puuid: p.puuid, riot_id: p.riot_id, added: now - 200000, seen: { at: now - 120000, games: p.games - 2, tier: p.tier, rank: p.rank, lp: (p.league_points ?? 0) - 30, role: p.main_role, ratingName: "overall", rating: 50, percentiles: p.percentiles }, last: { at: now - 100000, games: p.games, tier: p.tier, rank: p.rank, lp: p.league_points ?? 0, role: p.main_role, ratingName: "overall", rating: p.ratings?.overall ?? 50, percentiles: p.percentiles } })) })
  await ctx.addInitScript((x) => localStorage.setItem("pinkward.watchlist", x), wl)
  const page = await ctx.newPage()
  await page.goto(`${base}/?mock=1&lang=fr#${hash}`, { waitUntil: "load" })
  await page.waitForTimeout(1500)
  return { ctx, page }
}
{
  const { ctx, page } = await open(390, 844, true, `/player/${a}`)
  await page.waitForSelector(".pizza", { timeout: 20000 })
  const panels = page.locator(".pl .ui-panel")
  const n = await panels.count()
  for (let i = 0; i < n; i++) {
    await panels.nth(i).scrollIntoViewIfNeeded()
    await page.waitForTimeout(200)
    await panels.nth(i).screenshot({ path: join(out, `audit-player-panel-${i}-390.png`) })
  }
  console.log("panels", n)
  await ctx.close()
}
{
  const { ctx, page } = await open(1920, 1080, false, `/compare/${a}/${b}`)
  await page.waitForSelector(".ui-cmp", { timeout: 20000 })
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, "audit-compare-1920-top.png") })
  await ctx.close()
}
{
  const { ctx, page } = await open(390, 844, true, "/")
  await page.waitForSelector(".ui-dt-row", { timeout: 20000 })
  await page.waitForTimeout(600)
  await page.screenshot({ path: join(out, "audit-scouting-390-b.png") })
  await ctx.close()
}
await browser.close()
