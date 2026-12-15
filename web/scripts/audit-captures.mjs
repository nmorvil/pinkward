import { mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { chromium } from "playwright"

const base = process.env.AUDIT_BASE ?? "http://127.0.0.1:4179"
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const players = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8")).players
const [a, b, c] = players.map((p) => p.puuid)
const now = Date.now()
const seenOf = (p, delta) => ({
  at: now - 120000,
  games: Math.max(0, p.games - delta.games),
  tier: p.tier, rank: p.rank, lp: Math.max(0, (p.league_points ?? 0) - delta.lp),
  role: p.main_role, ratingName: "overall", rating: (p.ratings?.overall ?? 50) - delta.rating,
  percentiles: Object.fromEntries(Object.entries(p.percentiles).slice(0, 30).map(([k, v]) => [k, Math.max(0, Math.round((v + (k.length % 2 ? 0 : -6)) * 10) / 10)]))
})
const watchlist = JSON.stringify({
  pinkward: "watchlist", version: 1,
  players: players.slice(0, 4).map((p, i) => ({
    puuid: p.puuid, riot_id: p.riot_id, added: now - 200000,
    seen: seenOf(p, { games: 2 + i, lp: 34 + i * 11, rating: 2.4 }),
    last: {
      at: now - 100000, games: p.games, tier: p.tier, rank: p.rank, lp: p.league_points ?? 0,
      role: p.main_role, ratingName: "overall", rating: p.ratings?.overall ?? 50,
      percentiles: Object.fromEntries(Object.entries(p.percentiles).map(([k, v]) => [k, v]))
    }
  }))
})

const browser = await chromium.launch()
const report = {}
const widths = [[390, 844, true], [1920, 1080, false]]

const diagnostics = async (page) => page.evaluate(() => {
  const iw = innerWidth
  const overflowers = []
  for (const el of document.querySelectorAll("body *")) {
    const r = el.getBoundingClientRect()
    if (r.width === 0 || r.height === 0) continue
    const cs = getComputedStyle(el)
    if (cs.visibility === "hidden" || cs.display === "none") continue
    if (r.right > iw + 1 || r.left < -1) {
      let sc = el.parentElement, scrollable = false
      while (sc && sc !== document.body) {
        const s = getComputedStyle(sc)
        if (/(auto|scroll|hidden)/.test(s.overflowX) && sc.scrollWidth > sc.clientWidth + 1) { scrollable = true; break }
        if (s.position === "fixed") break
        sc = sc.parentElement
      }
      if (!scrollable) overflowers.push({ tag: el.tagName, cls: el.className?.baseVal ?? el.className, left: Math.round(r.left), right: Math.round(r.right), text: (el.textContent || "").trim().slice(0, 50) })
    }
  }
  const clipped = []
  for (const el of document.querySelectorAll("body *")) {
    const cs = getComputedStyle(el)
    if (cs.display === "none" || cs.visibility === "hidden") continue
    const r = el.getBoundingClientRect()
    if (r.width === 0 || r.height === 0) continue
    if ((cs.overflow === "hidden" || cs.overflowX === "hidden") && el.scrollWidth > el.clientWidth + 2 && el.children.length === 0) {
      clipped.push({ tag: el.tagName, cls: el.className?.baseVal ?? el.className, cw: el.clientWidth, sw: el.scrollWidth, text: (el.textContent || "").trim().slice(0, 60) })
    }
  }
  const coarse = matchMedia("(pointer: coarse)").matches
  const small = []
  if (coarse) {
    const sels = "button, a[href], input, select, [role=button], [role=radio], [role=option], [role=tab], [role=switch], [role=checkbox], [tabindex='0']"
    for (const el of document.querySelectorAll(sels)) {
      const r = el.getBoundingClientRect()
      const cs = getComputedStyle(el)
      if (cs.display === "none" || cs.visibility === "hidden" || r.width === 0 || r.height === 0) continue
      if (el.closest(".ui-dt-scroll") && !el.closest("thead") && !el.closest(".ui-dt-row")) continue
      if (r.width < 40 || r.height < 40) small.push({ tag: el.tagName, cls: el.className?.baseVal ?? el.className, w: Math.round(r.width), h: Math.round(r.height), text: (el.textContent || el.getAttribute("aria-label") || "").trim().slice(0, 40) })
    }
  }
  const docW = document.documentElement.scrollWidth
  const body = document.querySelector(".app-body:not(.parked)")
  return { docOverflow: docW - iw, overflowers: overflowers.slice(0, 25), clipped: clipped.slice(0, 25), small: small.slice(0, 80), coarse, pageH: document.documentElement.scrollHeight, bodyH: body?.scrollHeight ?? 0 }
})

const open = async (w, h, touch, hash, seedWatch = true) => {
  const ctx = await browser.newContext({
    viewport: { width: w, height: h },
    deviceScaleFactor: w < 600 ? 2 : 1,
    locale: "fr-FR",
    ...(touch ? { isMobile: true, hasTouch: true } : {})
  })
  if (seedWatch) await ctx.addInitScript((wl) => { localStorage.setItem("pinkward.watchlist", wl) }, watchlist)
  else await ctx.addInitScript(() => { localStorage.removeItem("pinkward.watchlist") })
  const page = await ctx.newPage()
  page.on("pageerror", (e) => console.log("pageerror:", e.message))
  page.on("console", (m) => { if (m.type() === "error") console.log("console error:", m.text().slice(0, 200)) })
  const url = `${base}/?mock=1&lang=fr#${hash}`
  await page.goto(url, { waitUntil: "load" })
  await page.waitForTimeout(1200)
  await page.evaluate(() => document.fonts.ready)
  return { ctx, page }
}

const shot = async (page, w, name, full = false) => {
  const key = `${name}-${w}`
  if (full) {
    const need = await page.evaluate(() => {
      const b = document.querySelector(".app-body:not(.parked)")
      return (b?.scrollHeight ?? 0) + 90
    })
    const vp = page.viewportSize()
    const old = vp.height
    await page.setViewportSize({ width: w, height: Math.max(old, need) })
    await page.waitForTimeout(500)
    await page.evaluate(() => { const b = document.querySelector(".app-body:not(.parked)"); if (b) b.scrollTop = 0 })
    await page.waitForTimeout(200)
    await page.screenshot({ path: join(out, `audit-${key}.png`) })
    await page.setViewportSize({ width: w, height: old })
  } else {
    await page.screenshot({ path: join(out, `audit-${key}.png`) })
  }
  report[key] = await diagnostics(page)
}

for (const [w, h, touch] of widths) {
  // Scouting default with filters open: add-filter menu
  {
    const { ctx, page } = await open(w, h, touch, "/")
    await page.waitForSelector(".ui-dt-row", { timeout: 20000 })
    await page.waitForTimeout(500)
    await shot(page, w, "scouting")
    const add = page.locator(".ui-filterbar .ui-select-trigger").first()
    await add.click()
    await page.waitForTimeout(400)
    await shot(page, w, "scouting-filter-menu")
    await page.keyboard.press("Escape")
    await page.waitForTimeout(300)
    // active filters with rank edit panel open
    await page.goto(`${base}/?mock=1&lang=fr#/?role=JUNGLE&tier=CHALLENGER&lp=500-&period=30`, { waitUntil: "load" })
    await page.waitForSelector(".ui-dt-row", { timeout: 20000 })
    await page.waitForTimeout(900)
    await shot(page, w, "scouting-filters")
    const edit = page.locator(".ui-chip-edit .ui-chip-body").first()
    if (await edit.count()) {
      await edit.click()
      await page.waitForTimeout(400)
      await shot(page, w, "scouting-filter-panel")
      await page.keyboard.press("Escape")
    }
    await ctx.close()
  }
  // Player full
  {
    const { ctx, page } = await open(w, h, touch, `/player/${a}`)
    await page.waitForSelector(".pizza", { timeout: 20000 })
    await page.waitForTimeout(1000)
    await shot(page, w, "player", true)
    await ctx.close()
  }
  // Compare full
  {
    const { ctx, page } = await open(w, h, touch, `/compare/${a}/${b}`)
    await page.waitForSelector(".ui-cmp", { timeout: 20000 })
    await page.waitForTimeout(1000)
    await shot(page, w, "compare", true)
    await ctx.close()
  }
  // Watch full
  {
    const { ctx, page } = await open(w, h, touch, "/watch")
    await page.waitForSelector(".ui-dt-row", { timeout: 20000 })
    await page.waitForTimeout(1000)
    await shot(page, w, "watch", true)
    await ctx.close()
  }
  // Palette
  {
    const { ctx, page } = await open(w, h, touch, `/player/${a}`)
    await page.waitForSelector(".pizza", { timeout: 20000 })
    await page.waitForTimeout(600)
    await page.keyboard.press("Control+k")
    await page.waitForTimeout(600)
    await page.keyboard.type("ve")
    await page.waitForTimeout(500)
    await shot(page, w, "palette")
    await ctx.close()
  }
}
await browser.close()
writeFileSync(join(out, "audit-report.json"), JSON.stringify(report, null, 2))
console.log("done", Object.keys(report).join(", "))
