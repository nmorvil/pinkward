import { mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { chromium } from "playwright"
const base = process.env.AUDIT_BASE ?? "http://127.0.0.1:4179"
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const players = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8")).players
const [a, b] = players.map((p) => p.puuid)
const browser = await chromium.launch()
const report = {}
const diag = (page) => page.evaluate(() => {
  const iw = innerWidth
  const visible = (el) => {
    if (el.closest(".parked, [hidden], [aria-hidden='true']")) return false
    const cs = getComputedStyle(el)
    if (cs.display === "none" || cs.visibility === "hidden") return false
    let e = el
    while (e) { const s = getComputedStyle(e); if (s.opacity === "0") return false; e = e.parentElement }
    return true
  }
  const overflowers = []
  for (const el of document.querySelectorAll(".app-body:not(.parked) *")) {
    if (!visible(el)) continue
    const r = el.getBoundingClientRect()
    if (r.width === 0 || r.height === 0) continue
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
  for (const el of document.querySelectorAll(".app-body:not(.parked) *")) {
    if (!visible(el)) continue
    const cs = getComputedStyle(el)
    const r = el.getBoundingClientRect()
    if (r.width === 0 || r.height === 0) continue
    if ((cs.overflow === "hidden" || cs.overflowX === "hidden") && el.scrollWidth > el.clientWidth + 2 && el.children.length === 0 && !el.closest(".sr-only")) {
      clipped.push({ tag: el.tagName, cls: el.className?.baseVal ?? el.className, cw: el.clientWidth, sw: el.scrollWidth, text: (el.textContent || "").trim().slice(0, 60) })
    }
  }
  const coarse = matchMedia("(pointer: coarse)").matches
  const small = []
  if (coarse) {
    const sels = "button, a[href], input, select, [role=button], [role=radio], [role=option], [role=tab], [role=switch], [role=checkbox], [tabindex='0']"
    for (const el of document.querySelectorAll(sels)) {
      if (!visible(el)) continue
      if (el.closest(".ui-dt-scroll") && !el.closest("thead") && !el.closest(".ui-dt-row")) continue
      if (el.matches(".ui-search-input")) continue
      const r = el.getBoundingClientRect()
      if (r.width === 0 || r.height === 0) continue
      if (r.width < 40 || r.height < 40) small.push({ tag: el.tagName, cls: el.className?.baseVal ?? el.className, w: +r.width.toFixed(1), h: +r.height.toFixed(1), text: (el.textContent || el.getAttribute("aria-label") || "").trim().slice(0, 40) })
    }
  }
  const uniq = (arr) => { const m = new Map(); for (const x of arr) { const k = `${x.tag}.${x.cls}.${x.w}x${x.h}`; if (!m.has(k)) m.set(k, x) } return [...m.values()] }
  return { docOverflow: document.documentElement.scrollWidth - iw, overflowers: overflowers.slice(0, 20), clipped: clipped.slice(0, 20), small: uniq(small) }
})
const open = async (w, h, touch, hash, watch = true) => {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 2, locale: "fr-FR", ...(touch ? { isMobile: true, hasTouch: true } : {}) })
  if (watch) {
    const now = Date.now()
    const wl = JSON.stringify({ pinkward: "watchlist", version: 1, players: players.slice(0, 4).map((p, i) => ({ puuid: p.puuid, riot_id: p.riot_id, added: now - 200000, seen: { at: now - 120000, games: p.games - 2, tier: p.tier, rank: p.rank, lp: (p.league_points ?? 0) - 30, role: p.main_role, ratingName: "overall", rating: 50, percentiles: p.percentiles }, last: { at: now - 100000, games: p.games, tier: p.tier, rank: p.rank, lp: p.league_points ?? 0, role: p.main_role, ratingName: "overall", rating: p.ratings?.overall ?? 50, percentiles: p.percentiles } })) })
    await ctx.addInitScript((x) => localStorage.setItem("pinkward.watchlist", x), wl)
  }
  const page = await ctx.newPage()
  await page.goto(`${base}/?mock=1&lang=fr#${hash}`, { waitUntil: "load" })
  await page.waitForTimeout(1400)
  return { ctx, page }
}
const scrollShots = async (page, w, name, step = 720) => {
  const total = await page.evaluate(() => document.querySelector(".app-body:not(.parked)")?.scrollHeight ?? 0)
  const maxScroll = await page.evaluate(() => { const b = document.querySelector(".app-body:not(.parked)"); return b ? b.scrollHeight - b.clientHeight : 0 })
  let i = 0
  for (let y = 0; y <= Math.max(0, maxScroll); y += step) {
    await page.evaluate((y) => { const b = document.querySelector(".app-body:not(.parked)"); if (b) b.scrollTop = y }, y)
    await page.waitForTimeout(250)
    await page.screenshot({ path: join(out, `audit-${name}-${w}-s${i++}.png`) })
  }
  report[`${name}-${w}`] = await diag(page)
}
for (const [w, h, touch] of [[390, 844, true], [1920, 1080, false]]) {
  {
    const { ctx, page } = await open(w, h, touch, "/")
    await page.waitForSelector(".ui-dt-row", { timeout: 20000 })
    report[`scouting-${w}`] = await diag(page)
    await ctx.close()
  }
  {
    const { ctx, page } = await open(w, h, touch, `/player/${a}`)
    await page.waitForSelector(".pizza", { timeout: 20000 })
    await page.waitForTimeout(800)
    if (w === 390) await scrollShots(page, w, "player", 760)
    else report[`player-${w}`] = await diag(page)
    await ctx.close()
  }
  {
    const { ctx, page } = await open(w, h, touch, `/compare/${a}/${b}`)
    await page.waitForSelector(".ui-cmp", { timeout: 20000 })
    await page.waitForTimeout(800)
    if (w === 390) await scrollShots(page, w, "compare", 760)
    else report[`compare-${w}`] = await diag(page)
    await ctx.close()
  }
  {
    const { ctx, page } = await open(w, h, touch, "/watch")
    await page.waitForSelector(".ui-dt-row", { timeout: 20000 })
    await page.waitForTimeout(800)
    if (w === 390) await scrollShots(page, w, "watch", 760)
    report[`watch-${w}`] = await diag(page)
    await ctx.close()
  }
  {
    const { ctx, page } = await open(w, h, touch, `/player/${a}`)
    await page.waitForSelector(".pizza", { timeout: 20000 })
    await page.waitForTimeout(600)
    await page.keyboard.press("Control+k")
    await page.waitForTimeout(700)
    await page.keyboard.type("ve")
    await page.waitForTimeout(500)
    await page.screenshot({ path: join(out, `audit-palette-${w}.png`) })
    report[`palette-${w}`] = await diag(page)
    await ctx.close()
  }
}
await browser.close()
writeFileSync(join(out, "audit-diag.json"), JSON.stringify(report, null, 2))
for (const [k, v] of Object.entries(report)) console.log(k, "overflow", v.docOverflow, "overflowers", v.overflowers.length, "clipped", v.clipped.length, "small", v.small.length)
