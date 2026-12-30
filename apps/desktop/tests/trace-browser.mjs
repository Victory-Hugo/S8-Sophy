// Isolated trace regression against the built desktop bundle and real Rust worker.
// Only the native Tauri transport and the empty host recent list are adapted.
// Run npm run build first, then SOPHY=... CHROMIUM=... node tests/trace-browser.mjs.
import { chromium } from "playwright-core"
import { fileURLToPath } from "node:url"
import { strict as assert } from "node:assert"
import { spawn, execFileSync } from "node:child_process"
import { createInterface } from "node:readline"
import { createHash } from "node:crypto"
import { join, relative, resolve, sep } from "node:path"
import { access, mkdir, mkdtemp, readFile, writeFile, rm } from "node:fs/promises"

const project = fileURLToPath(new URL("../../../", import.meta.url))
const dir = fileURLToPath(new URL("../", import.meta.url))
const dist = resolve(dir, "dist")
const exe = resolve(
  process.env.SOPHY || join(project, "bin", process.platform === "win32" ? "sophy.exe" : "sophy"),
)
const engineDir = resolve(dir, ".local")
await Promise.all([access(exe), access(join(dist, "index.html")), mkdir(engineDir, { recursive: true })])
const folder = await mkdtemp(join(engineDir, "trace-"))
const path = (f) => relative(project, join(folder, f))
const log = async (file, text) => {
  await writeFile(join(folder, file), text)
  return path(file)
}
const fixture = (name) => "tests/fixtures/inputs/" + name
const check = { tests: [], commands: [], screens: [], faults: [], rpc: {}, viewports: [], maxReplyBytes: 0 }
const hash = (bytes) => createHash("sha256").update(bytes).digest("hex")
const step = (x) => {
  console.log("OK", x)
  check.tests.push(x)
}
console.log(path("report.json"))
const profile = await mkdtemp(join(folder, "chromium-"))
const launch = () =>
  chromium.launchPersistentContext(profile, {
    executablePath: process.env.CHROMIUM,
    viewport: { width: 1440, height: 900 },
    colorScheme: "dark",
  })
let browser = await launch()
let page = browser.pages()[0]
const worker = spawn(exe, ["worker", "--stdio"], { cwd: project, stdio: ["pipe", "pipe", "inherit"] })
const lines = createInterface({ input: worker.stdout })[Symbol.asyncIterator]()
const send = async (request) => {
  const { op } = request
  if (op === "recent_list") return []
  check.rpc[op] = (check.rpc[op] || 0) + 1
  worker.stdin.write(JSON.stringify(request) + "\n")
  const { value } = await lines.next()
  if (!value) throw Error("Worker exited")
  check.maxReplyBytes = Math.max(check.maxReplyBytes, Buffer.byteLength(value))
  const reply = JSON.parse(value)
  if (!reply.ok) throw Error(reply.error)
  if (op === "start")
    check.commands.push({
      mode: request.mode,
      chains: request.task.inputs.length,
      columns: request.task.columns.length,
      channel: request.channel || 0,
      options: request.task.options,
    })
  return reply.result
}
let last = Promise.resolve()
let gate, latest, latestId
const received = new Map()
function withhold(op) {
  let release, intercept
  const pending = new Promise((done) => (release = done))
  const held = new Promise((done, reject) => {
    const timer = setTimeout(() => reject(Error("No " + op + " reply to delay")), 12000)
    intercept = () => {
      clearTimeout(timer)
      done()
    }
  })
  gate = { op, pending, intercept }
  return { release, held }
}
async function attach() {
  await page.exposeFunction("realWorker", async (request) => {
    const call = last.then(() => send(request))
    last = call.catch(() => {})
    const reply = await call
    if (request.op === "page" && !request.channel && reply?.data?.[0]?.workspace) {
      if (request.index === 0) received.set(request.id, [...reply.data])
      else received.get(request.id)?.push(...reply.data)
    }
    if (gate && request.op === gate.op && !request.channel) {
      const job = gate
      gate = undefined
      job.intercept()
      await job.pending
    }
    return reply
  })
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, params) => {
        if (cmd === "rpc") return window.realWorker(params.request)
        if (cmd === "plugin:event|listen") return 1
        if (cmd === "plugin:event|unlisten") return
        throw Error("Unexpected native invocation " + cmd)
      },
      transformCallback() {
        return 1
      },
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    }
  })
  await page.route("**/*", async (route) => {
    const url = new URL(route.request().url())
    if (url.origin !== "https://sophy.test") return route.abort()
    const path = resolve(dist, "." + (url.pathname === "/" ? "/index.html" : url.pathname))
    if (!path.startsWith(dist + sep)) return route.abort()
    await route.fulfill({ path })
  })
  page.on("pageerror", (e) => {
    console.log(e)
    check.faults.push(e.message)
  })
  page.on("console", (x) => {
    if (x.type() === "error" || x.type() === "warning") console.log(x.type(), x.text().slice(0, 225))
  })
  page.setDefaultTimeout(12000)
}
await attach()
const wait = (fn, arg) => page.waitForFunction(fn, arg, { timeout: 12000 })
const shot = async (name) => {
  const bytes = await page.screenshot({ path: join(folder, name + ".png"), animations: "disabled" })
  check.screens.push({ name, sha256: hash(bytes), viewport: page.viewportSize() })
}

const click = (name) => page.getByRole("button", { name, exact: true }).click()
const openLogs = async (paths) => {
  await page.goto("https://sophy.test/")
  await click("Enter paths")
  await page.getByLabel("File paths").fill(paths.join("\n"))
  await click("Import")
  await page.getByRole("heading", { name: "Review files" }).waitFor()
  await click("Import files")
  await page.locator("#trace[data-tab=estimates]").waitFor()
  await page.locator("[role=tab][data-tracer-tab=trace]").click()
  await page.locator("#trace[data-tab=trace]").waitFor()
}
const appearance = (theme) => page.getByLabel("Appearance").selectOption(theme)
const compat = async (method) => {
  await click("Toggle properties")
  await page.getByLabel("Compatibility", { exact: true }).selectOption(method)
  await click("Close properties")
}
const value = (v) => (v == null ? "Unavailable" : Array.isArray(v) ? v.join(" – ") : String(v))
const ready = async (column, count = 1) => {
  // Resizing the plot can schedule a new worker between two Playwright
  // calls. Read the job, all summary values and the chain cells in a single
  // task while the visible plot and its exact column are committed.
  const handle = await wait(
    ({ column, count }) => {
      const rows = [...document.querySelectorAll("#rows tr")]
      const plot = document.querySelector("#trace[data-ready=true] .ice-trace-row")
      if (
        document.querySelector("#traceHeading")?.title !== column ||
        document.querySelector(".sp-board")?.getAttribute("aria-busy") !== "false" ||
        rows.length !== count ||
        !document.querySelector("#mean") ||
        !plot?.getClientRects().length ||
        getComputedStyle(plot).visibility !== "visible"
      )
        return false
      return {
        job: document.querySelector("footer[role=status]")?.dataset.jobId,
        values: Object.fromEntries(
          ["mean", "hpd", "essValue", "rhatValue"].map((id) => [
            id,
            document.getElementById(id)?.dataset.value,
          ]),
        ),
        fields: rows.map((row) =>
          Object.fromEntries(
            [...row.querySelectorAll("[data-field]")].map((td) => [td.dataset.field, td.dataset.value]),
          ),
        ),
      }
    },
    { column, count },
  )
  const frame = await handle.jsonValue()
  await handle.dispose()
  // The last network reply can belong to a different selection. A cache
  // hit must match the original Rust pages of the displayed job exactly.
  latestId = Number(frame.job)
  latest = received.get(latestId)
  assert.ok(latest, "no Rust response for the displayed job " + frame.job)
  assert.equal(latest[0].column, column)
  assert.equal(latest.length, count)
  const expected = latest[0].workspace.summary
  for (const [id, key] of [
    ["mean", "mean"],
    ["hpd", "hpd95"],
    ["essValue", "ess"],
    ["rhatValue", "rhat"],
  ]) {
    assert.equal(frame.values[id], value(expected[key]), key)
  }
  for (const [i, row] of latest.entries()) {
    assert.ok(Object.keys(frame.fields[i]).length > 0, "empty statistics row")
    for (const [key, v] of Object.entries(frame.fields[i])) assert.equal(v, value(row[key]), key)
  }
}
const waitEss = () =>
  wait(
    () =>
      !!document.querySelector(".sp-param-value[data-ess]") || !!document.querySelector(".ice-index-error"),
  )
const draw = async () =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))))
const burn = (percent) => page.selectOption("#burn", String(percent))
const detail = () => page.locator("#detail").click()
const attr = (selector, key) => page.locator(selector).first().getAttribute(key)
// The first result uses a provisional width. Its replacement can arrive
// between two key presses. Wait for the actual lane and the matching Rust
// preview, not merely the next change of a job or width attribute.
async function measuredLane(windowWidth, previous = null) {
  const handle = await wait(
    ({ viewport, previous }) => {
      const plot = document.querySelector("#trace[data-ready=true] #traces")
      const scroller = plot?.querySelector(".ice-trace-scroll")
      const lane = scroller?.querySelector('[data-slot-id="1"] svg')
      const svg = Number(lane?.getAttribute("width"))
      if (!svg || innerWidth !== viewport || Math.abs(svg - scroller.clientWidth) > 1) return false
      // This single-parameter fixture is below both drawing caps. The lane
      // reserves 68 CSS pixels and requests the next whole 64-pixel bucket.
      const dpr = devicePixelRatio
      const pixels = (svg - 68) * dpr
      const preview = Number(plot.dataset.previewWidth)
      if (previous && (svg === previous.svg || preview === previous.preview)) return false
      if (!(preview >= pixels && preview < pixels + 64 && preview % 64 === 0)) return false
      return { viewport, svg, dpr, preview, focused: document.activeElement === lane }
    },
    { viewport: windowWidth, previous },
  )
  const frame = await handle.jsonValue()
  await handle.dispose()
  assert.ok(frame.focused, "resizing must preserve the focused chain")
  await ready("x", 32)
  assert.ok(latest.every((row) => row.workspace.width === frame.preview))
  return frame
}
// Set the auto-sized inner columns before resizing their parent. While
// unset, the side plot is a percentage of the remaining parameter width.
const panels = ["side", "density", "params", "files"]
const grip = (pane) => page.locator("[data-tracer-split=" + pane + "]")
const sizes = () => Promise.all(panels.map(async (p) => Number(await grip(p).getAttribute("aria-valuenow"))))
async function exerciseDivider(pane) {
  const element = grip(pane)
  await element.focus()
  const size = async () => Number(await element.getAttribute("aria-valuenow"))
  const initial = await size()
  const min = Number(await element.getAttribute("aria-valuemin"))
  const max = Number(await element.getAttribute("aria-valuemax"))
  const horizontal = pane === "density" || pane === "files"
  const grow = pane === "side" ? "ArrowLeft" : horizontal ? "ArrowDown" : "ArrowRight"
  await element.press("Home")
  await draw()
  assert.equal(await size(), min)
  await element.press("Shift+" + grow)
  await draw()
  assert.equal(await size(), min + 32)
  await element.press("End")
  await draw()
  assert.equal(await size(), max)
  await element.press("Enter")
  await draw()
  assert.equal(await size(), initial)
  async function drag(cancel) {
    const bounds = await element.boundingBox()
    const x = bounds.x + bounds.width / 2,
      y = bounds.y + bounds.height / 2
    await page.mouse.move(x, y)
    await page.mouse.down()
    await page.mouse.move(x + (horizontal ? 0 : pane === "side" ? -20 : 20), y + (horizontal ? 20 : 0), {
      steps: 4,
    })
    await draw()
    assert.equal(await size(), Math.min(initial + 20, max))
    if (cancel) await page.keyboard.press("Escape")
    await page.mouse.up()
    await draw()
  }
  await drag(true)
  assert.equal(await size(), initial)
  await drag(false)
  await element.dblclick()
  await draw()
  assert.equal(await size(), initial)
  await element.press(grow)
  await draw()
  assert.equal(await size(), initial + 8)
}
const generate = (index, n = 1200) => {
  const names = [
    "rootHeight",
    "clockRate",
    "posterior",
    "likelihood",
    "prior",
    "treeLength",
    "populationSize",
    "kappa",
    "gammaShape",
    "frequencies",
  ]
  const rows = [["Sample", ...names, "numMuts", "likelihood_really_logG"].join("\t")]
  let rng = 31415 + index * 17
  const noise = () => (rng = (rng * 16807) % 2147483647) / 2147483647 - 0.5
  for (let i = 0; i < n; i++) {
    const next = names.map((_, k) =>
      Number(
        (
          (17750 + index * 87 - 3900 * Math.exp(-i / 27) + 3600 * (noise() + noise() + noise())) *
          [1, 0.00000001, -4, -5, -1, 8, 10, 0.0001, 0.0001, 0.00001][k]
        ).toFixed(9),
      ),
    )
    rows.push([i * 10000, ...next, 67580 + (i % 21), next[3]].join("\t"))
  }
  return rows.join("\n") + "\n"
}
try {
  await openLogs([fixture("stats4.log")])
  await burn(0)
  await compat("beastx")
  await ready("x")
  assert.equal(await attr("#hpd", "data-value"), "1 – 100")
  await detail()
  await page.waitForTimeout(425)
  assert.equal(await attr("td[data-field=median]", "data-value"), "2")
  await compat("beast2")
  await ready("x")
  assert.equal(await attr("td[data-field=median]", "data-value"), "3")
  assert.equal(await attr("#hpd", "data-value"), "1 – 3")
  await shot("stats4")
  await detail()
  for (const method of ["beastx", "beast2"]) {
    const args = [
      "trace",
      "--threads",
      "1",
      "--workspace",
      "--panel",
      "trace",
      "--column",
      "x",
      "--preview-width",
      "672",
      "--burnin-samples",
      "0",
      "--compat",
      method,
      fixture("stats4.log"),
    ]
    const [cli] = JSON.parse(execFileSync(exe, args, { cwd: project, encoding: "utf8" }))
    await compat(method)
    await ready("x")
    for (const key of ["median", "mean", "hpd95", "retained", "ess", "sd", "mcse", "first_state"])
      assert.deepEqual(latest[0][key], cli[key], method + " " + key)
  }
  step("BEAST X and BEAST 2 fixture median and interval with exact CLI comparisons")
  const paths = []
  for (let i = 0; i < 4; i++) paths.push(await log("run-" + i + ".log", generate(i)))
  await openLogs(paths)
  await ready("rootHeight", 4)
  await waitEss()
  assert.equal(await page.locator(".ice-index-error").count(), 0)
  await page.waitForTimeout(700)
  await ready("rootHeight", 4)
  await shot("dark")
  await page.locator("#detail").focus()
  await page.keyboard.press("Shift+Slash")
  const guide = page.getByRole("dialog", { name: "Workspace guide" })
  await guide.waitFor()
  assert.match(await guide.textContent(), /Custom or per chain/)
  assert.match(await guide.textContent(), /Pause updates/)
  assert.equal(await guide.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), true)
  await shot("guide")
  await page.keyboard.press("Escape")
  await guide.waitFor({ state: "hidden" })
  step("workspace guide keyboard access, trace and monitor instructions")
  assert.equal(await page.locator("#unit").textContent(), "years before latest tip")
  assert.equal(
    await attr("[data-column=rootHeight] .sp-param-value", "data-ess"),
    String(latest[0].workspace.summary.ess),
  )
  assert.equal(await page.locator(".ice-trace-row").count(), 4)
  const color = await page
    .locator(".ice-trace-row[data-slot-id='2'] .sp-dot")
    .evaluate((el) => getComputedStyle(el).backgroundColor)
  await detail()
  await page.waitForTimeout(440)
  await shot("detail")
  await page.locator("#rows tr[data-chain='2']").hover()
  await page.locator("#density g[data-slot-id='2'][data-highlight=true]").waitFor()
  await page.locator(".ice-trace-row[data-slot-id='3'] svg").focus()
  await page.locator("#density g[data-slot-id='3'][data-highlight=true]").waitFor()
  await page.mouse.move(2, 2)
  const summaryFits = () =>
    page
      .locator(".sp-summary")
      .evaluate(
        (el) =>
          el.scrollHeight <= el.clientHeight + 1 &&
          el.querySelector("#rhatValue").getBoundingClientRect().bottom <= el.getBoundingClientRect().bottom,
      )
  assert.equal(await summaryFits(), true, "R-hat stays visible in Detail")
  await appearance("light")
  await page.waitForTimeout(210)
  await shot("light")
  step("four chains, both themes, detail")
  await page.emulateMedia({ colorScheme: "dark" })
  assert.equal(await attr(".sp-app", "data-theme"), "light")
  // Surface ink switches with the operating system. Data ink must not.
  const systemTheme = async (ink) =>
    wait(
      ({ ink, color }) => {
        const root = document.querySelector(".sp-app")
        return (
          getComputedStyle(root).getPropertyValue("--sp-ink").trim() === ink &&
          getComputedStyle(document.querySelector(".ice-trace-row[data-slot-id='2'] .sp-dot"))
            .backgroundColor === color
        )
      },
      { ink, color },
    )
  assert.equal(color, "rgb(213, 94, 0)")
  await appearance("system")
  await systemTheme("#f0f8f9")
  await page.emulateMedia({ colorScheme: "light" })
  await systemTheme("#142e35")
  step("manual appearance and live operating system theme changes")
  await page.selectOption("#chain", "c2")
  await ready("rootHeight")
  assert.equal(await attr("#rhatValue", "data-value"), "Unavailable")
  await appearance("dark")
  await draw()
  assert.equal(
    await page
      .locator(".ice-trace-row[data-slot-id='2'] .sp-dot")
      .evaluate((el) => getComputedStyle(el).backgroundColor),
    color,
  )
  await burn(20)
  await ready("rootHeight")
  assert.equal(await attr(".ice-boundary[data-state]", "data-state"), "2400000")
  await page.locator("[data-zoom-target=traces]").click()
  await page.locator("dialog[open]").waitFor()
  await shot("zoom")
  await page.keyboard.press("Escape")
  await draw()
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-zoom-target")), "traces")
  await page.selectOption("#chain", "all")
  await ready("rootHeight", 4)
  step("stable slots, burn-in axis and focus restoration")
  for (const width of [1920, 1440, 1366, 1280, 1024, 800, 640]) {
    const height = width === 1920 ? 1080 : width === 1440 ? 900 : width === 1280 ? 800 : 768
    await page.setViewportSize({ width, height })
    await page.waitForTimeout(510)
    await ready("rootHeight", 4)
    await shot(String(width))
    const dims = await page.evaluate(() =>
      Object.fromEntries(
        ["#trace", "#chart-traces", "#chart-density", ".sp-summary", "#more", "#trace .sp-actions"].map(
          (selector) => {
            const el = document.querySelector(selector)
            return [selector, [el.clientWidth, el.scrollWidth, el.clientHeight, el.scrollHeight]]
          },
        ),
      ),
    )
    check.viewports.push({ width, height, dims })
    const tools = await page.locator("#trace .sp-actions").boundingBox()
    const plot = await page.locator("#chart-traces").boundingBox()
    assert.ok(tools.y + tools.height <= plot.y + 1, "header overlaps trace workspace")
    assert.ok(await summaryFits(), "summary fully visible at " + width)
    for (const [k, [a, b]] of Object.entries(dims)) assert.ok(b - a < 3, k + " width " + a + " of " + b)
  }
  await page.keyboard.press("Control+f")
  await page.locator("dialog[open] #find").fill("clock")
  await page.keyboard.press("Enter")
  await ready("clockRate", 4)
  assert.equal(await page.locator("dialog[open]").count(), 0)
  step("responsive layouts and compact parameter search")
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.locator("#find").clear()
  await page.locator(".sp-param[data-column=rootHeight]").waitFor()
  await page.locator("#find").focus()
  await page.keyboard.press("ArrowDown")
  await page.keyboard.press("Enter")
  await ready("rootHeight", 4)
  await grip("params").focus()
  await page.keyboard.press("ArrowRight")
  await draw()
  await page.keyboard.press("Enter")
  for (let i = 0; i < 10; i++) await detail()
  assert.equal(await attr("#analysis", "data-detail"), "open")
  step("keyboard selection, panel reset and ten detail switches")
  const delayed = withhold("page")
  await page.locator(".sp-param[data-column=kappa]").click()
  await delayed.held
  assert.ok(await page.getByRole("button", { name: "Export", exact: true }).isDisabled())
  await page.locator(".sp-param[data-column=rootHeight]").click()
  await ready("rootHeight", 4)
  delayed.release()
  await draw()
  assert.equal(await page.evaluate(() => document.querySelector("#traceHeading").title), "rootHeight")
  await ready("rootHeight", 4)
  step("delayed A to B to A preserves the fresh snapshot and its export guard")
  const previous = withhold("columns_poll")
  await click("Reload")
  await page.locator("#find").fill("clockRate")
  await previous.held
  await click("Cancel column query")
  await click("Retry column query")
  await page.locator(".sp-param[data-column=clockRate]").waitFor()
  previous.release()
  await page.locator("#find").fill("posterior")
  await page.locator(".sp-param[data-column=posterior]").waitFor()
  assert.equal(await page.locator(".sp-param").count(), 1)
  step("asynchronous column cancellation and retry")

  await page.locator("#find").clear()
  await detail()
  await page.waitForTimeout(440)
  const original = await sizes()
  for (const pane of panels) await exerciseDivider(pane)
  const saved = await sizes()
  assert.deepEqual(
    saved,
    original.map((n) => n + 8),
  )
  await click("View settings")
  await page.getByLabel("Translucent panels").uncheck()
  await page.getByLabel("Reduce motion").check()
  await click("Close settings")
  assert.equal(await attr(".sp-app", "data-motion"), "off")
  assert.equal(await attr(".sp-app", "data-glass"), "off")
  assert.equal(await page.locator("#more").evaluate((el) => getComputedStyle(el).transitionDuration), "0s")
  assert.equal(await page.locator("#params").evaluate((el) => getComputedStyle(el).backdropFilter), "none")
  await ready("rootHeight", 4)
  await shot("opaque")
  step("four dividers with limits, keyboard increments, dragging, Esc cancellation and double-click reset")
  await browser.close()
  browser = await launch()
  page = browser.pages()[0]
  await attach()
  await openLogs(paths)
  await ready("rootHeight", 4)
  assert.equal(await attr(".sp-app", "data-motion"), "off")
  assert.equal(await attr(".sp-app", "data-glass"), "off")
  assert.equal(await attr(".sp-app", "data-theme"), "dark")
  assert.deepEqual(await sizes(), saved)
  assert.ok(await page.evaluate(() => !JSON.stringify(localStorage).includes("run-0.log")))
  await click("View settings")
  await click("Reset layout")
  await draw()
  assert.deepEqual(await sizes(), original)
  await page.getByLabel("Translucent panels").check()
  await page.getByLabel("Reduce motion").uncheck()
  await click("Close settings")
  step("browser restart preserves only preferences and layout, full reset restores the original sizes")

  const cdp = await page.context().newCDPSession(page)
  // Playwright's regular screenshot restores the original context metrics,
  // which could dispatch a resize back to 100% in the middle of this test.
  const scaledShot = async (name, ratio) => {
    const { data } = await cdp.send("Page.captureScreenshot", { format: "png" })
    const bytes = Buffer.from(data, "base64")
    await writeFile(join(folder, name + ".png"), bytes)
    const viewport = await page.evaluate(() => ({
      width: innerWidth,
      height: innerHeight,
      ratio: devicePixelRatio,
    }))
    assert.equal(viewport.ratio, ratio)
    check.screens.push({ name, sha256: hash(bytes), viewport })
  }
  const summary = latest[0].workspace.summary
  check.scale = []
  let previousWidth = 0
  for (const deviceScaleFactor of [1, 1.25, 1.5, 2]) {
    const response = previousWidth ? withhold("page") : undefined
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1440,
      height: 900,
      deviceScaleFactor,
      mobile: false,
    })
    await wait((d) => devicePixelRatio === d, deviceScaleFactor)
    if (response) {
      await response.held
      response.release()
    } else await page.waitForTimeout(600)
    await ready("rootHeight", 4)
    const width = latest[0].workspace.width
    assert.ok(width > previousWidth, "higher DPR requests a wider bounded trace preview")
    assert.deepEqual(latest[0].workspace.summary, summary, "scientific values must not depend on display DPI")
    previousWidth = width
    check.scale.push({ deviceScaleFactor, width })
    await scaledShot("dpr-" + deviceScaleFactor, deviceScaleFactor)
  }
  for (const deviceScaleFactor of [1.25, 1.5, 2]) {
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: Math.round(1440 / deviceScaleFactor),
      height: Math.round(900 / deviceScaleFactor),
      deviceScaleFactor,
      mobile: false,
    })
    await page.waitForTimeout(800)
    await ready("rootHeight", 4)
    assert.ok(
      await page.evaluate(() => {
        const workspace = document.querySelector("#trace")
        const controls = workspace.querySelector(".sp-actions")
        const plot = workspace.querySelector("#chart-traces")
        return (
          workspace.scrollWidth <= workspace.clientWidth + 1 &&
          controls.getBoundingClientRect().bottom <= plot.getBoundingClientRect().top
        )
      }),
    )
    await scaledShot("scale-" + deviceScaleFactor, deviceScaleFactor)
  }
  await cdp.send("Emulation.clearDeviceMetricsOverride")
  await cdp.detach()
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.waitForTimeout(900)
  await ready("rootHeight", 4)
  step("100, 125, 150 and 200 percent pixel density with identical unrounded Rust estimates")

  await click("Toggle properties")
  await page.getByRole("button", { name: "Override chain burn-in", exact: true }).nth(1).click()
  await page.locator(".override select[aria-label='Burn-in unit']").selectOption("samples")
  await page.locator(".override [data-testid='chain-burn-in']").fill("47")
  await click("Close properties")
  await ready("rootHeight", 4)
  assert.equal(await page.locator("#burn-value").textContent(), "Per chain")
  assert.equal(latest[1].removed, 47)
  assert.equal(await attr(".ice-trace-row[data-slot-id='2'] .ice-boundary", "data-state"), "470000")
  await burn(20)
  await ready("rootHeight", 4)
  assert.ok(latest.every((row) => row.removed === 240))
  step("per-chain burn-in boundaries and explicit reset to a common percentage")

  const longColumn = "parameter_" + "length_".repeat(42)
  const longName = await log(
    "long-" + "file-".repeat(25) + ".log",
    "state\t" + longColumn + "\n0\t1\n1\t2\n2\t3\n",
  )
  await openLogs([longName])
  await ready(longColumn)
  await page.setViewportSize({ width: 640, height: 768 })
  await draw()
  assert.ok(
    await page.evaluate(() => {
      const content = document.querySelector("#trace")
      const heading = document.querySelector("#traceHeading")
      const actions = document.querySelector("#trace .sp-actions")
      const plot = document.querySelector("#chart-traces")
      return (
        content.scrollWidth <= content.clientWidth + 1 &&
        heading.title.length > 250 &&
        actions.getBoundingClientRect().bottom <= plot.getBoundingClientRect().top
      )
    }),
  )
  await shot("long-names")
  await page.setViewportSize({ width: 1440, height: 900 })
  step("long paths and parameter labels at 640 pixels")

  const origin = (1n << 87n) + 13n
  const large = await log(
    "exact.log",
    "state\tx\n" +
      Array.from(
        { length: 1025 },
        (_, i) => String(origin + BigInt(i)) + "\t" + (i === 29 ? 150 : i === 291 ? -500 : 0.5) + "\n",
      ).join(""),
  )
  await openLogs([large])
  await burn(0)
  await ready("x")
  const plot = page.locator(".ice-trace-row svg").first()
  await plot.focus()
  await page.keyboard.press("Home")
  await wait((s) => document.querySelector(".ice-point")?.textContent.includes(s), String(origin))
  await page.keyboard.press("End")
  await wait((s) => document.querySelector(".ice-point")?.textContent.includes(s), String(origin + 1024n))
  const values = latest[0].workspace.segments.flat().map((point) => point[1])
  assert.ok(values.includes(150) && values.includes(-500), "both spikes visible")
  await shot("exact-states")
  step("exact 88-bit states and retained extrema")

  const interrupted = await log(
    "breaks.log",
    "state\tx\tconstant\tgroup\n0\t1\t3\ta\n10\t2\t3\tb\n20\tNA\t3\ta\n30\t3\t3\tb\n40\t4\t3\tb\n80\t5\t3\ta\n90\t6\t3\ta\n0\t1\t3\ta\n10\t2\t3\ta\n",
  )
  await openLogs([interrupted])
  await burn(0)
  await ready("x")
  assert.equal(latest[0].workspace.segments.length, 4)
  assert.equal(await page.locator(".ice-trace-row g[data-burn=false]").count(), 4)
  assert.equal(await attr("#essValue", "data-value"), "Unavailable")
  await page.locator(".sp-param[data-column=constant]").click()
  await ready("constant")
  assert.match(await page.locator("#density").textContent(), /constant/i)
  await page.locator(".sp-param[data-column=group]").click()
  await ready("group")
  assert.match(await page.locator("#density").textContent(), /categorical/i)
  assert.equal(await attr("#mean", "data-value"), "Unavailable")
  step("gaps, missing values, restarted states and unavailable distribution reasons")

  const names = Array.from({ length: 260 }, (_, i) => "p." + i)
  const wide = await log(
    "wide.log",
    [["state", ...names], ...Array.from({ length: 40 }, (_, i) => [i, ...names.map((_, n) => n + i)])]
      .map((row) => row.join("\t"))
      .join("\n") + "\n",
  )
  await openLogs([wide])
  await ready("p.0")
  await page.locator("#find").fill("p.243")
  await page.getByRole("option", { name: "p.243", exact: true }).click()
  await ready("p.243")
  await click("Clear search")
  const chosen = page.locator(".sp-param[aria-pressed=true]")
  await chosen.waitFor()
  assert.equal(await chosen.getAttribute("data-column"), "p.243")
  assert.ok(
    await chosen.evaluate((el) => {
      const list = el.closest("#parameterList").getBoundingClientRect(),
        row = el.getBoundingClientRect()
      return row.top >= list.top - 1 && row.bottom <= list.bottom + 1
    }),
  )
  step("clearing a search restores the selected row on page three")

  const many = []
  for (let i = 0; i < 32; i++)
    many.push(
      await log(
        "many-" + i + ".log",
        "state\tx\n" + Array.from({ length: 96 }, (_, s) => s + "\t" + ((s * 17 + i) % 41) + "\n").join(""),
      ),
    )
  for (const count of [2, 8, 32]) {
    await openLogs(many.slice(0, count))
    await ready("x", count)
    const viewport = page.locator(".ice-trace-scroll")
    if (count === 32) {
      await viewport.focus()
      for (let i = 0; i < 4; i++) {
        await page.keyboard.press("End")
        assert.ok(
          await viewport.evaluate(
            (el) => el.scrollTop > 0 && Math.abs(el.scrollTop + el.clientHeight - el.scrollHeight) <= 1,
          ),
        )
        await page.keyboard.press("Home")
        assert.equal(await viewport.evaluate((el) => el.scrollTop), 0)
      }
      const first = viewport.locator('[data-slot-id="1"] svg')
      await first.focus()
      await page.keyboard.press("End")
      const end = Number(await first.locator('circle[r="3.5"]').getAttribute("cx"))
      await page.keyboard.press("Home")
      await wait(
        (x) =>
          Number(
            document.querySelector('.ice-trace-row[data-slot-id="1"] circle[r="3.5"]')?.getAttribute("cx"),
          ) < x,
        end,
      )
      const readout = viewport.locator('[data-slot-id="1"] output')
      assert.equal(await readout.textContent(), "Burn-in · State 0 · 0")
      const size = page.viewportSize()
      const before = await measuredLane(size.width)
      const summaries = latest.map((row) => row.workspace.summary)
      await page.keyboard.press("End")
      assert.equal(await readout.textContent(), "State 95 · 16")
      await page.setViewportSize({ ...size, width: 1250 })
      const narrow = await measuredLane(1250, before)
      assert.ok(narrow.svg < before.svg && narrow.preview < before.preview)
      assert.deepEqual(
        latest.map((row) => row.workspace.summary),
        summaries,
      )
      assert.equal(await readout.textContent(), "State 95 · 16")
      await page.keyboard.press("ArrowLeft")
      assert.equal(await readout.textContent(), "State 94 · 40")
      await page.keyboard.press("Home")
      await page.setViewportSize(size)
      const restored = await measuredLane(size.width, narrow)
      assert.deepEqual(restored, before)
      assert.deepEqual(
        latest.map((row) => row.workspace.summary),
        summaries,
      )
      check.laneSizing = [before, narrow, restored]
      assert.equal(await readout.textContent(), "Burn-in · State 0 · 0")
      assert.equal(await viewport.evaluate((el) => el.scrollTop), 0)
      await viewport.focus()
    }
    await viewport.evaluate((el) => (el.scrollTop = el.scrollHeight))
    await wait((n) => document.querySelector(".ice-trace-row[data-slot-id='" + n + "']"), count)
    const rendered = await page.locator(".ice-trace-row").count()
    const axis = await page.locator(".ice-axis").boundingBox()
    assert.ok(axis.y + axis.height <= page.viewportSize().height, "state axis stays in view")
    assert.ok(rendered <= 10, "offscreen chains excluded")
    await shot("chains-" + count)
  }
  step("fixed axis and virtual scrolling through 2, 8 and 32 actual chain files")
  await click("Export")
  // The initial high-DPI layout can settle between the first visible
  // frame and Export. Pin the actual job visible when the dialog opens.
  await page.getByLabel("Primary output", { exact: true }).waitFor()
  const pinnedId = Number(await attr("footer[role=status]", "data-job-id"))
  const pinned = received.get(pinnedId)
  assert.equal(pinned.length, 32)
  assert.equal(pinned[0].column, "x")
  const pinnedWidth = pinned[0].workspace.width
  const dest = path("while-resizing.json")
  await page.getByLabel("Primary output", { exact: true }).fill(dest)
  await page.setViewportSize({ width: 1100, height: 768 })
  await page.waitForTimeout(1100)
  assert.equal(Number(await attr("footer[role=status]", "data-job-id")), pinnedId)
  assert.equal(await attr("#traces", "data-preview-width"), String(pinnedWidth))
  await click("Write files")
  await page.getByText("Export complete", { exact: true }).first().waitFor()
  assert.deepEqual(JSON.parse(await readFile(resolve(project, dest), "utf8")), pinned)
  await click("Done")
  await wait((w) => {
    const active = document.querySelector("#traces")?.dataset.previewWidth
    return active && Number(active) !== w
  }, pinnedWidth)
  await ready("x", 32)
  assert.notEqual(latestId, pinnedId)
  step("export holds the displayed trace across resize and resumes at the new resolution")
  {
    // A dataZoom inside a grid can swallow the wheel even with zoomOnMouseWheel="ctrl".
    // Put the pointer over a curve, not the margins where the bug is invisible.
    await page.setViewportSize({ width: 1440, height: 900 })
    await openLogs(paths)
    await ready("rootHeight", 4)
    await waitEss()
    await page.locator('[data-tracer-tab="estimates"]').click()
    await page.locator('#parameterList .sp-param[data-index="0"]').click()
    await page.locator('#parameterList .sp-param[data-index="7"]').click({ modifiers: ["Shift"] })
    const table = () =>
      page
        .locator("#estimateComparison [data-field]")
        .evaluateAll((cells) => cells.map((td) => td.dataset.value))
    await wait(() => document.querySelectorAll("#estimateComparison tr[data-column]").length === 8)
    const selectedFields = await table()
    assert.ok(selectedFields.length >= 48)
    await page.locator('[data-tracer-tab="marginal"]').click()
    const scales = page.getByLabel("Separate scales")
    await scales.check()
    const plot = page.locator(".tracer-plot-frame[data-separate=true]")
    await plot.locator("canvas").first().waitFor()
    await draw()
    const height = await plot.evaluate((e) => e.scrollHeight - e.clientHeight)
    assert.ok(height > 200)
    const box = await plot.boundingBox()
    const pos = { x: Math.round(box.x + box.width / 2), y: Math.round(box.y + 95) }
    const wheel = async (deltaY, modifiers = 0) => {
      await page.mouse.move(pos.x, pos.y)
      const session = await browser.newCDPSession(page)
      try {
        await session.send("Input.dispatchMouseEvent", {
          type: "mouseWheel",
          ...pos,
          deltaX: 0,
          deltaY,
          modifiers,
        })
      } finally {
        await session.detach()
      }
    }
    const edge = async (bottom) =>
      wait((bottom) => {
        const e = document.querySelector(".tracer-plot-frame")
        return e.scrollTop === (bottom ? e.scrollHeight - e.clientHeight : 0)
      }, bottom)
    const canvas = async () => {
      await page.mouse.move(4, 4)
      await page.waitForTimeout(300)
      return hash(
        await page
          .locator(".tracer-canvas canvas")
          .first()
          .evaluate((el) => el.toDataURL()),
      )
    }
    // A crosshair can repaint part of the hovered stroke with slightly
    // different antialiasing. Compare the entire zoom control for scrolling,
    // then check the complete canvas again after activating Reset zoom.
    const range = () =>
      page
        .locator(".tracer-canvas canvas")
        .first()
        .evaluate(async (el) => {
          const { width, height } = el
          const pixels = el.getContext("2d").getImageData(0, height - 22, width, 22).data
          return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", pixels)))
        })
    const initialAxes = await canvas()
    const initialRange = await range()
    const beforeJob = await attr("footer[role=status]", "data-job-id")
    await wheel(140)
    await wait(() => document.querySelector(".tracer-plot-frame").scrollTop > 100)
    await wheel(-500)
    await edge(false)
    assert.deepEqual(await range(), initialRange)
    await plot.focus()
    await page.keyboard.press("End")
    await edge(true)
    await shot("separate-axes-end")
    await page.keyboard.press("Home")
    await edge(false)
    await wheel(-120, 2)
    assert.notEqual(await canvas(), initialAxes)
    assert.notDeepEqual(await range(), initialRange)
    assert.equal(await plot.evaluate((e) => e.scrollTop), 0)
    await click("Reset zoom")
    assert.equal(await canvas(), initialAxes)
    await scales.uncheck()
    await page.locator(".tracer-plot-frame[data-separate=false]").waitFor()
    const shared = await canvas()
    await wheel(-120)
    assert.notEqual(await canvas(), shared)
    await click("Reset zoom")
    assert.equal(await canvas(), shared)
    assert.equal(await attr("footer[role=status]", "data-job-id"), beforeJob)
    await page.locator('[data-tracer-tab="estimates"]').click()
    await wait(() => document.querySelectorAll("#estimateComparison tr[data-column]").length === 8)
    assert.deepEqual(await table(), selectedFields)
    step("separate density axes scroll over curves, Ctrl+wheel zooms, shared axes zoom and reset persist")
  }
  {
    await openLogs([await log("columns.log", generate(0, 4000))])
    await ready("rootHeight")
    await page.locator('[data-tracer-tab="marginal"]').click()
    await page.locator('select[aria-label="Display"]').selectOption("histogram")
    await page.locator('select[aria-label="Bins"]').selectOption("100")
    const canvas = page.locator(".tracer-canvas canvas").first()
    const capture = async (column) => {
      await page.mouse.move(4, 4)
      await wait(
        (name) =>
          document.querySelector(".tracer-canvas")?.getAttribute("aria-label")?.includes(name) &&
          document.querySelector(".sp-board")?.getAttribute("aria-busy") === "false",
        column,
      )
      await page.waitForTimeout(350)
      return hash(await canvas.evaluate((el) => el.toDataURL()))
    }
    const initial = await capture("rootHeight")
    const select = (i) => page.locator(`#parameterList .sp-param[data-index="${i}"]`).click()
    await select(1)
    assert.notEqual(await capture("clockRate"), initial)
    await select(0)
    const restored = await capture("rootHeight")
    const box = await canvas.boundingBox()
    for (const x of [0.4, 0.55, 0.7, 0.48, 0.56]) {
      await page.mouse.move(box.x + box.width * x, box.y + box.height * 0.54)
      await draw()
    }
    assert.equal(await capture("rootHeight"), restored, "hover must restore every histogram pixel")
    assert.equal(restored, initial, "parameter switch must restore the full histogram")
    step("histogram is intact after parameter switches and tooltip sweeps")
  }
  assert.deepEqual(check.faults, [])
  check.status = "PASS"
} catch (e) {
  console.error(e)
  check.status = "FAIL"
  await shot("failed")
  process.exitCode = 1
} finally {
  await writeFile(join(folder, "report.json"), JSON.stringify(check, null, 2))
  await browser.close()
  worker.stdin.end()
  await rm(profile, { recursive: true, force: true, maxRetries: 3 })
}
