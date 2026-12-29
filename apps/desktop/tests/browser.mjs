// Extra browser regression for the built frontend. Only the Tauri message
// transport is adapted. Every analysis goes to `sophy worker --stdio`.
import { chromium } from "playwright-core"
import assert from "node:assert/strict"
import { spawn, execFileSync } from "node:child_process"
import { once } from "node:events"
import { createInterface } from "node:readline"
import { writeFile, readFile, mkdir, appendFile, mkdtemp, access } from "node:fs/promises"
import { join, resolve, relative, sep } from "node:path"
import { fileURLToPath } from "node:url"
import { createHash } from "node:crypto"

const project = fileURLToPath(new URL("../../../", import.meta.url))
const dir = fileURLToPath(new URL("../", import.meta.url))
const dist = resolve(dir, "dist")
const exe = resolve(
  process.env.SOPHY || join(project, "bin", process.platform === "win32" ? "sophy.exe" : "sophy"),
)
const engineDir = resolve(dir, ".local")
await Promise.all([access(exe), access(join(dist, "index.html")), mkdir(engineDir, { recursive: true })])
const folder = await mkdtemp(join(engineDir, "browser-"))
const path = (file) => relative(project, join(folder, file))
const fixture = (name) => "tests/fixtures/inputs/" + name
const hash = (bytes) => createHash("sha256").update(bytes).digest("hex")
const check = {
  controls: {},
  comparisons: [],
  requests: [],
  columnRequests: [],
  maxReplyBytes: 0,
  frontend: hash(await readFile(join(dist, "index.html"))),
  engine: hash(await readFile(exe)),
  tests: [],
  calls: {},
  screenshots: [],
}
const args = process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {}
console.log("Browser test folder", relative(project, folder))
const browser = await chromium.launch(args)
check.browser = browser.version()
const worker = spawn(exe, ["worker", "--stdio"], { cwd: project, stdio: ["pipe", "pipe", "inherit"] })
const lines = createInterface({ input: worker.stdout })[Symbol.asyncIterator]()
const exit = once(worker, "exit")
let last = Promise.resolve()
function send(request) {
  const call = last.then(async () => {
    check.calls[request.op] = (check.calls[request.op] || 0) + 1
    worker.stdin.write(JSON.stringify(request) + "\n")
    const { value } = await lines.next()
    assert.ok(value, "worker stopped")
    const result = JSON.parse(value)
    if (["columns_start", "columns_cancel"].includes(request.op))
      check.columnRequests.push({
        op: request.op,
        id: result.result?.id ?? request.id,
        accepted: result.ok,
      })
    check.maxReplyBytes = Math.max(check.maxReplyBytes, Buffer.byteLength(value))
    if (["start", "snapshot", "render", "cancel"].includes(request.op))
      check.requests.push({
        op: request.op,
        action: request.task?.action,
        mode: request.mode,
        id: result.result?.id ?? request.id,
        sha256: hash(JSON.stringify(request)),
        accepted: result.ok,
      })
    if (!result.ok) throw Error(result.error)
    return result.result
  })
  last = call.catch(() => {})
  return call
}

const page = await browser.newPage({ viewport: { width: 1360, height: 860 } })
const faults = []
page.on("pageerror", (err) => faults.push(err.message))
page.on("console", (msg) => {
  if (msg.type() === "error") faults.push(msg.text())
})
page.setDefaultTimeout(7500)
// The engine processes the real request before this gate delays one IPC
// reply. A newer request can finish first, as can happen over SSH.
let gate
function withholdNextPage(op = "page") {
  let release
  const held = new Promise((resolve) => {
    release = resolve
  })
  const intercepted = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("No " + op + " to withhold")), 7500)
    gate = async () => {
      clearTimeout(timer)
      resolve()
      await held
    }
    gate.op = op
  })
  return { intercepted, release }
}
await page.exposeFunction("realWorker", async (request) => {
  const reply = await send(request)
  if (gate && request.op === gate.op) {
    const intercept = gate
    gate = undefined
    await intercept()
  }
  return reply
})
await page.addInitScript(() => {
  const handlers = []
  const listeners = new Map()
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    transformCallback(f) {
      handlers.push(f)
      return handlers.length - 1
    },
    async invoke(cmd, args) {
      if (cmd === "rpc") return window.realWorker(args.request)
      if (cmd === "plugin:event|listen") {
        listeners.set(args.event, handlers[args.handler])
        return args.handler
      }
      throw Error("Unexpected native operation " + cmd)
    },
  }
  window.dropFiles = (paths) =>
    listeners.get("tauri://drag-drop")({ payload: { position: { x: 0, y: 0 }, paths } })
})
await page.route("**/*", async (route) => {
  const url = new URL(route.request().url())
  if (url.origin !== "https://sophy.test") return route.abort()
  const path = resolve(dist, "." + (url.pathname === "/" ? "/index.html" : url.pathname))
  if (!path.startsWith(dist + sep)) return route.abort()
  await route.fulfill({ path })
})
const click = (name) => page.getByRole("button", { name, exact: true }).click()
const nav = (name) => page.getByRole("navigation").getByRole("button", { name, exact: true }).click()
const wait = (fn, arg) => page.waitForFunction(fn, arg, { timeout: 7500 })
const field = (name, value) =>
  wait(
    ([n, v]) =>
      Array.from(document.querySelectorAll('[data-field="' + n + '"]')).some(
        (x) => x.textContent.trim() === v,
      ),
    [name, String(value)],
  )
const table = (name) => page.getByRole("table", { name, exact: true }).waitFor()
const shot = async (name) => {
  const bytes = await page.screenshot({ path: join(folder, name + ".png"), animations: "disabled" })
  check.screenshots.push({ name, sha256: hash(bytes), size: page.viewportSize() })
}
const step = (name) => {
  check.tests.push(name)
  console.log("OK", name)
}
const drop = (paths) => page.evaluate((p) => window.dropFiles(p), paths)
const switchView = async (name, value) => page.getByLabel(name, { exact: true }).selectOption(value)
const jump = async (pageNumber, label = "Result page") => {
  const input = page.getByLabel(label, { exact: true })
  await input.fill(String(pageNumber))
  await input.press("Enter")
}
const visibleRecords = async (name) =>
  page
    .getByRole("table", { name, exact: true })
    .locator("tbody tr")
    .evaluateAll((items) =>
      items.map((row) =>
        Object.fromEntries(
          [...row.querySelectorAll("[data-field]")].map((field) => [field.dataset.field, field.title]),
        ),
      ),
    )
const freshProject = async () => {
  await page.keyboard.press("Control+n")
  await click("Create project")
  await page.getByText("Posterior workspace", { exact: true }).waitFor()
}
const wideLog = (width) => {
  const columns = Array.from({ length: width }, (_, i) => "param." + String(i).padStart(3, "0"))
  const lines = [["state", ...columns].join("\t")]
  for (let row = 0; row < 120; row++) {
    lines.push([row, ...columns.map((_, i) => row + i)].join("\t"))
  }
  return lines.join("\n") + "\n"
}
const longTreeTrace = async (n) => {
  const source = (await readFile(join(project, fixture("part1.trees")), "utf8")).split(/\r?\n/)
  const examples = source.filter((line) => line.startsWith("tree STATE_")).map((line) => line.split(" = ")[1])
  const rows = Array.from(
    { length: n },
    (_, i) => "tree STATE_" + i * 1000 + " = " + examples[i % examples.length],
  )
  return [...source.slice(0, 3), ...rows, "End;", ""].join("\n")
}
const broadPosterior = (n) => {
  const branches = Array.from({ length: n }, (_, i) => "tip" + String(i).padStart(5, "0") + ":1").join(",")
  const sample = " = [&R] (" + branches + ");"
  return ["#NEXUS", "Begin trees;", "tree STATE_0" + sample, "tree STATE_1000" + sample, "End;", ""].join(
    "\n",
  )
}
const emulatedLog = (n) => {
  const data = ["state\tnumMuts\tlikelihood_really_logG\trootHeight\tpopulationSize\trate"]
  for (let i = 0; i < n; i++)
    data.push(
      [
        i * 1000,
        67580 + (i % 21),
        -300 - Math.sin(i / 11),
        2.1 + i / n,
        500 + (i % 50),
        0.01 + (i % 17) * 0.001,
      ].join("\t"),
    )
  return data.join("\n") + "\n"
}
const controls = async (a, includeOutputs = true) => {
  const names = async (root) =>
    root.locator("[data-option]").evaluateAll((items) => items.map((i) => i.dataset.option))
  const found = new Set(await names(page))
  await click("All options")
  const dialog = page.getByRole("dialog")
  await dialog.waitFor()
  for (const key of await names(dialog)) found.add(key)
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click()
  if (includeOutputs) {
    await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
    await dialog.waitFor()
    for (const key of await names(dialog)) found.add(key)
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click()
  }
  check.controls[a] = [...found].sort()
}
const input = path("synthetic.log")
const second = path("another.log")
const paths = [input, second]
try {
  await writeFile(join(project, input), emulatedLog(1000))
  await writeFile(join(project, second), emulatedLog(910))
  await page.goto("https://sophy.test")
  await page.getByText("Ready", { exact: true }).waitFor()
  await shot("dashboard")
  await click("CLI request")
  for (const [compat, median, hpd95] of [
    ["beastx", 2, [1, 100]],
    ["beast2", 3, [1, 3]],
  ]) {
    await page.getByTestId("request-json").fill(
      JSON.stringify({
        action: "analyse",
        inputs: [fixture("stats4.log")],
        compat,
        burnin: { percent: 0 },
        output: path("SHOULD-NOT-BE-WRITTEN.json"),
        options: { pdf: path("SHOULD-NOT-BE-WRITTEN.pdf") },
      }),
    )
    await click("Preview request")
    const raw = page.getByTestId("request-result")
    await wait(() =>
      document.querySelector('[data-testid="request-result"]')?.textContent.includes('"median"'),
    )
    const result = JSON.parse(await raw.innerText())
    assert.equal(result[0].median, median)
    assert.deepEqual(result[0].hpd95, hpd95)
    await click("Edit request")
  }
  await click("Done")
  for (const ext of ["json", "pdf"])
    await assert.rejects(access(join(folder, "SHOULD-NOT-BE-WRITTEN." + ext)), { code: "ENOENT" })
  step("read-only paste and replay of both compatibility configurations")
  await click("Enter paths")
  await page.getByLabel("File paths").fill(path("missing.log"))
  await click("Import")
  await page.getByRole("alert").waitFor()
  await click("Remove missing.log")
  await nav("Dashboard")
  await click("Enter paths")
  await page.getByLabel("File paths").fill(paths.join("\n"))
  await click("Import")
  await field("count", 900)
  await field("count", 819)
  await page.getByTestId("plot").locator("canvas").first().waitFor()
  await shot("traces")
  const compare = async (burn) => {
    const cmd = [
      "trace",
      "--panel",
      "trace",
      "--column",
      "numMuts",
      "--burnin-percent",
      String(burn),
      "--preview-width",
      "1200",
      ...paths,
    ]
    const output = execFileSync(exe, cmd, { cwd: project, encoding: "utf8" })
    const expected = JSON.parse(output)
    const fields = await page
      .locator("tbody tr")
      .evaluateAll((list) =>
        list.map((row) =>
          Object.fromEntries(
            [...row.querySelectorAll("td[data-field]")].map((cell) => [cell.dataset.field, cell.title]),
          ),
        ),
      )
    assert.equal(fields.length, expected.length)
    check.comparisons.push({ cmd, sha256: hash(output), fields })
    for (const [i, row] of expected.entries()) {
      for (const key of ["retained", "mean", "ess", "count", "hpd95", "first_state", "last_state"]) {
        const value = Array.isArray(row[key]) ? row[key].join(" – ") : String(row[key])
        assert.equal(fields[i][key], value, key + " in chain " + (i + 1))
      }
    }
  }
  await compare(10)
  await controls("trace")
  await page.locator(".source").last().getByRole("button", { name: "Override chain burn-in" }).click()
  await page.getByLabel("Burn-in unit").first().selectOption("samples")
  await page.getByTestId("chain-burn-in").fill("5")
  await field("count", 905)
  await page.getByLabel("Burn-in unit").first().selectOption("")
  await field("count", 819)
  await page.locator(".source").last().getByRole("button", { name: "Override chain burn-in" }).click()
  await page.getByTestId("plot").hover()
  await page.mouse.wheel(0, -300)
  await click("Reset chart zoom")
  step("missing-input recovery, per-chain burn-in and zoom controls")
  for (const v of ["24", "53", "0", "12"]) await page.getByTestId("burn-in").fill(v)
  await page.getByTestId("burn-in").fill("20")
  await field("count", 800)
  await compare(20)
  step("two chains and exact CLI statistics at different burn-ins")
  await page.getByLabel("Use equal chain prefixes").check()
  await wait(() => Number(document.querySelector("[data-field=rhat]")?.title) > 0)
  await page.locator(".param-name", { hasText: "rootHeight" }).click()
  await field("column", "rootHeight")
  await page.getByRole("checkbox", { name: "Include rate" }).click()
  await field("column", "rate")
  await page.getByLabel("Separate axes").check()
  await wait(() => document.querySelectorAll('[data-testid="plot"] canvas').length >= 2)
  await click("Dark theme")
  await shot("multi")
  await click("Publication preview")
  await wait(() => (document.querySelector(".figure img")?.naturalWidth || 0) > 0)
  await shot("vector")
  await click("Interactive result")
  await field("count", 800)
  await click("All options")
  await page.getByLabel("Filter options").fill("--common-prefix")
  await page.getByRole("dialog").getByText("--common-prefix").waitFor()
  await shot("options")
  await click("Apply options")
  await click("CLI request")
  const task = JSON.parse(await page.getByLabel("CLI request").filter({ visible: true }).last().inputValue())
  assert.equal(task.options["common-prefix"], "true")
  await click("Done")
  step("column selection, equal prefixes, chart and vector previews, options and replay config")
  await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
  const before = hash(await readFile(join(project, input)))
  await page.getByLabel("Primary output", { exact: true }).fill(input)
  await click("Write files")
  await page.getByRole("dialog").getByRole("alert").waitFor()
  assert.equal(hash(await readFile(join(project, input))), before)
  await page.getByLabel("Primary output", { exact: true }).fill("")
  const svg = path("trace.svg")
  await page.getByLabel("PDF", { exact: true }).fill(path("trace.pdf"))
  await page.getByLabel("Panel data", { exact: true }).fill(path("trace.tsv"))
  await page.getByLabel("SVG", { exact: true }).fill(svg)
  await click("Write files")
  await page.getByRole("dialog").getByText("Export complete").waitFor()
  await click("Done")
  assert.match(await readFile(join(project, svg), "utf8"), /<svg\b/)
  assert.equal((await readFile(join(folder, "trace.pdf"))).subarray(0, 5).toString(), "%PDF-")
  assert.match(await readFile(join(folder, "trace.tsv"), "utf8"), /panel\t/)
  step("source protection and simultaneous SVG, PDF, full table export")
  await nav("Estimates")
  await field("column", "populationSize")
  await shot("estimates")
  await controls("analyse")
  await nav("Distributions")
  await field("column", "rootHeight")
  await switchView("Distribution", "scatter")
  await field("column", "rate")
  await shot("scatter")
  await nav("Diagnostics")
  await page.getByLabel("Detail table").waitFor()
  await switchView("Detail table", "acf")
  await field("lag", 0)
  await shot("diagnostics")
  await page.getByRole("combobox", { name: "Diagnostics", exact: true }).selectOption("diagnostics")
  await page.getByLabel("Diagnostic interval in states").fill("200000")
  await click("Plot convergence")
  await field("column", "rootHeight")
  await switchView("Detail table", "diagnostic_series")
  await table("Diagnostic history")
  assert.match(await page.getByTestId("plot").first().getAttribute("aria-label"), /Across chains/)
  const history = await visibleRecords("Diagnostic history")
  assert.ok(history.some((row) => Number.isFinite(Number(row["diagnostics.rhat"]))))
  await shot("convergence")
  await nav("Demography")
  await table("History")
  await shot("history")
  await controls("demography")
  await switchView("History table", "0")
  await table("Grid")
  step("estimates, distributions, diagnostics and demographic grids")
  await click("Choose models")
  const model = page.getByRole("dialog")
  await model.getByRole("checkbox", { name: "exponential", exact: true }).check()
  await model.getByRole("checkbox", { name: "time-density", exact: true }).check()
  await model.getByRole("checkbox", { name: "Temporal overlay on a shared time grid" }).check()
  for (const [role, column] of [
    ["n0", "populationSize"],
    ["rate", "rate"],
    ["density-column", "rootHeight"],
  ]) {
    await model.getByLabel("Bind " + role, { exact: true }).focus()
    await model.getByRole("button", { name: column, exact: true }).click()
    assert.equal(await model.getByLabel("Bind " + role, { exact: true }).inputValue(), column)
  }
  assert.ok((await model.getByRole("button", { name: "rootHeight", exact: true }).boundingBox()).height < 40)
  await shot("models")
  await click("Apply models")
  await field("model", "exponential")
  await field("model", "time-density")
  await field("unit", "probability/time")
  await shot("temporal")
  await click("CLI request")
  const temporal = JSON.parse(await page.getByTestId("request-json").inputValue())
  assert.equal(temporal.options.model, "temporal")
  assert.equal(temporal.options.overlay, "constant,exponential,time-density")
  assert.equal(temporal.options.map, "n0=populationSize,rate=rate")
  assert.equal(temporal.options["density-column"], "rootHeight")
  await click("Done")
  step("temporal model selection, log bindings, mixed units and config parity")
  await nav("Combine")
  await table("Selection")
  await click("Mappings")
  await table("Mapping")
  await shot("combine")
  await controls("combine")
  await nav("Trees")
  await drop([fixture("part1.trees"), fixture("part2.trees")])
  await field("support", "0.6")
  await shot("trees")
  await click("Plot support")
  await page.getByTestId("plot").locator("canvas").first().waitFor()
  await shot("clade-support")
  await click("Reset support zoom")
  await click("Plot support")
  await controls("annotate")
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await page.getByRole("alert").waitFor()
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await field("support", "0.6")
  await page.getByRole("switch", { name: "External" }).click()
  await field("support", "0.6")
  await page.getByRole("switch", { name: "External" }).click()
  await field("support", "0.6")
  step("fixed topology mismatch rejection and external recovery")
  await switchView("Tree analysis", "treetrace")
  await table("Tree chain")
  await field("pairs", 10)
  await shot("tree-trace")
  await switchView("Topology detail", "lags")
  await switchView("Topology chain", "1")
  await field("rho", "0.25")
  await field("lag_squares", 16)
  await switchView("Topology detail", "distances")
  await field("symmetric_rf", 4)
  await field("x_one_sided_rf", 2)
  await switchView("Topology detail", "between")
  await field("pairs", 6)
  await switchView("Topology detail", "clades")
  await field("max_difference", "0.166667")
  await switchView("Topology detail", "chains")
  await controls("treetrace")
  step("combine preview, translated clade support and tree distances")
  await nav("Monitor")
  await field("complete", 1000)
  await click("Pause")
  await appendFile(join(project, input), "1000000\t67580\t-300\t3.0\t504\t0.03\n")
  await field("complete", 1000)
  await shot("paused")
  await click("Resume")
  await field("complete", 1001)
  await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
  const target = path("snapshot.json")
  await appendFile(join(project, input), "1001000\t67585\t-301\t3.1\t508\t0.04\n")
  await page.getByLabel("Primary output", { exact: true }).fill(target)
  await shot("snapshot")
  await click("Write files")
  await page.getByRole("dialog").getByText("Export complete").waitFor()
  await click("Done")
  const snapshot = JSON.parse(await readFile(join(project, target), "utf8"))
  assert.equal(snapshot.chains[0].complete, 1001)
  step("monitor pause, resume and verified static export")
  await field("complete", 1002)
  const lastWatch = check.requests.findLast((request) => request.mode === "watch" && request.accepted)
  await page.getByRole("status").getByRole("button", { name: "Cancel", exact: true }).click()
  await page.getByText("Cancelled", { exact: true }).waitFor()
  await last
  assert.ok(check.requests.some((r) => r.op === "cancel" && r.id === lastWatch.id && r.accepted))
  await click("Reload inputs")
  await field("complete", 1002)
  await switchView("Monitor mode", "snapshot")
  await field("complete", 1002)
  step("cancellation by job ID and live recovery without stale samples")
  await controls("monitor")
  const service = await send({ op: "catalog" })
  for (const group of [
    ["trace", "analyse", "demography"],
    ["combine"],
    ["monitor"],
    ["annotate", "treetrace"],
  ]) {
    const expected = new Set(group.flatMap((a) => service.actions[a].map((s) => s.name)))
    const exposed = new Set(group.flatMap((a) => check.controls[a]))
    assert.deepEqual(
      [...expected].filter((name) => !exposed.has(name)),
      [],
      "missing controls: " + group.join("/"),
    )
  }
  step("all shared Rust option families reachable in action forms or export controls")
  await nav("Settings")
  await shot("settings")
  await nav("Traces")
  await field("column", "rate")
  await page.setViewportSize({ width: 800, height: 550 })
  await click("Toggle properties")
  await shot("narrow")
  step("minimum window")
  await page.setViewportSize({ width: 1360, height: 860 })
  await freshProject()
  const wide = path("wide.log")
  await writeFile(join(project, wide), wideLog(260))
  await drop([wide])
  await field("column", "param.000")
  const parameters = page.getByLabel("Parameter list")
  const option = (name) => parameters.getByRole("button", { name, exact: true })
  const next = parameters.getByRole("button", { name: "Next page", exact: true })
  assert.equal(await parameters.locator(".param-name").count(), 100)
  const search = parameters.getByLabel("Filter parameters")
  const delayed = withholdNextPage("columns_poll")
  await search.fill("param.125")
  await delayed.intercepted
  const readId = check.columnRequests.at(-1).id
  assert.ok(await search.isEnabled())
  await parameters.getByRole("progressbar", { name: "Column query progress" }).waitFor()
  await click("Cancel column query")
  await click("Retry column query")
  await option("param.125").waitFor()
  delayed.release()
  assert.ok(check.columnRequests.some((r) => r.id === readId && r.op === "columns_cancel" && r.accepted))
  const oldSearch = withholdNextPage("columns_poll")
  await search.fill("param.150")
  await oldSearch.intercepted
  await search.fill("param.167")
  await option("param.167").waitFor()
  oldSearch.release()
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
  assert.deepEqual(await parameters.locator(".param-name").allTextContents(), ["param.167"])
  await search.clear()
  await option("param.000").waitFor()
  assert.ok(!check.calls.columns)
  step("cancellable column queries, retry and stale search replies")
  await next.click()
  await option("param.100").waitFor()
  await parameters.getByRole("checkbox", { name: "Include param.100", exact: true }).click()
  await next.click()
  await option("param.200").waitFor()
  assert.equal(await parameters.locator(".param-name").count(), 60)
  await parameters.getByRole("checkbox", { name: "Include param.200", exact: true }).click()
  await field("column", "param.000")
  await field("column", "param.100")
  await field("column", "param.200")
  await jump(2, "Parameter page")
  await option("param.100").waitFor()
  assert.equal(
    await parameters
      .getByRole("checkbox", { name: "Include param.100", exact: true })
      .getAttribute("aria-checked"),
    "true",
  )
  await click("Keep first")
  await field("column", "param.000")
  await page.keyboard.press("Control+f")
  await wait(() => document.activeElement?.getAttribute("aria-label") === "Filter parameters")
  await page.keyboard.type("param.20")
  await wait(() => document.querySelectorAll(".param-name").length === 10)
  await page.keyboard.press("ArrowDown")
  await page.keyboard.press("ArrowDown")
  await page.keyboard.press("Enter")
  await field("column", "param.201")
  await page.keyboard.press("ArrowDown")
  await page.keyboard.press("Shift+Enter")
  await field("column", "param.202")
  await field("column", "param.201")
  await shot("parameters")
  step("260-column header pagination, keyboard search and multi-selection")
  const held = withholdNextPage()
  await option("param.203").click()
  await held.intercepted
  await option("param.204").click()
  await field("column", "param.204")
  held.release()
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
  assert.equal(await page.locator("td[data-field=column]").first().textContent(), "param.204")
  const started = check.requests.length
  check.selectionFramesMs = await page.evaluate(async () => {
    const list = [...document.querySelectorAll(".param-name")]
    const times = []
    for (let i = 0; i < 40; i++) {
      const button = list[i % list.length]
      const start = performance.now()
      button.click()
      await new Promise(requestAnimationFrame)
      if (button.parentElement.dataset.selected !== "true") throw Error("Selection not painted")
      times.push(performance.now() - start)
    }
    return times
  })
  await field("column", "param.209")
  check.rapidSelectionRequests = check.requests.slice(started)
  const filter = page.getByLabel("Filter parameters")
  await filter.fill("param.241")
  await filter.press("Enter")
  await field("column", "param.241")
  await filter.fill("param.20")
  await option("param.205").waitFor()
  await nav("Estimates")
  await field("column", "param.000")
  await page.locator(".analysis .tools").getByRole("button", { name: "Next page" }).click()
  await wait(
    () =>
      document.querySelector("td[data-field=column]")?.textContent !== "param.000" &&
      !!document.querySelector("td[data-field=column]"),
  )
  await shot("result-page")
  await option("param.205").click()
  await field("column", "param.205")
  assert.equal(await page.locator("td[data-field=column]").count(), 1)
  assert.equal(await page.getByLabel("All parameters", { exact: true }).isChecked(), false)
  step("late result rejection, rapid parameter changes and Rust result paging")
  await freshProject()
  const treeFile = path("fixed.trees")
  const trees = (await readFile(join(project, fixture("part1.trees")), "utf8")).replace(
    /^tree STATE_2000.*\r?\n/m,
    "",
  )
  await writeFile(join(project, treeFile), trees)
  await drop([treeFile])
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await page.getByText("Fixed topology verified").waitFor()
  await field("total", 2)
  await shot("fixed")
  step("verified fixed topology with reordered siblings")
  await freshProject()
  const longFile = path("long.trees")
  await writeFile(join(project, longFile), await longTreeTrace(1700))
  const treeCommand = ["treetrace", "--burnin-percent", "10", longFile]
  const treeJson = execFileSync(exe, treeCommand, { cwd: project, encoding: "utf8" })
  const reference = JSON.parse(treeJson).chains[0]
  check.topology = { cmd: treeCommand, sha256: hash(treeJson), checks: [] }
  await drop([longFile])
  await switchView("Tree analysis", "treetrace")
  await field("samples", reference.samples)
  await switchView("Topology detail", "lags")
  await switchView("Topology chain", "1")
  await page.locator(".slice summary").waitFor()
  for (const outer of [3, 1, Math.ceil(reference.samples / 256)]) {
    const offset = (outer - 1) * 256
    await switchView("Topology detail", "lags")
    await jump(outer)
    await field("lag", offset)
    const lags = await visibleRecords("Tree lag")
    assert.ok(lags.length >= 1 && lags.length <= 80)
    for (const [i, row] of lags.entries()) {
      assert.equal(row.lag, String(offset + i))
      assert.equal(row.rho, String(reference.rho[offset + i]))
      assert.equal(row.lag_squares, String(reference.lag_squares[offset + i]))
      assert.equal(row.pairs, String(reference.lag_pairs[offset + i]))
    }
    if (outer === 3) await shot("tree-lags")
    await switchView("Topology detail", "distances")
    await switchView("RF metric", "x_one_sided_rf")
    await field("state", reference.distance_trace[offset].source.state)
    const distances = await visibleRecords("RF distance")
    assert.equal(distances.length, lags.length)
    for (const [i, row] of distances.entries()) {
      const expected = reference.distance_trace[offset + i]
      assert.equal(row.index, String(expected.source.index))
      assert.equal(row.state, String(expected.source.state))
      assert.equal(row.symmetric_rf, String(expected.symmetric_rf))
      assert.equal(row.x_one_sided_rf, String(expected.x_one_sided_rf))
    }
    assert.equal(await page.getByLabel("Topology chain").inputValue(), "1")
    check.topology.checks.push({ offset, records: lags.length, lag: lags[0], distance: distances[0] })
    if (outer === 3) {
      await jump(3, "Table page")
      await field("state", reference.distance_trace[offset + 160].source.state)
      await shot("distance-page")
    }
  }
  step("paged tree ACF, lag sums and both RF distances exactly match the CLI")
  await freshProject()
  const broadFile = path("broad.trees")
  await writeFile(join(project, broadFile), broadPosterior(2500))
  await drop([broadFile])
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await page.getByRole("switch", { name: "Compact clades" }).click()
  await page.getByText("Fixed topology verified").waitFor()
  await page.getByLabel("Result page", { exact: true }).waitFor()
  const firstNode = page.locator("td[data-field=id]").first()
  const node1 = await firstNode.getAttribute("title")
  await click("Pin node " + node1)
  await jump(3)
  await wait(
    (id) =>
      document.querySelector("td[data-field=id]")?.title !== id &&
      !!document.querySelector("td[data-field=id]"),
    node1,
  )
  const node2 = await firstNode.getAttribute("title")
  await click("Pin node " + node2)
  await click("Compare pinned (2)")
  const pinned = await visibleRecords("Pinned node")
  assert.deepEqual(
    pinned.map((row) => [row.id, row.page]),
    [
      [node1, "1"],
      [node2, "3"],
    ],
  )
  await shot("pinned")
  await click("Inspect Pinned node row 1")
  const detail = page.getByRole("dialog").locator(".source-code")
  assert.equal(String(JSON.parse(await detail.innerText()).id), node1)
  await page.keyboard.press("Escape")
  await click("All nodes")
  assert.equal(await firstNode.getAttribute("title"), node1)
  step("2,500-tip fixed tree with cross-page clade comparison and exact node recovery")
  assert.deepEqual(faults, [])
  check.status = "PASS"
} catch (err) {
  await shot("failure")
  console.error("visible error", await page.locator(".alert").allTextContents())
  check.status = "FAIL"
  check.faults = faults
  throw err
} finally {
  await browser.close()
  worker.stdin.end()
  await exit
  await writeFile(join(folder, "report.json"), JSON.stringify(check, null, 2) + "\n")
}
