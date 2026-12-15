// Screens on the real API: checks the behaviours, measures the calls seen from the browser, takes the captures.
// `cd web && node scripts/screens.mjs [http://127.0.0.1:18080]` (the server serves web/dist and /api).
import { mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { chromium } from "playwright"

const base = process.argv[2] ?? "http://127.0.0.1:18080"
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const api = async (path) => (await fetch(`${base}/api${path}`)).json()

const top = (await api("/players?period=30&sort=games&limit=3")).players
const [A, B] = top
const browser = await chromium.launch()
const report = { timings: [] }

const open = async (w, h, target) => {
  const ctx = await browser.newContext({
    viewport: { width: w, height: h },
    deviceScaleFactor: w < 500 ? 2 : 1,
    locale: "fr-FR",
    ...(w < 500 ? { isMobile: true, hasTouch: true } : {})
  })
  const page = await ctx.newPage()
  page.on("pageerror", (e) => console.log("pageerror:", e.message))
  page.on("console", (m) => m.type() === "error" && console.log("console error:", m.text().slice(0, 200)))
  const calls = []
  let pending = 0
  page.on("request", (r) => r.url().includes("/api/") && pending++)
  page.on("requestfailed", (r) => r.url().includes("/api/") && pending--)
  page.__idle = async () => {
    // Quiet: no API call in flight for 300 ms.
    for (let quiet = 0; quiet < 3;) {
      await page.waitForTimeout(100)
      quiet = pending === 0 ? quiet + 1 : 0
    }
  }
  page.on("requestfinished", async (r) => {
    if (!r.url().includes("/api/")) return
    pending--
    const t = r.timing()
    calls.push({ url: r.url().replace(base, ""), ms: Math.round(t.responseEnd) })
  })
  page.__calls = calls
  await page.goto(`${base}/${target}`, { waitUntil: "load" })
  return { ctx, page }
}

/** Runs `act`, waits for the screen to settle, and logs the time and the API calls it triggered. */
const timed = async (page, name, act, ready = () => true) => {
  page.__calls.length = 0
  const t0 = Date.now()
  await act()
  await page.waitForTimeout(100)
  await page.__idle()
  await ready()
  const ms = Date.now() - t0 - 300
  const calls = [...page.__calls]
  console.log(`${name}: ${ms} ms to settle; calls: ${calls.map((c) => `${c.url.slice(0, 90)} ${c.ms} ms`).join("; ")}`)
  report.timings.push({ name, settleMs: ms, calls })
}

const rows = (page) => page.locator(".ui-dt-row")
const names = (page) =>
  page.evaluate(() => [...document.querySelectorAll(".ui-dt-row .ui-player-name")].map((e) => e.textContent))
const foot = (page) => page.locator(".app-foot").textContent()

// ---- Scouting -------------------------------------------------------------------------------------
{
  const { ctx, page } = await open(1440, 900, "")
  await timed(
    page,
    "scouting: first load",
    async () => {},
    () => page.waitForSelector(".ui-dt-row", { timeout: 60000 })
  )
  console.log("rows:", await rows(page).count(), "|", await foot(page))
  await page.screenshot({ path: join(out, "real-scouting-1440.png") })

  await timed(page, "scouting: load more (x3)", async () => {
    for (let i = 0; i < 3; i++) {
      await page.getByRole("button", { name: "Charger la suite" }).click()
      await page.waitForTimeout(700)
    }
  })
  console.log("after 3 more:", await rows(page).count(), "|", await foot(page))

  for (const p of ["7", "14", "30"]) {
    await timed(
      page,
      `scouting: period ${p}`,
      () => page.getByRole("radio", { name: new RegExp(`^${p}\\sj$`) }).click()
    )
    console.log("  ", await foot(page), "| first:", (await names(page)).slice(0, 3).join(", "))
  }
  await timed(
    page,
    "scouting: sort by metric (CS per minute at 10)",
    () => page.getByRole("button", { name: "CS per minute at 10" }).click()
  )
  console.log(
    "  first:",
    (await names(page)).slice(0, 4).join(", "),
    "|",
    (await page.locator(".ui-dt-row").first().innerText()).replace(/\n/g, " ").slice(0, 160)
  )
  await timed(
    page,
    "scouting: sort again (reverse)",
    () => page.getByRole("button", { name: "CS per minute at 10" }).click()
  )
  console.log("  first:", (await names(page)).slice(0, 4).join(", "))
  await timed(page, "scouting: sort by games", () => page.getByRole("button", { name: "Parties", exact: true }).click())
  console.log("  first:", (await names(page)).slice(0, 4).join(", "))

  await timed(page, "scouting: role filter Mid", async () => {
    await page.getByRole("button", { name: "Ajouter un filtre" }).click()
    await page.getByText("Rôle : Mid", { exact: true }).click()
  })
  console.log(
    "  ",
    await foot(page),
    "| roles:",
    await page.evaluate(() =>
      [...new Set([...document.querySelectorAll(".ui-dt-row td:nth-child(2)")].map((e) => e.textContent.trim()))].join(
        ","
      )
    )
  )
  await timed(page, "scouting: tracked only", async () => {
    await page.getByRole("button", { name: "Ajouter un filtre" }).click()
    await page.getByText("Joueurs suivis seulement", { exact: true }).click()
  })
  console.log("  ", await foot(page))
  await page.screenshot({ path: join(out, "real-scouting-filtered-1440.png") })
  await page.getByRole("button", { name: "Effacer" }).first().click().catch(() => {})
  await timed(page, "scouting: search 'doggo'", () => page.getByPlaceholder("Chercher un joueur").fill("doggo"))
  console.log("  ", await foot(page), "|", (await names(page)).join(", "))
  await timed(
    page,
    "scouting: search accent-free 'zzzzqq' (no result)",
    () => page.getByPlaceholder("Chercher un joueur").fill("zzzzqq")
  )
  console.log("  ", await foot(page), "| rows:", await rows(page).count())
  await page.screenshot({ path: join(out, "real-scouting-empty-1440.png") })
  await ctx.close()
}

for (const [w, h] of [[1920, 1080], [390, 844]]) {
  const { ctx, page } = await open(w, h, "")
  await page.waitForSelector(".ui-dt-row", { timeout: 60000 })
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, `real-scouting-${w}.png`) })
  await page.getByRole("radio", { name: "Combat", exact: true }).click()
  await page.waitForTimeout(1500)
  await page.screenshot({ path: join(out, `real-scouting-combat-${w}.png`) })
  await ctx.close()
}

// ---- Player ---------------------------------------------------------------------------------------
const champ =
  (await api(`/players/${encodeURIComponent(A.puuid)}?period=30`)).champions.sort((a, b) => b.games - a.games)[0]
    .champion_name
console.log("player:", A.riot_id, "champion:", champ)
// A tall window: the page scrolls inside the shell, a full-page capture would stay at the window height.
for (const [w, h] of [[1440, 1700], [1920, 1700], [390, 2600]]) {
  const { ctx, page } = await open(w, h, `#/player/${encodeURIComponent(A.puuid)}`)
  const t0 = Date.now()
  await page.waitForSelector(".pl:not(.pending) .ui-panel-title", { timeout: 60000 })
  await page.waitForTimeout(1200)
  if (w === 1440) {
    console.log(
      `player: first load ${Date.now() - t0} ms; calls: ${
        page.__calls.map((c) => `${c.url.slice(0, 60)} ${c.ms}ms`).join("; ")
      }`
    )
  }
  await page.screenshot({ path: join(out, `real-player-${w}.png`), fullPage: true })
  // champion filter
  await timed(page, `player ${w}: champion ${champ}`, async () => {
    await page.getByRole("button", { name: /Champion :/ }).click()
    await page.locator(".ui-menu-item").filter({ hasText: champ }).first().click()
  })
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, `real-player-champion-${w}.png`), fullPage: true })
  // period 7 days, all champions
  await timed(page, `player ${w}: period 7 j`, async () => {
    await page.getByRole("radio", { name: /^7\sj$/ }).click()
  })
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, `real-player-champion-7d-${w}.png`), fullPage: true })
  await ctx.close()
}
{
  // 7 days, all champions
  const { ctx, page } = await open(1440, 1700, `#/player/${encodeURIComponent(A.puuid)}`)
  await page.waitForSelector(".pl:not(.pending) .ui-panel-title", { timeout: 60000 })
  await timed(page, "player 1440: period 7 j (no champion)", () => page.getByRole("radio", { name: /^7\sj$/ }).click())
  await page.waitForTimeout(800)
  await page.screenshot({ path: join(out, "real-player-7d-1440.png"), fullPage: true })
  await page.getByRole("radio", { name: /^14\sj$/ }).click()
  await page.waitForTimeout(1200)
  await ctx.close()
}

// ---- Compare --------------------------------------------------------------------------------------
for (const [w, h] of [[1440, 2600], [1920, 2300], [390, 4200]]) {
  const { ctx, page } = await open(w, h, `#/compare/${encodeURIComponent(A.puuid)}/${encodeURIComponent(B.puuid)}`)
  const t0 = Date.now()
  await page.waitForSelector(".app-head.compact", { timeout: 60000 })
  await page.waitForFunction(() => !document.querySelector(".ui-skeleton"), null, { timeout: 60000 })
  await page.waitForTimeout(1200)
  if (w === 1440) {
    console.log(
      `compare: first load ${Date.now() - t0} ms; calls: ${
        page.__calls.map((c) => `${c.url.slice(0, 60)} ${c.ms}ms`).join("; ")
      }`
    )
  }
  await page.screenshot({ path: join(out, `real-compare-${w}.png`), fullPage: true })
  await ctx.close()
}

writeFileSync(join(out, "real-timings.json"), JSON.stringify(report, null, 1))
await browser.close()
