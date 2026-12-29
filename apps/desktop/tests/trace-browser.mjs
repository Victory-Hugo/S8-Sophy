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
import { access, mkdir, mkdtemp, writeFile } from "node:fs/promises"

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
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM })
const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, colorScheme: "dark" })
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
await page.exposeFunction("realWorker", async (request) => {
  const call = last.then(() => send(request))
  last = call.catch(() => {})
  const reply = await call
  if (request.op === "page" && !request.channel && reply?.data?.[0]?.workspace) {
    if (request.index === 0) {
      latestId = request.id
      latest = [...reply.data]
    } else if (request.id === latestId) latest.push(...reply.data)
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
  await page.locator("#trace").waitFor()
}
const appearance = (theme) => page.getByLabel("Appearance").selectOption(theme)
const compat = async (method) => {
  await click("Toggle properties")
  await page.getByLabel("Compatibility", { exact: true }).selectOption(method)
  await click("Close properties")
}
const value = (v) => (v == null ? "Unavailable" : Array.isArray(v) ? v.join(" – ") : String(v))
const ready = async (column, count = 1) => {
  await wait(
    ({ column, count }) =>
      document.querySelector("#traceHeading")?.title === column &&
      document.querySelector(".sp-board")?.getAttribute("aria-busy") === "false" &&
      document.querySelectorAll("#rows tr").length === count &&
      !!document.querySelector("#mean"),
    { column, count },
  )
  await page.locator(".ice-trace-row").first().waitFor()
  assert.equal(latest[0].column, column)
  assert.equal(latest.length, count)
  const expected = latest[0].workspace.summary
  for (const [id, key] of [
    ["mean", "mean"],
    ["hpd", "hpd95"],
    ["essValue", "ess"],
    ["rhatValue", "rhat"],
  ]) {
    assert.equal(await attr("#" + id, "data-value"), value(expected[key]), key)
  }
  const fields = await page
    .locator("#rows tr")
    .evaluateAll((rows) =>
      rows.map((row) =>
        Object.fromEntries(
          [...row.querySelectorAll("[data-field]")].map((td) => [td.dataset.field, td.dataset.value]),
        ),
      ),
    )
  for (const [i, row] of latest.entries()) {
    for (const [key, v] of Object.entries(fields[i])) assert.equal(v, value(row[key]), key)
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
  await page.locator("[data-split=params]").focus()
  await page.keyboard.press("ArrowRight")
  await draw()
  await page.keyboard.press("Enter")
  for (let i = 0; i < 10; i++) await detail()
  assert.equal(await attr("#analysis", "data-detail"), "open")
  step("keyboard selection, panel reset and ten detail switches")
  const delayed = withhold("page")
  await page.locator(".sp-param[data-column=clockRate]").click()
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
  await page.getByRole("button", { name: "p.243", exact: true }).click()
  await ready("p.243")
  await click("Clear search")
  const chosen = page.locator(".sp-param[aria-pressed=true]")
  await chosen.waitFor()
  assert.equal(await chosen.getAttribute("data-column"), "p.243")
  assert.ok(
    await chosen.evaluate((el) => {
      const list = el.parentElement.getBoundingClientRect(),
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
    await viewport.evaluate((el) => (el.scrollTop = el.scrollHeight))
    await wait((n) => document.querySelector(".ice-trace-row[data-slot-id='" + n + "']"), count)
    const rendered = await page.locator(".ice-trace-row").count()
    const axis = await page.locator(".ice-axis").boundingBox()
    assert.ok(axis.y + axis.height <= page.viewportSize().height, "state axis stays in view")
    assert.ok(rendered <= 10, "offscreen chains excluded")
    await shot("chains-" + count)
  }
  step("fixed axis and virtual scrolling through 2, 8 and 32 actual chain files")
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
}
