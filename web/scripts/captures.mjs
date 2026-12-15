// Screenshots of the showcase (/kit) and table performance measures. The showcase is only in development builds:
// `npm run captures` builds one in `dist-kit/` first.
// Run: `cd web && npm run build && node scripts/captures.mjs`.
// Produces captures/kit-1440.png, kit-1920.png (full page, ×2), kit-table-scroll.png, detail shots,
// and captures/perf.json.
import { createReadStream, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs"
import { createServer } from "node:http"
import { extname, join, normalize } from "node:path"
import { chromium } from "playwright"

const dist = join(process.cwd(), "dist-kit")
const out = join(process.cwd(), "captures")
mkdirSync(out, { recursive: true })
const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".woff2": "font/woff2",
  ".woff": "font/woff",
  ".svg": "image/svg+xml"
}

const server = createServer((req, res) => {
  const path = normalize(decodeURIComponent((req.url ?? "/").split("?")[0])).replace(/^(\.\.[/\\])+/, "")
  let file = join(dist, path)
  if (!existsSync(file) || statSync(file).isDirectory()) file = join(dist, "index.html")
  res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" })
  createReadStream(file).pipe(res)
})
await new Promise((r) => server.listen(4180, "127.0.0.1", r))
const url = "http://127.0.0.1:4180/#/kit"

const browser = await chromium.launch()
const only = process.argv.slice(2)
const want = (k) => only.length === 0 || only.includes(k)

const open = async (width, height, scale = 2, touch = false, target = url, wait = ".ui-dt-row") => {
  const ctx = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: scale,
    locale: "en-US",
    ...(touch ? { isMobile: true, hasTouch: true } : {})
  })
  const page = await ctx.newPage()
  page.on("pageerror", (e) => console.log("pageerror:", e.message))
  page.on("console", (m) => {
    if (m.type() === "error") console.log("console error:", m.text().slice(0, 200))
  })
  await page.addInitScript(() => {
    window.__t0 = performance.now()
    const mo = new MutationObserver(() => {
      if (window.__firstRow === undefined && document.querySelector(".ui-dt-row")) {
        window.__firstRow = performance.now()
        mo.disconnect()
      }
    })
    document.addEventListener("DOMContentLoaded", () => mo.observe(document.body, { childList: true, subtree: true }))
  })
  await page.goto(target, { waitUntil: "load" })
  await page.waitForSelector(wait, { timeout: 20000 })
  await page.evaluate(() => document.fonts.ready)
  await page.waitForTimeout(800)
  return { ctx, page }
}

if (want("full")) {
  for (const [w, h] of [[1440, 900], [1920, 1080]]) {
    const { ctx, page } = await open(w, h)
    const height = await page.evaluate(() => document.documentElement.scrollHeight)
    console.log(`page ${w}: ${height} px tall`)
    await page.screenshot({ path: join(out, `kit-${w}.png`), fullPage: true })
    await ctx.close()
  }
}

if (want("charts")) {
  for (const [w, h, touch] of [[1440, 900, false], [390, 844, true]]) {
    const { ctx, page } = await open(w, h, 2, touch)
    for (const id of ["radar", "essaim", "pizza", "barres", "cartes", "nuage", "carte", "chaleur", "cartes2"]) {
      await page.locator(`#${id}`).scrollIntoViewIfNeeded()
      await page.waitForTimeout(500)
      await page.locator(`#${id}`).screenshot({ path: join(out, `kit-${w}-graph-${id}.png`) })
    }
    if (w === 1440) {
      // Hovers.
      await page.locator("#essaim").scrollIntoViewIfNeeded()
      const dots = page.locator("#essaim .ui-dot.hi").first()
      await dots.hover({ force: true })
      await page.waitForTimeout(300)
      await page.locator("#essaim").screenshot({ path: join(out, "kit-1440-graph-essaim-survol.png") })
      await page.locator("#pizza").scrollIntoViewIfNeeded()
      await page.locator("#pizza g:has(.ui-hit)").nth(1).hover({ force: true })
      await page.waitForTimeout(300)
      await page.locator("#pizza").screenshot({ path: join(out, "kit-1440-graph-pizza-survol.png") })
      // CORS for the CommunityDragon icons.
      console.log(
        "CORS CDragon :",
        await page.evaluate(async () => {
          try {
            const r = await fetch(
              "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/champion-icons/103.png",
              { mode: "cors" }
            )
            return `${r.status}, ACAO=${r.headers.get("access-control-allow-origin")}`
          } catch (e) {
            return `failed : ${e}`
          }
        })
      )
      // Real PNG exports, through the button.
      await page.locator("#cartes").scrollIntoViewIfNeeded()
      for (
        const [name, file] of [
          ["exp-square", "pinkward-carre-1080.png"],
          ["exp-portrait", "pinkward-portrait-1080x1350.png"],
          ["exp-swarm", "pinkward-essaim-1080.png"],
          ["exp-bars", "pinkward-barres-1080.png"]
        ]
      ) {
        const idx = ["exp-square", "exp-portrait", "exp-swarm", "exp-bars"].indexOf(name)
        const [dl] = await Promise.all([
          page.waitForEvent("download", { timeout: 20000 }),
          page.locator("#cartes .ui-export button").nth(idx).click()
        ])
        await dl.saveAs(join(out, `export-${file}`))
        await page.waitForTimeout(300)
        console.log(file, await page.locator("#cartes .ui-export-note").nth(idx).textContent())
      }
    }
    if (w === 1440) {
      await page.locator("#cartes2").scrollIntoViewIfNeeded()
      for (const [idx, file] of [[0, "pinkward-scatter-1080.png"], [1, "pinkward-map-1080.png"]]) {
        const [dl] = await Promise.all([
          page.waitForEvent("download", { timeout: 20000 }),
          page.locator("#cartes2 .ui-export button").nth(idx).click()
        ])
        await dl.saveAs(join(out, `export-${file}`))
        await page.waitForTimeout(300)
        console.log(file, await page.locator("#cartes2 .ui-export-note").nth(idx).textContent())
      }
      await page.locator("#nuage").scrollIntoViewIfNeeded()
      await page.locator("#nuage .ui-dot.hi").first().hover({ force: true })
      await page.waitForTimeout(300)
      await page.locator("#nuage").screenshot({ path: join(out, "kit-1440-graph-nuage-survol.png") })
    }
    if (w === 390) {
      // Touch: a touched mark opens the tooltip, touching elsewhere closes it.
      await page.locator("#essaim").scrollIntoViewIfNeeded()
      await page.locator("#essaim .ui-dot.hi").first().tap({ force: true })
      await page.waitForTimeout(300)
      console.log("tooltip on touch:", await page.locator("#essaim .ui-chart-tip").count())
      await page.locator("#essaim").first().screenshot({ path: join(out, "kit-390-graph-essaim-toucher.png") })
      await page.locator("#pizza .ui-shape.tone-4").first().tap({ force: true })
      await page.waitForTimeout(300)
      console.log("pizza on touch:", await page.locator("#pizza .ui-chart-tip").count())
      await page.locator("#pizza").screenshot({ path: join(out, "kit-390-graph-pizza-toucher.png") })
    }
    await ctx.close()
  }
}

if (want("mobile")) {
  for (const [w, h] of [[390, 844], [820, 1180]]) {
    const { ctx, page } = await open(w, h, 2, true)
    const overflow = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: innerWidth
    }))
    console.log(
      `mobile ${w}:`,
      JSON.stringify(overflow),
      "pointer coarse:",
      await page.evaluate(() => matchMedia("(pointer: coarse)").matches)
    )
    await page.screenshot({ path: join(out, `kit-${w}.png`), fullPage: true })
    await page.locator("#exemple").scrollIntoViewIfNeeded()
    await page.locator("#exemple").screenshot({ path: join(out, `kit-${w}-exemple.png`) })
    await page.locator("#tableau").screenshot({ path: join(out, `kit-${w}-tableau.png`) })
    await page.getByRole("button", { name: "Open menu" }).tap()
    await page.waitForTimeout(400)
    await page.screenshot({ path: join(out, `kit-${w}-tiroir.png`) })
    await page.getByRole("button", { name: "Close menu" }).tap()
    await page.waitForTimeout(300)
    await page.getByRole("button", { name: "Search" }).first().scrollIntoViewIfNeeded()
    await page.evaluate(() => scrollTo(0, 0))
    await page.getByRole("button", { name: "Search" }).first().tap()
    await page.waitForTimeout(400)
    await page.keyboard.type("lun")
    await page.waitForTimeout(300)
    await page.screenshot({ path: join(out, `kit-${w}-palette.png`) })
    await page.keyboard.press("Escape")
    await page.waitForTimeout(300)
    await page.getByRole("button", { name: "Open a window" }).scrollIntoViewIfNeeded()
    await page.getByRole("button", { name: "Open a window" }).tap()
    await page.waitForTimeout(400)
    await page.screenshot({ path: join(out, `kit-${w}-dialog.png`) })
    await page.keyboard.press("Escape")
    await page.waitForTimeout(300)
    await page.locator("#boutons").scrollIntoViewIfNeeded()
    await page.getByRole("button", { name: "Follow player" }).first().tap()
    await page.waitForTimeout(700)
    await page.screenshot({ path: join(out, `kit-${w}-tooltip.png`) })
    await page.locator("#radar").scrollIntoViewIfNeeded()
    await page.locator("#radar").screenshot({ path: join(out, `kit-${w}-radar.png`) })
    await ctx.close()
  }
}

if (want("detail")) {
  const { ctx, page } = await open(1440, 900)
  const shot = async (sel, name, pad = 0) => {
    const el = page.locator(sel).first()
    await el.scrollIntoViewIfNeeded()
    await el.screenshot({ path: join(out, `${name}.png`) })
  }
  for (
    const id of [
      "base",
      "radar",
      "boutons",
      "champs",
      "filtres",
      "percentiles",
      "lol",
      "chiffres",
      "navigation",
      "overlays",
      "etats",
      "exemple"
    ]
  ) await shot(`#${id}`, `kit-section-${id}`)
  // The scrolled table: halfway down the list and to the right (the first column stays).
  await page.locator("#tableau").scrollIntoViewIfNeeded()
  await page.evaluate(() => {
    const sc = document.querySelector(".kit-table .ui-dt-scroll")
    sc.scrollTop = 32 * 900
    sc.scrollLeft = 520
  })
  await page.waitForTimeout(500)
  await page.locator("#tableau").screenshot({ path: join(out, "kit-table-scroll.png") })
  // Keyboard: 60 times down then 25 times up, the active row must stay visible under the header.
  await page.evaluate(() => {
    document.querySelector(".kit-table .ui-dt-scroll").scrollTop = 0
  })
  await page.locator(".kit-table .ui-dt-scroll").focus()
  await page.keyboard.press("Home")
  for (let i = 0; i < 60; i++) await page.keyboard.press("ArrowDown")
  for (let i = 0; i < 25; i++) await page.keyboard.press("k")
  await page.waitForTimeout(400)
  console.log(
    "active row under the header:",
    await page.evaluate(() => {
      const sc = document.querySelector(".kit-table .ui-dt-scroll"),
        r = document.querySelector(".kit-table .ui-dt-row.active"),
        th = document.querySelector(".kit-table .ui-dt-heads th")
      return r
        ? {
          rowTop: Math.round(r.getBoundingClientRect().top),
          headBottom: Math.round(th.getBoundingClientRect().bottom),
          rowBottom: Math.round(r.getBoundingClientRect().bottom),
          scrollBottom: Math.round(sc.getBoundingClientRect().bottom)
        }
        : "none"
    })
  )
  await page.locator(".kit-table").screenshot({ path: join(out, "kit-table-keyboard.png") })
  // Open overlays.
  await page.keyboard.press("Control+k")
  await page.waitForTimeout(400)
  await page.keyboard.type("lun")
  await page.waitForTimeout(300)
  await page.screenshot({ path: join(out, "kit-palette.png") })
  await page.keyboard.press("Escape")
  await page.waitForTimeout(300)
  await page.getByRole("button", { name: "Open a window" }).scrollIntoViewIfNeeded()
  await page.getByRole("button", { name: "Open a window" }).click()
  await page.waitForTimeout(400)
  await page.screenshot({ path: join(out, "kit-dialog.png") })
  await page.keyboard.press("Escape")
  await page.waitForTimeout(300)
  await page.getByRole("button", { name: "Message: info" }).click()
  await page.getByRole("button", { name: "Message: error" }).click()
  await page.getByRole("button", { name: "Message: success" }).click()
  await page.getByRole("button", { name: /Role: Mid|Role/ }).first().scrollIntoViewIfNeeded()
  await page.waitForTimeout(300)
  await page.screenshot({ path: join(out, "kit-toasts.png") })
  await page.locator("#champs").scrollIntoViewIfNeeded()
  await page.getByRole("button", { name: /Role: Mid/ }).first().click()
  await page.waitForTimeout(400)
  await page.screenshot({ path: join(out, "kit-select-open.png") })
  await page.keyboard.press("Escape")
  await page.locator("#boutons").scrollIntoViewIfNeeded()
  await page.getByRole("button", { name: "Follow player" }).first().hover()
  await page.waitForTimeout(900)
  await page.screenshot({ path: join(out, "kit-tooltip.png") })
  await ctx.close()
}

if (want("perf")) {
  const { ctx, page } = await open(1440, 900, 1)
  const perf = {}
  perf.initialMs = await page.evaluate(() => Math.round(window.__firstRow - window.__t0))
  perf.navigation = await page.evaluate(() => {
    const n = performance.getEntriesByType("navigation")[0]
    return { domContentLoadedMs: Math.round(n.domContentLoadedEventEnd), loadMs: Math.round(n.loadEventEnd) }
  })
  await page.locator("#tableau").scrollIntoViewIfNeeded()
  perf.rowsInDom = await page.locator(".kit-table .ui-dt-row").count()
  perf.totalRows = 2000

  // Mounting the full table: Data -> Loading -> Data.
  perf.remountMs = await page.evaluate(async () => {
    const click = (label) =>
      [...document.querySelectorAll("#tableau .ui-seg-opt")].find((b) => b.textContent === label).click()
    const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    click("Loading")
    await frame()
    await frame()
    const t = performance.now()
    click("Data")
    while (!document.querySelector(".kit-table .ui-dt-row")) await frame()
    await frame()
    return Math.round(performance.now() - t)
  })

  // A sort: click on "Games", from the first click to the next frame (the memoized sort is measured on the second pass).
  perf.sortMs = await page.evaluate(async () => {
    const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    const res = {}
    for (const label of ["Games", "Win rate", "Player", "Games"]) {
      const th = [...document.querySelectorAll(".kit-table th")].find((t) => t.textContent.trim().startsWith(label))
      const before = th.getAttribute("aria-sort")
      const t = performance.now()
      th.querySelector("button").click()
      let guard = 0
      while (th.getAttribute("aria-sort") === before && guard++ < 300) await frame()
      await frame()
      res[`${label}${res[label] === undefined ? "" : " (2nd time, memoized)"}`] = Math.round(performance.now() - t)
    }
    return res
  })

  const scrollRun = (pxPerSec, seconds) =>
    page.evaluate(async ({ pxPerSec, seconds }) => {
      const sc = document.querySelector(".kit-table .ui-dt-scroll")
      sc.scrollTop = 0
      await new Promise((r) => setTimeout(r, 300))
      const frames = []
      let maxRows = 0
      let long = 0
      const po = new PerformanceObserver((l) => {
        long += l.getEntries().length
      })
      try {
        po.observe({ entryTypes: ["longtask"] })
      } catch {}
      await new Promise((resolve) => {
        const start = performance.now()
        let last = start
        const tick = (now) => {
          frames.push(now - last)
          last = now
          const t = (now - start) / 1000
          sc.scrollTop = pxPerSec * t
          maxRows = Math.max(maxRows, document.querySelectorAll(".kit-table .ui-dt-row").length)
          if (t < seconds) requestAnimationFrame(tick)
          else resolve()
        }
        requestAnimationFrame(tick)
      })
      po.disconnect()
      frames.shift()
      const sorted = [...frames].sort((a, b) => a - b)
      const avg = frames.reduce((a, b) => a + b, 0) / frames.length
      return {
        pxPerSec,
        rowsPerSec: Math.round(pxPerSec / 32),
        frames: frames.length,
        avgFrameMs: +avg.toFixed(1),
        p95FrameMs: +sorted[Math.floor(sorted.length * 0.95)].toFixed(1),
        maxFrameMs: +sorted[sorted.length - 1].toFixed(1),
        framesOver33ms: frames.filter((f) => f > 33.4).length,
        longTasks: long,
        maxRowsInDom: maxRows
      }
    }, { pxPerSec, seconds })
  const cdp = await ctx.newCDPSession(page)
  await cdp.send("Performance.enable")
  perf.scrollNormal = await scrollRun(3000, 4)
  perf.scrollFast = await scrollRun(8000, 4)
  const m0 = Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]))
  perf.scrollStress = await scrollRun(16000, 4)
  const m1 = Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]))
  perf.scrollBreakdownSeconds = Object.fromEntries(
    ["ScriptDuration", "LayoutDuration", "RecalcStyleDuration", "TaskDuration"].map((
      k
    ) => [k, +(m1[k] - m0[k]).toFixed(2)])
  )
  // Keyboard: 100 times "arrow down", the processing time of each key.
  await page.locator(".kit-table .ui-dt-scroll").focus()
  await page.evaluate(() => {
    document.querySelector(".kit-table .ui-dt-scroll").scrollTop = 0
  })
  await page.keyboard.press("Home")
  await page.waitForTimeout(300)
  perf.keyboard = await page.evaluate(async () => {
    const sc = document.querySelector(".kit-table .ui-dt-scroll")
    const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    const times = []
    for (let i = 0; i < 100; i++) {
      const t = performance.now()
      sc.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true }))
      await frame()
      times.push(performance.now() - t)
    }
    times.sort((a, b) => a - b)
    const active = [...document.querySelectorAll(".kit-table .ui-dt-row")].findIndex((r) =>
      r.classList.contains("active")
    )
    return {
      medianMs: +times[50].toFixed(1),
      p95Ms: +times[95].toFixed(1),
      maxMs: +times[99].toFixed(1),
      activeRowInDom: active >= 0
    }
  })
  console.log(JSON.stringify(perf, null, 2))
  writeFileSync(join(out, "perf.json"), JSON.stringify(perf, null, 2))
  await ctx.close()
}

if (want("screens")) {
  // The scouting, player and comparison screens, on the recorded data (src/mock/).
  const players = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8")).players
  const [a, b] = [players[0].puuid, players[1].puuid]
  const detail = JSON.parse(readFileSync(join(process.cwd(), `src/mock/player/${a}.json`), "utf8"))
  const topChampion = [...detail.champions].sort((x, y) => y.games - x.games)[0].champion_name
  const base = "http://127.0.0.1:4180/?mock=1#"
  for (const [w, h, touch] of [[1440, 900, false], [1920, 1080, false], [390, 844, true]]) {
    const shot = async (name, hash, wait, full, act) => {
      const { ctx, page } = await open(w, h, 2, touch, `${base}${hash}`, wait)
      if (act) await act(page)
      await page.waitForTimeout(600)
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)
      if (overflow > 0) console.log(`${name} ${w}: horizontal overflow ${overflow}px`)
      if (full) {
        // The page scrolls inside .app-body: give it the room of its content for the capture.
        const need = await page.evaluate(() => document.querySelector(".app-body").scrollHeight + 60)
        await page.setViewportSize({ width: w, height: Math.max(h, need) })
        await page.waitForTimeout(500)
      }
      await page.screenshot({ path: join(out, `screen-${name}-${w}.png`) })
      await ctx.close()
    }
    await shot("scouting", "/", ".ui-dt-row", false)
    await shot("scouting-combat", "/", ".ui-dt-row", false, async (page) => {
      await page.getByRole("radio", { name: "Combat" }).click()
      await page.waitForTimeout(400)
    })
    await shot("player", `/player/${a}`, ".pizza", true)
    await shot("player-combat", `/player/${a}`, ".pizza", true, async (page) => {
      await page.getByRole("radio", { name: "Combat" }).click()
      await page.waitForTimeout(500)
    })
    await shot("player-champion", `/player/${a}`, ".pizza", true, async (page) => {
      await page.getByRole("button", { name: /Champion/ }).first().click()
      await page.waitForTimeout(300)
      await page.locator(".ui-menu-item", { hasText: topChampion }).first().click()
      await page.waitForTimeout(800)
    })
    await shot("compare", `/compare/${a}/${b}`, ".ui-cmp", true)
    await shot("compare-all", `/compare/${a}/${b}`, ".ui-cmp", true, async (page) => {
      await page.getByRole("button", { name: "Show all metrics" }).click()
      await page.waitForTimeout(500)
    })
    if (w === 1440) {
      await shot("palette", `/player/${a}`, ".pizza", false, async (page) => {
        await page.getByRole("button", { name: "Compare" }).first().click()
        await page.waitForTimeout(500)
        await page.keyboard.type("ta")
      })
      await shot("export", `/player/${a}`, ".pizza", false, async (page) => {
        await page.getByRole("button", { name: "Export" }).first().click()
        await page.waitForTimeout(800)
      })
    }
  }
}

await browser.close()
server.close()
