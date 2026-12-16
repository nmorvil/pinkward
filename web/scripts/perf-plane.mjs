// Performance budget of Explore on the 120,000-player mock plane (`?mock=1`), in a real Chromium.
// Measures: first paint after the data is ready, axis switch to a cached column, a filter change, and a hover lookup.
// Uses performance.mark/measure, prints the numbers and fails when a budget is exceeded.
// `cd web && npm run build && node scripts/perf-plane.mjs` (or `rrun` on the build machine).
import assert from "node:assert/strict"
import { createReadStream, existsSync, readFileSync, statSync } from "node:fs"
import { createServer } from "node:http"
import { extname, join, normalize } from "node:path"
import { chromium } from "playwright"

const dist = join(process.cwd(), "dist")
if (!existsSync(join(dist, "index.html"))) throw new Error("web/dist is missing: run `npm run build` first")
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
const TINY_PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
  "base64"
)
const active = (page) => page.locator(".app-main > .app-body:not(.parked)")

const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b)
  return s.length === 0 ? 0 : s[Math.floor(s.length / 2)]
}
const round = (n) => Math.round(n * 100) / 100

const openPage = async (browser) => {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: "en-US" })
  await ctx.route(
    "https://raw.communitydragon.org/**",
    (route) => route.fulfill({ status: 200, contentType: "image/png", body: TINY_PNG })
  )
  const page = await ctx.newPage()
  await page.goto(`${base}#/explore`, { waitUntil: "load" })
  await page.waitForSelector(".app-page.explore .ui-pointcloud canvas", { timeout: 20000 })
  await page.waitForFunction(
    () => {
      const host = document.querySelector(".ui-pointcloud")
      return host !== null && Number(host.dataset.dataDraws ?? "0") > 0
    },
    null,
    { timeout: 20000 }
  )
  return { ctx, page }
}

const firstPaint = async (browser) => {
  const runs = []
  for (let i = 0; i < 3; i++) {
    const { ctx, page } = await openPage(browser)
    const duration = await page.evaluate(() => {
      const entries = performance.getEntriesByName("explore-first-paint")
      return entries.length > 0 ? entries[entries.length - 1].duration : -1
    })
    const mode = await page.locator(".app-page.explore .ui-pointcloud").getAttribute("data-mode")
    runs.push({ duration, mode })
    await ctx.close()
  }
  return { ms: median(runs.map((r) => r.duration)), mode: runs[0]?.mode }
}

const armAction = (page) =>
  page.evaluate(() => {
    performance.clearMarks("action-start")
    performance.clearMarks("action-end")
    performance.clearMarks("pointcloud:data-applied")
    performance.clearMarks("pointcloud:data-draw")
    performance.clearMarks("explore:view-start")
    performance.clearMarks("explore:view-end")
    performance.clearMeasures("action")
    const onPress = () => {
      document.removeEventListener("click", onPress, true)
      performance.mark("action-start")
    }
    document.addEventListener("click", onPress, true)
    const host = document.querySelector(".ui-pointcloud")
    return Number(host.dataset.dataDraws)
  })

const finishAction = async (page, before) => {
  await page.waitForFunction(
    (before) => Number(document.querySelector(".ui-pointcloud")?.dataset.dataDraws ?? "0") > before,
    before,
    { timeout: 5000 }
  )
  return page.evaluate(() => {
    const host = document.querySelector(".ui-pointcloud")
    const start = performance.getEntriesByName("action-start").pop()
    const applied = performance.getEntriesByName("pointcloud:data-applied").pop()
    const drawn = performance.getEntriesByName("pointcloud:data-draw").pop()
    const update = Number(host.dataset.lastUpdateMs ?? "0")
    const draw = Number(host.dataset.lastDrawMs ?? "0")
    // CPU work from the press to the component update plus the renderer work; wall waits for the next frame too.
    const pre = start !== undefined && applied !== undefined ? applied.startTime - start.startTime : -1
    const wall = start !== undefined && drawn !== undefined ? drawn.startTime - start.startTime : -1
    return {
      wall,
      cpu: pre < 0 ? -1 : pre + update + draw,
      renderer: Number(host.dataset.lastRedrawMs ?? "0"),
      update,
      draw
    }
  })
}

const axisAndFilter = async (browser) => {
  const { ctx, page } = await openPage(browser)
  const pickAxis = async (label) => {
    await active(page).getByRole("button", { name: /X axis:/ }).click()
    await page.locator(".ui-menu:visible .ui-menu-item").filter({ hasText: label }).waitFor()
    const before = await armAction(page)
    await page.locator(".ui-menu:visible .ui-menu-item").filter({ hasText: label }).click()
    return finishAction(page, before)
  }
  // Warm the second column first (its column is fetched, and the chart is mounted again); then both are cached.
  await active(page).getByRole("button", { name: /X axis:/ }).click()
  await page.locator(".ui-menu:visible .ui-menu-item").filter({ hasText: "CS per minute at 10" }).click()
  await page.waitForFunction(
    () => {
      const host = document.querySelector(".ui-pointcloud")
      const button = document.querySelector(".explore-controls button[aria-label^=\"X axis:\"]")
      return host !== null && Number(host.dataset.dataDraws ?? "0") > 0 &&
        (button?.getAttribute("aria-label") ?? "").includes("CS per minute at 10")
    },
    null,
    { timeout: 10000 }
  )
  const axisRuns = []
  for (let i = 0; i < 6; i++) {
    const next = i % 2 === 0 ? "Gold diff at 15" : "CS per minute at 10"
    const r = await pickAxis(next)
    axisRuns.push(r)
  }
  const filterRuns = []
  for (let i = 0; i < 4; i++) {
    const next = i % 2 === 0 ? "Bot" : "All"
    const before = await armAction(page)
    await active(page).locator(".ui-seg-opt").filter({ hasText: new RegExp(`^${next}$`) }).click()
    filterRuns.push(await finishAction(page, before))
  }
  // Also measure the mask build and view code that surrounds the renderer: click -> dataDraws includes it.
  await ctx.close()
  return {
    axis: {
      wallMs: round(median(axisRuns.map((r) => r.wall))),
      cpuMs: round(median(axisRuns.map((r) => r.cpu))),
      rendererMs: round(median(axisRuns.map((r) => r.renderer))),
      updateMs: round(median(axisRuns.map((r) => r.update))),
      drawMs: round(median(axisRuns.map((r) => r.draw)))
    },
    filter: {
      wallMs: round(median(filterRuns.map((r) => r.wall))),
      cpuMs: round(median(filterRuns.map((r) => r.cpu))),
      rendererMs: round(median(filterRuns.map((r) => r.renderer))),
      updateMs: round(median(filterRuns.map((r) => r.update))),
      drawMs: round(median(filterRuns.map((r) => r.draw)))
    }
  }
}

const hover = async (browser) => {
  const snapshot = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8"))
  const known = snapshot.players.find((p) =>
    p.percentiles.gold_diff_15 !== undefined && p.percentiles.fight_damage_per_min !== undefined
  )
  const x = Math.round(known.percentiles.gold_diff_15 * 10)
  const y = Math.round(known.percentiles.fight_damage_per_min * 10)
  const { ctx, page } = await openPage(browser)
  await active(page).locator(".ui-pointcloud").waitFor()
  const runs = await page.evaluate(async ({ x, y }) => {
    const host = document.querySelector(".ui-pointcloud")
    const canvas = host.querySelector("canvas")
    const rect = host.getBoundingClientRect()
    const [left, top, w, h] = host.dataset.plot.split(",").map(Number)
    const clientX = rect.left + left + (x / 1000) * w
    const clientY = rect.top + top + (1 - y / 1000) * h
    const out = []
    for (let i = 0; i < 12; i++) {
      performance.clearMarks("hover-start")
      performance.clearMarks("hover-end")
      performance.clearMeasures("hover-lookup")
      performance.mark("hover-start")
      canvas.dispatchEvent(
        new PointerEvent("pointermove", { clientX, clientY, bubbles: true, pointerType: "mouse" })
      )
      performance.mark("hover-end")
      performance.measure("hover-lookup", "hover-start", "hover-end")
      const entry = performance.getEntriesByName("hover-lookup").pop()
      out.push({ ms: entry?.duration ?? -1, reported: Number(host.dataset.lastHoverMs ?? "0") })
    }
    return out
  }, { x, y })
  const tip = await active(page).locator(".ui-pointcloud-tip").innerText()
  await ctx.close()
  return {
    ms: round(median(runs.map((r) => r.reported > 0 ? r.reported : r.ms))),
    markMs: round(median(runs.map((r) => r.ms))),
    tip: tip.split("\n")[0]
  }
}

const browser = await chromium.launch()
try {
  const first = await firstPaint(browser)
  const interactions = await axisAndFilter(browser)
  const hov = await hover(browser)
  const report = {
    firstPaintMs: round(first.ms),
    renderer: first.mode,
    axisSwitch: interactions.axis,
    filterChange: interactions.filter,
    hoverLookup: hov,
    budgets: { firstPaint: 100, redraw: 16, hover: 1 }
  }
  console.log(JSON.stringify(report, null, 2))
  assert.ok(report.firstPaintMs >= 0 && report.firstPaintMs < 100, `first paint ${report.firstPaintMs} ms >= 100 ms`)
  assert.ok(report.axisSwitch.cpuMs < 16, `axis switch ${report.axisSwitch.cpuMs} ms >= 16 ms`)
  assert.ok(report.filterChange.cpuMs < 16, `filter change ${report.filterChange.cpuMs} ms >= 16 ms`)
  assert.ok(report.hoverLookup.markMs < 1, `hover lookup ${report.hoverLookup.markMs} ms >= 1 ms`)
} finally {
  await browser.close()
  await new Promise((resolve) => server.close(resolve))
}
