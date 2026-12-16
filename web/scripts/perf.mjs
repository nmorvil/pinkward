// Interaction timings and screenshots of the built interface on the mock snapshot (`?mock=1`), in a real Chromium.
// `cd web && npm run build && node scripts/perf.mjs [label]`: writes captures/perf-<label>.json and the screenshots
// captures/<label>/<screen>-<width>.png, to compare two versions of the front end. Timings are medians, in ms.
import { createReadStream, existsSync, mkdirSync, statSync, writeFileSync } from "node:fs"
import { createServer } from "node:http"
import { extname, join, normalize } from "node:path"
import { chromium } from "playwright"

const label = process.argv[2] ?? "current"
const dist = join(process.cwd(), "dist")
const out = join(process.cwd(), "captures")
mkdirSync(join(out, label), { recursive: true })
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
const ACTIVE = ".app-main > .app-body:not(.parked)"
const ROWS = `${ACTIVE} .ui-dt-row`
const SHEET = `${ACTIVE} .pl:not(.pending) .ui-panel-title`

const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b)
  return s.length === 0 ? null : Math.round(s[Math.floor(s.length / 2)] * 10) / 10
}

// In the page: runs `act`, then waits for `selector` (and `count` of them), then for the next frame to be painted.
const timed = (page, act, selector, count = 1) =>
  page.evaluate(async ({ act, count, selector }) => {
    const frame = () => new Promise((r) => requestAnimationFrame(() => r()))
    const t0 = performance.now()
    // eslint-disable-next-line no-new-func
    new Function(act)()
    while (document.querySelectorAll(selector).length < count) {
      await new Promise((r) => setTimeout(r, 0))
      if (performance.now() - t0 > 10000) return -1
    }
    await frame()
    return performance.now() - t0
  }, { act, count, selector })

const open = async (browser, width, height, mobile = false) => {
  const ctx = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: mobile ? 2 : 1,
    locale: "en-US",
    ...(mobile ? { isMobile: true, hasTouch: true } : {})
  })
  await ctx.route(
    "https://raw.communitydragon.org/**",
    (r) => r.fulfill({ status: 200, contentType: "image/png", body: TINY_PNG })
  )
  await ctx.addInitScript(() => {
    new MutationObserver((_, obs) => {
      if (document.querySelector(".app-main > .app-body:not(.parked) .ui-dt-row") !== null) {
        window.__firstRows = performance.now()
        obs.disconnect()
      }
    }).observe(document, { subtree: true, childList: true })
  })
  return { ctx, page: await ctx.newPage() }
}

const measure = async (browser) => {
  const r = {
    firstTable: [],
    openSheet: [],
    backToTable: [],
    openCompare: [],
    paletteKey: [],
    scrollFrame: [],
    scrollMax: []
  }
  for (let run = 0; run < 5; run++) {
    const { ctx, page } = await open(browser, 1440, 900)
    await page.goto(`${base}#/`, { waitUntil: "load" })
    await page.waitForSelector(ROWS, { timeout: 20000 })
    r.firstTable.push(await page.evaluate(() => window.__firstRows))
    await page.waitForTimeout(500)
    for (let i = 0; i < 4; i++) {
      const name = page.locator(`${ROWS} .ui-player-name`).nth(i)
      await name.hover()
      await page.waitForTimeout(450)
      r.openSheet.push(
        await timed(
          page,
          `document.querySelectorAll(${JSON.stringify(`${ROWS} .ui-player-name`)})[${i}].click()`,
          SHEET
        )
      )
      await page.waitForTimeout(300)
      r.backToTable.push(await timed(page, "history.back()", `${ACTIVE} .app-page.scouting .ui-dt-row`))
      await page.waitForTimeout(300)
    }
    // Comparison: from a sheet, Compare, type a name, pick it.
    await page.locator(`${ROWS} .ui-player-name`).first().click()
    await page.waitForSelector(SHEET)
    await page.locator(ACTIVE).getByRole("button", { name: "Compare", exact: true }).click()
    await page.waitForSelector(".ui-cmd")
    await page.locator(".ui-cmd input").fill("Zany")
    await page.waitForSelector(".ui-cmd-row")
    r.openCompare.push(
      await timed(
        page,
        "[...document.querySelectorAll('.ui-cmd-row')].find((e) => e.textContent.includes('Zany Whisker#MOCK')).click()",
        `${ACTIVE} .app-page.compare #radar`
      )
    )
    // The palette: one keystroke is an input event and a painted frame.
    await page.keyboard.press("Escape")
    await page.keyboard.press("Control+k")
    await page.waitForSelector(".ui-cmd input")
    for (const text of ["Z", "Za", "Zan", "Zany", "Zan", "Za", "Z", "", "a", "ab"]) {
      r.paletteKey.push(
        await page.evaluate(async (text) => {
          const input = document.querySelector(".ui-cmd input")
          const t0 = performance.now()
          input.value = text
          input.dispatchEvent(new Event("input", { bubbles: true }))
          await new Promise((res) => requestAnimationFrame(() => requestAnimationFrame(res)))
          return performance.now() - t0
        }, text)
      )
    }
    await page.keyboard.press("Escape")
    // Scrolling the table: frame intervals while it scrolls by 60 px a frame.
    await page.goto(`${base}#/`, { waitUntil: "load" })
    await page.waitForSelector(ROWS)
    await page.waitForTimeout(400)
    const frames = await page.evaluate(async (sel) => {
      const row = document.querySelector(sel)
      let el = row
      while (el !== null && !(el.scrollHeight > el.clientHeight + 10 && getComputedStyle(el).overflowY !== "visible")) {
        el = el.parentElement
      }
      const scroller = el ?? document.scrollingElement
      const deltas = []
      let last = performance.now()
      for (let i = 0; i < 90; i++) {
        scroller.scrollTop += 60
        await new Promise((r) => requestAnimationFrame(() => r()))
        const now = performance.now()
        deltas.push(now - last)
        last = now
      }
      return deltas
    }, ROWS)
    r.scrollFrame.push(median(frames))
    r.scrollMax.push(Math.max(...frames))
    await ctx.close()
  }
  return Object.fromEntries(Object.entries(r).map(([k, v]) => [k, median(v)]))
}

const shoot = async (browser, width, height, mobile) => {
  const { ctx, page } = await open(browser, width, height, mobile)
  const snap = async (name) => {
    await page.waitForTimeout(600)
    await page.screenshot({ path: join(out, label, `${name}-${width}.png`) })
  }
  await page.goto(`${base}#/`, { waitUntil: "load" })
  await page.waitForSelector(ROWS)
  await snap("scouting")
  await page.goto(`${base}#/?role=MID&lp=500-&sort=games`, { waitUntil: "load" })
  await page.waitForSelector(ROWS)
  await snap("scouting-filtered")
  await page.locator(`${ROWS} .ui-player-name`).first().click()
  await page.waitForSelector(SHEET)
  await snap("player")
  await page.locator(ACTIVE).getByRole("button", { name: "Compare", exact: true }).click()
  await page.waitForSelector(".ui-cmd")
  await snap("palette")
  await page.locator(".ui-cmd input").fill("Zany")
  await page.locator(".ui-cmd-row").filter({ hasText: "Zany Whisker#MOCK" }).click()
  await page.waitForSelector(`${ACTIVE} .app-page.compare #radar`)
  await snap("compare")
  await page.goto(`${base}#/watch`, { waitUntil: "load" })
  await page.waitForSelector(`${ACTIVE} .app-page.watch`)
  await snap("watch")
  await ctx.close()
}

const browser = await chromium.launch()
try {
  const timings = await measure(browser)
  await shoot(browser, 1440, 900, false)
  await shoot(browser, 390, 844, true)
  writeFileSync(join(out, `perf-${label}.json`), JSON.stringify(timings, null, 2))
  console.log(JSON.stringify(timings))
} finally {
  await browser.close()
  server.close()
}
