// End-to-end tests of the built interface on the mock snapshot (`?mock=1`), in a real Chromium.
// Serves `web/dist`, walks the main journeys at 1440 and 390 px, and fails on any console error or horizontal overflow.
// `cd web && npm run e2e` .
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
  ".woff": "font/woff",
  ".svg": "image/svg+xml",
  ".webp": "image/webp",
  ".png": "image/png",
  ".json": "application/json",
  ".ico": "image/x-icon"
}
const server = createServer((req, res) => {
  const path = normalize(decodeURIComponent((req.url ?? "/").split("?")[0])).replace(/^(\.\.[/\\])+/, "")
  let file = join(dist, path)
  if (!existsSync(file) || statSync(file).isDirectory()) file = join(dist, "index.html")
  res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" })
  createReadStream(file).pipe(res)
})
const port = await new Promise((resolve, reject) => {
  server.once("error", reject)
  server.listen(0, "127.0.0.1", () => resolve(server.address().port))
})
const base = `http://127.0.0.1:${port}/?mock=1&lang=en`
// A transparent pixel for the CommunityDragon champion icons: the suite must not depend on the network.
const TINY_PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
  "base64"
)

const active = (page) => page.locator(".app-main > .app-body:not(.parked)")
const hashOf = (page) => new URL(page.url()).hash

const until = async (page, probe, message, timeout = 15000) => {
  const deadline = Date.now() + timeout
  let last
  while (Date.now() < deadline) {
    try {
      last = await probe()
      if (last) return last
    } catch (error) {
      last = error.message
    }
    await page.waitForTimeout(80)
  }
  throw new Error(`Timed out: ${message} (last: ${String(last)})`)
}

// The router writes the address of a table being edited at most every 200 ms (browsers limit history writes).
const addressMatches = (page, pattern) =>
  until(page, async () => pattern.test(hashOf(page)), `address matches ${pattern}`, 2000)

const counts = async (page) => {
  const text = await active(page).locator(".app-foot").textContent({ timeout: 500 })
  const m = text?.match(/([\d,]+)\s+of\s+([\d,]+)\s+players/)
  return m === null || m === undefined
    ? null
    : { shown: Number(m[1].replaceAll(",", "")), total: Number(m[2].replaceAll(",", "")) }
}

const checkNoOverflow = async (page, label) => {
  const overflow = await page.evaluate(() => ({
    document: document.documentElement.scrollWidth - innerWidth,
    body: document.body.scrollWidth - innerWidth
  }))
  assert.ok(
    overflow.document <= 0 && overflow.body <= 0,
    `${label}: horizontal overflow ${JSON.stringify(overflow)}`
  )
}

const openContext = async (browser, viewport, mobile = false) => {
  const ctx = await browser.newContext({
    viewport,
    deviceScaleFactor: mobile ? 2 : 1,
    locale: "en-US",
    ...(mobile ? { isMobile: true, hasTouch: true } : {})
  })
  await ctx.route(
    "https://raw.communitydragon.org/**",
    (route) => route.fulfill({ status: 200, contentType: "image/png", body: TINY_PNG })
  )
  const page = await ctx.newPage()
  const errors = []
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`))
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(`console: ${m.text().slice(0, 300)}`)
  })
  return { ctx, page, errors }
}

const waitScouting = (page) => page.waitForSelector(".app-main > .app-body:not(.parked) .ui-dt-row", { timeout: 20000 })

// The mock/demo notice stays visible, on one short line, with the source link.
const checkDemoNotice = async (page, label) => {
  const notice = page.locator(".app-demo")
  await notice.waitFor({ state: "visible", timeout: 5000 })
  const text = (await notice.innerText()).trim()
  assert.ok(text.includes("sample data") && text.includes("anonymized"), `${label}: demo notice text: ${text}`)
  assert.equal(
    await notice.locator("a").getAttribute("href"),
    "https://github.com/nmorvil/pinkward",
    `${label}: demo notice source link`
  )
  const box = await notice.boundingBox()
  assert.ok(box !== null && box.height <= 32, `${label}: demo notice stays one line: ${JSON.stringify(box)}`)
}

const waitPlayer = (page) =>
  page.waitForSelector(".app-main > .app-body:not(.parked) .pl:not(.pending) .ui-panel-title", {
    timeout: 20000
  })

const waitExplore = async (page) => {
  await page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.explore .ui-pointcloud canvas", {
    timeout: 20000
  })
  await until(
    page,
    async () => {
      const draws = await active(page).locator(".ui-pointcloud").getAttribute("data-draws")
      return draws !== null && Number(draws) > 0
    },
    "explore canvas drawn"
  )
}

const waitMetric = (page) =>
  page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.metric .ui-chart-svg.histogram", {
    timeout: 20000
  })

const snapshot = JSON.parse(readFileSync(join(process.cwd(), "src/mock/players.json"), "utf8"))
const KNOWN_PLAYER = snapshot.players.find((p) =>
  p.percentiles.gold_diff_15 !== undefined && p.percentiles.fight_damage_per_min !== undefined
)

/** The viewport position of a player's point in the Explore canvas (the default full 0..100 view). */
const pointPosition = async (page, xPct, yPct) => {
  const host = active(page).locator(".ui-pointcloud")
  const box = await host.boundingBox()
  const plot = (await host.getAttribute("data-plot")).split(",").map(Number)
  assert.equal(plot.length, 4, "explore plot box")
  const [left, top, w, h] = plot
  return {
    x: box.x + left + (xPct * 10 / 1000) * w,
    y: box.y + top + (1 - yPct * 10 / 1000) * h
  }
}

const waitWatchRow = (page) =>
  until(page, async () => (await active(page).locator(".ui-dt-row").count()) > 0, "watchlist rows")

const pickCompare = async (page) => {
  await active(page).getByRole("button", { name: "Compare", exact: true }).click()
  await page.waitForSelector(".ui-cmd", { timeout: 10000 })
  await page.locator(".ui-cmd input").fill("Zany")
  await page.locator(".ui-cmd-row").filter({ hasText: "Zany Whisker#MOCK" }).click()
  await until(page, async () => hashOf(page).startsWith("#/compare/"), "comparison route")
  await page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.compare .app-head.compact", {
    timeout: 20000
  })
  await until(
    page,
    async () => (await active(page).locator(".app-page.compare .app-head.compact").count()) === 2,
    "two compared players"
  )
  await until(page, async () => (await active(page).locator("#radar").count()) > 0, "comparison radar")
}

const runDesktop = async (browser) => {
  const { ctx, page, errors } = await openContext(browser, { width: 1440, height: 900 })
  try {
    await page.goto(`${base}#/`, { waitUntil: "load" })
    await waitScouting(page)
    await checkDemoNotice(page, "desktop")
    const initial = await until(page, () => counts(page), "scouting counts")
    assert.ok(initial.total > 0, "scouting should list players")
    assert.ok((await active(page).locator(".ui-dt-row").count()) > 0, "scouting should show rows")
    await checkNoOverflow(page, "scouting 1440")

    // Sorting is reachable from the keyboard: the header buttons are in the tab order and Enter sorts.
    const gamesHeader = active(page).locator(".ui-dt-heads th").filter({
      has: page.locator("button.ui-dt-sort", { hasText: "Games" })
    }).first()
    const gamesSort = gamesHeader.locator("button.ui-dt-sort")
    assert.equal(await gamesSort.getAttribute("tabindex"), null, "sort button is focusable")
    await gamesSort.focus()
    await page.keyboard.press("Enter")
    await until(
      page,
      async () => (await gamesHeader.getAttribute("aria-sort")) === "descending",
      "keyboard sort on Games"
    )
    await addressMatches(page, /sort=games(&|$)/)

    // Role filter.
    await active(page).getByRole("radio", { name: "Mid", exact: true }).click()
    const role = await until(
      page,
      async () => {
        const c = await counts(page)
        return c !== null && c.total < initial.total && c.total > 0 ? c : null
      },
      "role filter reduces the list"
    )
    await addressMatches(page, /role=MID(&|$)/)
    assert.ok(await active(page).locator(".ui-chip", { hasText: "Mid" }).count() > 0, "role chip")

    // Rank filter (the mock snapshot is all Challenger, so Diamond empties the list).
    await active(page).getByRole("button", { name: "Rank / LP", exact: true }).click()
    await page.locator(".ui-menu").getByText("Rank: Diamond", { exact: true }).click()
    const rank = await until(
      page,
      async () => {
        const c = await counts(page)
        return c !== null && c.total < role.total ? c : null
      },
      "rank filter reduces the list"
    )
    assert.equal(rank.total, 0)
    await addressMatches(page, /tier=DIAMOND/)
    assert.ok(await active(page).locator(".ui-chip", { hasText: "Diamond" }).count() > 0, "rank chip")
    await active(page).getByRole("button", { name: "Remove filter Rank" }).click()
    await until(page, async () => (await counts(page))?.total === role.total, "rank filter removed")

    // LP filter: add a preset, then raise its minimum to 4000 in the chip panel.
    await active(page).getByRole("button", { name: "Rank / LP", exact: true }).click()
    await page.locator(".ui-menu").getByText("LP: 500 and above", { exact: true }).click()
    await until(page, async () => hashOf(page).includes("lp=500-"), "LP filter in the address")
    await active(page).getByRole("button", { name: "Edit filter LP: 500 and above" }).click()
    const lpInput = page.locator("input[aria-label=\"Minimum LP\"]")
    await lpInput.waitFor({ state: "visible", timeout: 5000 })
    await lpInput.fill("4000")
    const lp = await until(
      page,
      async () => {
        const c = await counts(page)
        return c !== null && c.total < role.total && c.total > 0 ? c : null
      },
      "LP filter reduces the list"
    )
    await addressMatches(page, /lp=4000-/)
    assert.ok(await active(page).locator(".ui-chip", { hasText: "LP" }).count() > 0, "LP chip")
    await page.keyboard.press("Escape")

    // Reload: the same filters and list come back from the address.
    const addressBefore = page.url()
    const hashBefore = hashOf(page)
    await page.reload({ waitUntil: "load" })
    await waitScouting(page)
    await until(page, async () => (await counts(page))?.total === lp.total, "filters restored after reload")
    assert.equal(hashOf(page), hashBefore)
    assert.equal(page.url(), addressBefore)
    assert.ok(await active(page).locator(".ui-chip", { hasText: "Mid" }).count() > 0, "role chip after reload")
    assert.ok(await active(page).locator(".ui-chip", { hasText: "LP" }).count() > 0, "LP chip after reload")
    assert.ok(await active(page).locator(".ui-filterbar-clear").count() > 0, "Clear with active filters")

    // Open a player sheet and change the period.
    const playerName = (await active(page).locator(".ui-dt-row .ui-player-name").first().textContent()).trim()
    await active(page).locator(".ui-dt-row .ui-player-name").first().click()
    await until(page, async () => hashOf(page).startsWith("#/player/"), "player route")
    await waitPlayer(page)
    // A metric's name links to its page; the info button opens its card (full name and description); Escape closes it.
    await active(page).locator(".ui-mgrid .ui-mgrid-more").first().click()
    await until(page, async () => (await page.locator(".ui-mgrid-pop:popover-open").count()) === 1, "metric card open")
    await page.keyboard.press("Escape")
    await until(
      page,
      async () => (await page.locator(".ui-mgrid-pop:popover-open").count()) === 0,
      "metric card closed"
    )
    const player = active(page)
    assert.ok((await player.locator("h1").first().innerText()).includes(playerName), "player sheet name")
    await checkNoOverflow(page, "player 1440")
    await player.getByRole("radio", { name: "7 d", exact: true }).click()
    await until(
      page,
      async () =>
        (await player.getByRole("radio", { name: "7 d", exact: true }).getAttribute("aria-checked")) === "true",
      "player period updated"
    )
    await until(page, async () => (await player.locator(".pl:not(.pending)").count()) > 0, "player sheet settled")

    // Another role, then the main role again: the sheet must find the games of each (the API takes Riot's names).
    const roleGroup = player.getByRole("radiogroup", { name: "Role" })
    if ((await roleGroup.count()) === 1 && (await roleGroup.getByRole("radio").count()) > 1) {
      const radios = roleGroup.getByRole("radio")
      const main = (await radios.first().innerText()).trim()
      await radios.nth(1).click()
      await until(page, async () => (await radios.nth(1).getAttribute("aria-checked")) === "true", "other role picked")
      await roleGroup.getByRole("radio", { name: main, exact: true }).click()
      await until(
        page,
        async () => (await player.locator(".ui-mgrid-row:not(.ui-mgrid-head)").count()) > 0,
        "metrics back on the main role"
      )
    }

    // Watch the player, then see them on the Watchlist screen.
    await player.getByRole("button", { name: "Watch", exact: true }).click()
    await until(
      page,
      async () => (await player.locator("button.pl-watch").getAttribute("aria-pressed")) === "true",
      "player watched"
    )
    await until(
      page,
      () =>
        page.evaluate(() => {
          try {
            const raw = JSON.parse(localStorage.getItem("pinkward.watchlist") ?? "null")
            return raw?.pinkward === "watchlist" && Array.isArray(raw.players) && raw.players.length === 1
          } catch {
            return false
          }
        }),
      "watchlist stored"
    )
    await page.locator(".ui-sidebar a[href=\"#/watch\"]").click()
    await until(page, async () => hashOf(page) === "#/watch", "watchlist route")
    await page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.watch", { timeout: 10000 })
    await waitWatchRow(page)
    const watchText = await active(page).locator(".ui-dt-row").first().innerText()
    assert.ok(watchText.includes(playerName), `watchlist shows ${playerName}: ${watchText.slice(0, 120)}`)
    await checkNoOverflow(page, "watch 1440")

    // Open the comparison from the sheet.
    await active(page).locator(".ui-dt-row .ui-player-name").first().click()
    await until(page, async () => hashOf(page).startsWith("#/player/"), "player route from watchlist")
    await waitPlayer(page)
    await pickCompare(page)
    await until(page, async () => (await active(page).locator(".ui-skeleton").count()) === 0, "comparison loaded")
    await checkNoOverflow(page, "compare 1440")

    // Command palette: open with Ctrl+K, pick a screen, then close with Escape.
    await page.keyboard.press("Control+k")
    await page.waitForSelector(".ui-cmd", { timeout: 10000 })
    assert.equal(await page.locator(".ui-cmd input").getAttribute("placeholder"), "Player or screen")
    await page.keyboard.type("Scouting")
    await until(
      page,
      async () => (await page.locator(".ui-cmd-row").filter({ hasText: "Scouting" }).count()) > 0,
      "palette result"
    )
    await page.locator(".ui-cmd-row").filter({ hasText: "Scouting" }).click()
    await page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.scouting", { timeout: 10000 })
    await waitScouting(page)
    await page.keyboard.press("Control+k")
    await page.waitForSelector(".ui-cmd", { timeout: 10000 })
    await page.keyboard.press("Escape")
    await until(page, async () => (await page.locator(".ui-cmd").count()) === 0, "palette closed with Escape")

    // The browser's back goes to the previous screen, and an address naming a table restores it.
    await active(page).locator(".ui-dt-row .ui-player-name").first().click()
    await until(page, async () => hashOf(page).startsWith("#/player/"), "player route before back")
    await waitPlayer(page)
    await page.goBack()
    await until(page, async () => !hashOf(page).startsWith("#/player/"), "back from the sheet")
    await page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.scouting", { timeout: 10000 })
    await page.goto(`${base}#/?role=MID`, { waitUntil: "load" })
    await waitScouting(page)
    await until(page, async () => (await counts(page))?.total === role.total, "role filter from a link")

    // Back to the default period on the table: the list follows, and the address names the period (a bare `#/` is a
    // link back to the table as it was left).
    await page.goto(`${base}#/?period=30`, { waitUntil: "load" })
    await waitScouting(page)
    const month = await until(page, () => counts(page), "counts over 30 days")
    await active(page).getByRole("radio", { name: "7 d", exact: true }).click()
    await until(page, async () => hashOf(page).includes("period=7"), "7 days in the address")
    await active(page).getByRole("radio", { name: "30 d", exact: true }).click()
    await until(
      page,
      async () =>
        hashOf(page).includes("period=30") && (await counts(page))?.total === month.total &&
        (await active(page).getByRole("radio", { name: "30 d", exact: true }).getAttribute("aria-checked")) === "true",
      "back to 30 days"
    )

    // Explore: every player as a canvas point cloud, counter, hover tooltip at a known point, click opens the sheet,
    // role and axes in the address, one footer.
    await page.goto(`${base}#/explore`, { waitUntil: "load" })
    await waitExplore(page)
    assert.equal((await active(page).locator("h1").innerText()).trim(), "Explore")
    assert.equal(await active(page).locator(".ui-pointcloud canvas").count(), 1, "explore canvas")
    await until(
      page,
      async () => {
        // The top-right quadrant of the visible players, not every visible player.
        const n = Number((await active(page).locator(".explore-count").innerText()).replace(/[^0-9]/g, ""))
        return n > 1000 && n < 80000
      },
      "explore top-right counter"
    )
    const ranked = active(page).locator(".app-page.explore .ui-panel .ui-list tbody tr")
    await until(page, async () => (await ranked.count()) > 0, "explore top-right list")
    // The player watched on their sheet is rung on the cloud; "Watchlist only" leaves just that player.
    await until(
      page,
      async () => (await active(page).locator(".ui-pointcloud").getAttribute("data-highlighted")) === "1",
      "explore highlights the watched player"
    )
    const watchOnly = active(page).getByRole("button", { name: "Watchlist only", exact: true })
    await watchOnly.click()
    await until(
      page,
      async () =>
        (await watchOnly.getAttribute("aria-pressed")) === "true" &&
        (await active(page).locator(".app-page.explore").getAttribute("data-visible")) === "1" &&
        (await active(page).locator(".explore-count").innerText()).trim() === "1 player",
      "explore watchlist filter"
    )
    assert.equal(await ranked.count(), 1, "watchlist top-right list")
    await watchOnly.click()
    await until(
      page,
      async () =>
        (await watchOnly.getAttribute("aria-pressed")) === "false" &&
        Number(await active(page).locator(".app-page.explore").getAttribute("data-visible")) > 50000,
      "explore watchlist filter off"
    )
    await checkNoOverflow(page, "explore 1440")
    assert.equal(await page.locator(".app-legal:visible").count(), 1, "one footer on explore")
    const knownPos = await pointPosition(
      page,
      KNOWN_PLAYER.percentiles.gold_diff_15,
      KNOWN_PLAYER.percentiles.fight_damage_per_min
    )
    await page.mouse.move(knownPos.x, knownPos.y)
    await until(
      page,
      async () => {
        const tip = active(page).locator(".ui-pointcloud-tip")
        return (await tip.isVisible()) && (await tip.innerText()).includes(KNOWN_PLAYER.riot_id)
      },
      "explore tooltip"
    )
    const tip = await active(page).locator(".ui-pointcloud-tip").innerText()
    assert.ok(
      tip.includes("#MOCK") && tip.includes("Gold diff at 15") && tip.includes("Damage per minute"),
      `explore tooltip ${tip}`
    )
    await page.mouse.click(knownPos.x, knownPos.y)
    await until(page, async () => hashOf(page).startsWith("#/player/"), "player route from explore")
    await waitPlayer(page)
    await page.goto(`${base}#/explore?role=BOT`, { waitUntil: "load" })
    await waitExplore(page)
    await until(
      page,
      async () =>
        (await active(page).getByRole("radio", { name: "Bot", exact: true }).getAttribute("aria-checked")) === "true",
      "explore role from the address"
    )
    assert.ok(await active(page).locator(".ui-chip", { hasText: "Bot" }).count() > 0, "explore role chip")
    await active(page).getByRole("button", { name: /X axis:/ }).click()
    await page.locator(".ui-menu:visible").getByText("CS per minute at 10", { exact: true }).click()
    await addressMatches(page, /x=cs_per_min_10/)
    await waitExplore(page)
    await checkNoOverflow(page, "explore role 1440")
    // The brush toggle is available for touch and the list rows open the sheet too.
    await active(page).getByRole("button", { name: "Select area" }).click()
    await until(
      page,
      async () =>
        (await active(page).getByRole("button", { name: "Select area" }).getAttribute("aria-pressed")) === "true",
      "brush toggle"
    )

    // Metric: catalog entry, role histograms, top and bottom lists, role in the address, one footer.
    await page.goto(`${base}#/metric/gold_diff_15`, { waitUntil: "load" })
    await waitMetric(page)
    const metricPage = active(page).locator(".app-page.metric")
    assert.equal((await metricPage.locator("h1").innerText()).trim(), "Gold diff at 15")
    assert.equal(await metricPage.locator(".ui-chart-svg.histogram").count(), 5, "metric role histograms")
    assert.ok(await metricPage.locator(".ui-list").count() >= 2, "metric top and bottom lists")
    await checkNoOverflow(page, "metric 1440")
    assert.equal(await page.locator(".app-legal:visible").count(), 1, "one footer on metric")
    assert.equal(await page.locator(".ui-sidebar a[href^=\"#/metric\"]").count(), 0, "no Metric in the navigation")
    await metricPage.getByRole("radio", { name: "Jungle", exact: true }).click()
    await until(
      page,
      async () =>
        (await metricPage.getByRole("radio", { name: "Jungle", exact: true }).getAttribute("aria-checked")) === "true",
      "metric role"
    )
    await addressMatches(page, /role=JUNGLE/)
    assert.ok(await metricPage.locator(".ui-chip", { hasText: "Jungle" }).count() > 0, "metric role chip")
    await until(page, async () => (await metricPage.locator(".ui-list tbody tr").count()) > 0, "metric role lists")
    await metricPage.locator(".ui-list tbody tr").first().click()
    await until(page, async () => hashOf(page).startsWith("#/player/"), "player route from metric")
    await waitPlayer(page)
    const metricLink = active(page).locator(".ui-mgrid .ui-mgrid-link").first()
    await metricLink.waitFor({ state: "visible", timeout: 10000 })
    const metricHref = await metricLink.getAttribute("href")
    assert.ok(metricHref?.startsWith("#/metric/"), `player metric link ${metricHref}`)
    await metricLink.click()
    await until(page, async () => hashOf(page).startsWith("#/metric/"), "metric route from player")
    await waitMetric(page)

    // The component showcase is development only: in this build, `#/kit` is an unknown address (the table).
    await page.goto(`${base}#/kit`, { waitUntil: "load" })
    await waitScouting(page)
    assert.equal(await page.locator(".kit-shell").count(), 0, "no showcase in the production build")
    assert.equal(await page.locator(".ui-sidebar a[href=\"#/kit\"]").count(), 0, "no showcase in the sidebar")

    assert.deepEqual(errors, [], `console errors: ${errors.join(" | ")}`)
  } finally {
    await ctx.close()
  }
}

const runMobile = async (browser) => {
  const { ctx, page, errors } = await openContext(browser, { width: 390, height: 844 }, true)
  try {
    await page.goto(`${base}#/`, { waitUntil: "load" })
    await waitScouting(page)
    await checkDemoNotice(page, "mobile")
    const initial = await until(page, () => counts(page), "mobile scouting counts")
    assert.ok(initial.total > 0, "mobile scouting should list players")
    await checkNoOverflow(page, "scouting 390")

    // A filter chip also fits at 390.
    await active(page).getByRole("radio", { name: "Mid", exact: true }).click()
    await until(
      page,
      async () => {
        const c = await counts(page)
        return c !== null && c.total < initial.total && c.total > 0
      },
      "mobile role filter"
    )
    await checkNoOverflow(page, "scouting filtered 390")

    const playerName = (await active(page).locator(".ui-dt-row .ui-player-name").first().textContent()).trim()
    await active(page).locator(".ui-dt-row .ui-player-name").first().click()
    await until(page, async () => hashOf(page).startsWith("#/player/"), "mobile player route")
    await waitPlayer(page)
    await checkNoOverflow(page, "player 390")
    const player = active(page)
    await player.getByRole("radio", { name: "7 d", exact: true }).click()
    await until(
      page,
      async () =>
        (await player.getByRole("radio", { name: "7 d", exact: true }).getAttribute("aria-checked")) === "true",
      "mobile player period"
    )
    await player.getByRole("button", { name: "Watch", exact: true }).click()
    await until(
      page,
      async () => (await player.locator("button.pl-watch").getAttribute("aria-pressed")) === "true",
      "mobile player watched"
    )

    await pickCompare(page)
    await checkNoOverflow(page, "compare 390")

    // The sidebar is a drawer on a phone: the palette reaches the watchlist screen.
    await page.keyboard.press("Control+k")
    await page.waitForSelector(".ui-cmd", { timeout: 10000 })
    await checkNoOverflow(page, "palette 390")
    await page.locator(".ui-cmd input").fill("Watchlist")
    await page.locator(".ui-cmd-row").filter({ hasText: "Watchlist" }).click()
    await until(page, async () => hashOf(page).startsWith("#/watch"), "mobile watchlist route")
    await page.waitForSelector(".app-main > .app-body:not(.parked) .app-page.watch", { timeout: 10000 })
    await waitWatchRow(page)
    assert.ok(
      (await active(page).locator(".ui-dt-row").first().innerText()).includes(playerName),
      "mobile watchlist shows the watched player"
    )
    await checkNoOverflow(page, "watch 390")

    // The two views fit a phone too: the brush toggle is there for touch.
    await page.goto(`${base}#/explore`, { waitUntil: "load" })
    await waitExplore(page)
    await until(
      page,
      async () => (await active(page).locator(".ui-pointcloud").getAttribute("data-highlighted")) === "1",
      "mobile explore highlights the watched player"
    )
    const watchOnlyMobile = active(page).getByRole("button", { name: "Watchlist only", exact: true })
    await watchOnlyMobile.click()
    await until(
      page,
      async () =>
        (await watchOnlyMobile.getAttribute("aria-pressed")) === "true" &&
        (await active(page).locator(".app-page.explore").getAttribute("data-visible")) === "1",
      "mobile explore watchlist filter"
    )
    await active(page).getByRole("button", { name: "Select area" }).click()
    await checkNoOverflow(page, "explore 390")
    await page.goto(`${base}#/metric/gold_diff_15`, { waitUntil: "load" })
    await waitMetric(page)
    await checkNoOverflow(page, "metric 390")

    assert.deepEqual(errors, [], `console errors: ${errors.join(" | ")}`)
  } finally {
    await ctx.close()
  }
}

let browser
try {
  browser = await chromium.launch()
  const started = Date.now()
  await runDesktop(browser)
  await runMobile(browser)
  console.log(`e2e ok in ${((Date.now() - started) / 1000).toFixed(1)} s`)
} catch (error) {
  console.error(`e2e failed: ${error.stack ?? error}`)
  process.exitCode = 1
} finally {
  if (browser !== undefined) await browser.close().catch(() => {})
  await new Promise((resolve) => server.close(resolve))
}
