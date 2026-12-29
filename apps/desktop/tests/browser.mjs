// Extra browser regression for the built frontend. Adapt native Tauri IPC,
// drag events and an empty host recent list. All analyses run in the Rust worker.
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
  layouts: [],
  workspaceRequests: [],
  monitorSnapshots: [],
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
    if (result.ok && request.op === "start" && request.task.action === "trace")
      for (const name of [
        "workspace",
        "workspace-index",
        "workspace-columns",
        "workspace-range",
        "pool-marginals",
        "plot-slots",
        "plot-columns",
      ])
        if (
          name === "plot-columns"
            ? /^\d+\/\d+$/.test(request.task.options?.[name])
            : name === "plot-slots"
              ? /^\d+(,\d+)*$/.test(request.task.options?.[name])
              : name === "workspace-range"
                ? /^-?\d+\.\.-?\d+$/.test(request.task.options?.[name])
                : request.task.options?.[name] === "true"
        )
          check.workspaceRequests.push({
            name,
            channel: request.channel ?? 0,
            columns: request.task.columns.length,
          })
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
        channel: request.channel ?? 0,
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
  if (request.op === "recent_list") return []
  const reply = await send(request)
  if (gate && request.op === gate.op && !request.channel) {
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
      if (cmd === "plugin:event|unlisten") {
        listeners.delete(args.event)
        return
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
const nav = async (name) => {
  if (name === "Distributions" || name === "Diagnostics") {
    await nav("Traces")
    if (await page.getByRole("button", { name: "Interactive result", exact: true }).count())
      await click("Interactive result")
    await page.getByLabel("Advanced analysis", { exact: true }).selectOption(name)
  } else {
    await page
      .locator(name === "Dashboard" ? ".sp-brand[data-screen=Dashboard]" : "nav [data-screen=" + name + "]")
      .click()
  }
  await page.locator(".sp-app[data-screen-active=" + name + "]").waitFor()
}
const traceTab = async (name) => {
  await page.locator("[role=tab][data-tracer-tab=" + name + "]").click()
  await page.locator("#trace[data-ready=true][data-tab=" + name + "]").waitFor()
}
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
const review = page.getByRole("dialog", { name: "Review files" })
const confirm = async (paths) => {
  await review.waitFor()
  await review.locator("article").last().waitFor()
  assert.equal(await review.locator("article").count(), paths.length)
  assert.deepEqual(
    await review.locator("article strong").evaluateAll((items) => items.map((item) => item.title)),
    paths,
  )
  assert.equal(await review.getByRole("alert").count(), 0)
  await click("Import files")
  await review.waitFor({ state: "hidden" })
}
const drop = async (paths) => {
  await page.evaluate((p) => window.dropFiles(p), paths)
  await confirm(paths)
}
const requestDialog = () => page.keyboard.press("Control+j")
const layout = async (name, selector, width, height) => {
  await page.setViewportSize({ width, height })
  const root = page.locator(selector)
  await root.waitFor()
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
  const sizes = await root.evaluate((el) => ({
    viewport: document.documentElement.clientWidth,
    document: document.documentElement.scrollWidth,
    client: el.clientWidth,
    content: el.scrollWidth,
  }))
  check.layouts.push({ name, width, height, ...sizes })
  await shot(name)
  assert.ok(
    sizes.client > 0 && sizes.content <= sizes.client + 1 && sizes.document <= sizes.viewport + 1,
    name + " overflows: " + JSON.stringify(sizes),
  )
}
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
  await page.getByRole("heading", { name: "Recent projects" }).waitFor()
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
  const hidden = !(await page.getByTestId("inspector").isVisible())
  if (hidden) await click("Toggle properties")
  const found = new Set(await names(page))
  await click("All options")
  const dialog = page.getByRole("dialog")
  await dialog.waitFor()
  for (const key of await names(dialog)) found.add(key)
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click()
  if (hidden) await click("Toggle properties")
  if (includeOutputs) {
    await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
    await dialog.waitFor()
    for (const key of await names(dialog)) found.add(key)
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click()
  }
  // Verify workspace-managed options through accepted requests on both
  // channels. None should be editable as an arbitrary text field.
  if (a === "trace") {
    for (const [name, channel] of [
      ["workspace", 0],
      ["workspace-index", 1],
      ["workspace-columns", 0],
      ["workspace-range", 0],
      ["pool-marginals", 0],
      ["plot-slots", 0],
      ["plot-columns", 0],
    ]) {
      assert.ok(
        check.workspaceRequests.some((r) => r.name === name && r.channel === channel && r.columns > 0),
        name,
      )
      found.add(name)
    }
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
  assert.deepEqual(
    await page
      .locator("nav [data-screen]")
      .evaluateAll((nodes) => nodes.map((n) => n.getAttribute("aria-label"))),
    ["LogCombiner", "Tracer", "TreeAnnotator", "LogAnalyzer", "Live Monitor", "Demography", "Settings"],
  )
  await layout("dashboard-narrow", ".sp-home", 640, 560)
  const picker = page.getByRole("button", { name: "Project menu" })
  await picker.press("Enter")
  await page.getByLabel("Project commands").waitFor()
  await page.keyboard.press("Escape")
  assert.equal(await picker.evaluate((el) => document.activeElement === el), true)
  await click("Search projects")
  await page.getByLabel("Filter recent projects").fill("unknown")
  await click("Search projects")
  await layout("dashboard", ".sp-home", 1360, 860)
  await click("View live monitor")
  await page.locator("#live").waitFor()
  await nav("Dashboard")
  step("responsive Home, project menu keyboard dismissal, search and empty Live")
  await requestDialog()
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
  await review.getByRole("alert").waitFor()
  assert.equal(await page.getByLabel("File type 1").inputValue(), "skip")
  assert.equal(await review.getByRole("button", { name: "Import files" }).isDisabled(), true)
  await shot("missing")
  // A manual type override keeps the underlying engine error reachable.
  await switchView("File type 1", "logs")
  await click("Import files")
  await page.getByRole("alert").first().waitFor()
  await click("Toggle properties")
  await click("Remove missing.log")
  await nav("Dashboard")
  await click("Enter paths")
  await page.getByLabel("File paths").fill(paths.join("\n"))
  await click("Import")
  await review.getByText("5 shared parameters", { exact: false }).waitFor()
  await click("Move file 2 earlier")
  assert.equal(await review.locator("article strong").first().getAttribute("title"), second)
  await click("Move file 1 earlier")
  await confirm(paths)
  await page.locator("#trace[data-tab=estimates][data-ready=true]").waitFor()
  assert.equal(await page.locator("#chart-traces").count(), 0)
  await shot("default-estimates")
  await traceTab("trace")
  const exactField = (key, value) =>
    page
      .locator('#rows [data-field="' + key + '"][data-value="' + value + '"]')
      .first()
      .waitFor()
  await click("Detail")
  await exactField("retained", 900)
  await exactField("retained", 819)
  await page.locator("#chart-traces .ice-trace-row svg").first().waitFor()
  await page.locator("[data-column=numMuts] [data-ess]").first().waitFor()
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
    const readDetail = () =>
      page
        .locator("#rows tr")
        .evaluateAll((list) =>
          list.map((row) =>
            Object.fromEntries(
              [...row.querySelectorAll("td[data-field]")].map((cell) => [
                cell.dataset.field,
                cell.dataset.value ?? cell.textContent,
              ]),
            ),
          ),
        )
    const fields = await readDetail()
    await click("Sampling")
    await exactField("count", expected[0].count)
    const sampling = await readDetail()
    await page.locator("#more").getByRole("button", { name: "Estimates", exact: true }).click()
    assert.equal(sampling.length, expected.length)
    for (const [i, record] of sampling.entries()) Object.assign(fields[i], record)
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
  await click("Toggle properties")
  await page.locator(".source").last().getByRole("button", { name: "Override chain burn-in" }).click()
  await page.getByLabel("Burn-in unit").first().selectOption("samples")
  await page.getByTestId("chain-burn-in").fill("5")
  await exactField("retained", 905)
  await page.getByLabel("Burn-in unit").first().selectOption("")
  await exactField("retained", 819)
  await page.locator(".source").last().getByRole("button", { name: "Override chain burn-in" }).click()
  await click("Close properties")
  await page.locator("[data-zoom-target=traces]").click()
  await page.locator("dialog[open]").waitFor()
  await page.keyboard.press("Escape")
  await click("Toggle properties")
  step("missing-input recovery, per-chain burn-in and zoom controls")
  for (const v of ["24", "53", "0", "12"]) await page.getByTestId("burn-in").fill(v)
  await page.getByTestId("burn-in").fill("20")
  await exactField("retained", 800)
  await click("Close properties")
  await compare(20)
  step("two chains and exact CLI statistics at different burn-ins")
  await click("State range")
  await page.getByLabel("First state", { exact: true }).fill("250000")
  await page.getByLabel("Last state", { exact: true }).fill("550000")
  await click("Zoom")
  await page.locator("#trace[data-ready=true] [aria-label='Reset zoom']").waitFor()
  await compare(20)
  await click("Reset zoom")
  const row = (name) => page.locator(".sp-param[data-column=" + name + "]")
  await row("rootHeight").click()
  await row("rate").click({ modifiers: ["Control"] })
  await page.locator("#trace[data-ready=true] .tracer-multi").waitFor()
  await shot("multiple-traces")
  await traceTab("marginal")
  await shot("multiple-marginals")
  await traceTab("joint")
  await shot("joint")
  await traceTab("estimates")
  await page.locator("#estimateComparison").waitFor()
  await shot("comparison")
  await row("numMuts").click()
  await traceTab("trace")
  await exactField("retained", 800)
  step("shared Tracer selection across all four tabs and unchanged statistics after zoom")
  await click("Toggle properties")
  await page.getByLabel("Use equal chain prefixes").check()
  await click("Close properties")
  await wait(() => Number(document.querySelector("#rhatValue")?.dataset.value) > 0)
  await nav("Distributions")
  await switchView("Distribution", "trace")
  await field("column", "numMuts")
  await page.getByTestId("plot").first().hover()
  await page.mouse.wheel(0, -300)
  await click("Reset chart zoom")
  await page.locator(".param-name", { hasText: "rootHeight" }).click()
  await field("column", "rootHeight")
  await page.getByRole("checkbox", { name: "Include rate" }).click()
  await field("column", "rate")
  await page.getByLabel("Separate axes").check()
  await wait(() => document.querySelectorAll('[data-testid="plot"] canvas').length >= 2)
  await switchView("Appearance", "dark")
  await controls("trace")
  await shot("multi")
  await click("Publication preview")
  await wait(() => (document.querySelector(".figure img")?.naturalWidth || 0) > 0)
  await shot("vector")
  await click("Interactive result")
  await field("count", 800)
  if (!(await page.getByTestId("inspector").isVisible())) await click("Toggle properties")
  await click("All options")
  await page.getByLabel("Filter options").fill("--common-prefix")
  await page.getByRole("dialog").getByText("--common-prefix").waitFor()
  await shot("options")
  await click("Apply options")
  await requestDialog()
  const task = JSON.parse(await page.getByLabel("CLI request").filter({ visible: true }).last().inputValue())
  assert.equal(task.options["common-prefix"], "true")
  await click("Done")
  step("column selection, equal prefixes, chart and vector previews, options and replay config")
  await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
  const formatPicker = page.locator('select[aria-label="Primary format"]')
  if (
    await page.evaluate(() => CSS.supports("appearance:base-select") && CSS.supports("selector(select:open)"))
  ) {
    await formatPicker.click()
    await page.locator('select[aria-label="Primary format"]:open').waitFor({ state: "attached" })
    await page.waitForFunction(() => {
      const format = document.querySelector('select[aria-label="Primary format"]:open')
      if (!format) return false
      const field = format.getBoundingClientRect()
      const item = format.options[0].getBoundingClientRect()
      const panel = format.closest('[role="dialog"]').getBoundingClientRect()
      return (
        item.height > 0 &&
        Math.abs(item.left - field.left) <= 6 &&
        Math.abs(item.top - field.bottom) <= 6 &&
        Math.abs(panel.left + panel.right - innerWidth) <= 2 &&
        Math.abs(panel.top + panel.bottom - innerHeight) <= 2
      )
    })
    await page.keyboard.press("Escape")
    await page.locator('select[aria-label="Primary format"]:open').waitFor({ state: "detached" })
    await page.getByRole("dialog").waitFor()
    await page.keyboard.press("Escape")
    await page.getByRole("dialog").waitFor({ state: "hidden" })
    await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
  }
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
  // Model changes preserve the user's grid tab. Choose the model table
  // explicitly before checking the new overlay metadata.
  await switchView("History table", "-1")
  await field("model", "exponential")
  await field("model", "time-density")
  await field("unit", "probability/time")
  await shot("temporal")
  await requestDialog()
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
  await click("Advanced")
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await page.getByRole("alert").waitFor()
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await field("support", "0.6")
  await page.getByRole("switch", { name: "External" }).click()
  await field("support", "0.6")
  await page.getByRole("switch", { name: "External" }).click()
  await field("support", "0.6")
  step("fixed topology mismatch rejection and external recovery")
  await click("Close properties")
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
  // The empty monitor opened at startup is independent of the analysis tool.
  await drop(paths)
  await click("Details")
  await page.locator(".param-name", { hasText: "rootHeight" }).click()
  await page.getByRole("checkbox", { name: "Include rate", exact: true }).click()
  await click("Live overview")
  const complete = (n) => page.locator('#live [data-complete="' + n + '"]').waitFor()
  await complete(1000)
  await page
    .locator("[data-metric=rhat] .sp-status")
    .filter({ hasText: /unequal chain lengths/i })
    .waitFor()
  await shot("unequal")
  await page.keyboard.press("Control+,")
  await page.getByRole("dialog").locator("[data-option=common-prefix] [role=switch]").click()
  await click("Apply options")
  const trend = (metric) => page.locator("[data-metric=" + metric + "] .live-plot svg")
  const metricValue = (metric) =>
    page.locator("[data-metric=" + metric + "] .live-value [data-value]").getAttribute("data-value")
  await trend("ess_bulk").waitFor()
  await trend("rhat").waitFor()
  await switchView("Progress chain", "2")
  await complete(910)
  await switchView("Progress chain", "1")
  await complete(1000)
  await switchView("Displayed parameter", "rootHeight")
  await switchView("ESS metric", "ess_tail")
  const curve = trend("ess_tail")
  await curve.press("Home")
  const start = await curve.getAttribute("aria-label")
  await curve.press("ArrowRight")
  assert.notEqual(await curve.getAttribute("aria-label"), start)
  await curve.press("End")
  assert.notEqual(await curve.getAttribute("aria-label"), start)
  await curve.press("Escape")
  await switchView("ESS metric", "ess_bulk")
  step("unequal monitor chains, prefix diagnostics, chain switching and keyboard trend inspection")
  await layout("monitor", "#live", 1360, 860)
  await click("Pause updates")
  await appendFile(join(project, input), "1000000\t67580\t-300\t3.0\t504\t0.03\n")
  await layout("monitor-narrow", "#live", 640, 560)
  await complete(1000)
  await page.setViewportSize({ width: 1360, height: 860 })
  await shot("paused")
  await click("Resume updates")
  await complete(1001)
  const bulk = await metricValue("ess_bulk"),
    rhat = await metricValue("rhat")
  assert.ok(Number(bulk) > 0 && Number(rhat) > 0)
  await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
  const target = path("snapshot.json")
  await appendFile(join(project, input), "1001000\t67585\t-301\t3.1\t508\t0.04\n")
  await page.getByLabel("Primary output", { exact: true }).fill(target)
  await shot("snapshot")
  await click("Write files")
  await page.getByRole("dialog").getByText("Export complete").waitFor()
  await click("Done")
  const frameText = await readFile(join(project, target), "utf8")
  const snapshot = JSON.parse(frameText)
  assert.equal(snapshot.chains[0].complete, 1001)
  const shown = snapshot.parameters.find((p) => p.column === "rootHeight")
  assert.equal(bulk, String(shown.diagnostics.ess_bulk))
  assert.equal(rhat, String(shown.diagnostics.rhat))
  check.monitorSnapshots.push({
    channel: 0,
    generation: snapshot.generation,
    complete: snapshot.chains[0].complete,
    bulk,
    rhat,
    sha256: hash(frameText),
  })
  step("monitor pause, resume and verified static export")
  await complete(1002)
  const lastWatch = check.requests.findLast(
    (request) => !request.channel && request.mode === "watch" && request.accepted,
  )
  await click("Stop Monitor chains")
  await click("Keep watching")
  await complete(1002)
  await click("Stop Monitor chains")
  await click("Stop monitoring")
  await page.getByText("Monitor stopped", { exact: true }).waitFor()
  await last
  assert.ok(
    check.requests.some((r) => !r.channel && r.op === "cancel" && r.id === lastWatch.id && r.accepted),
  )
  await click("Reconnect")
  await complete(1002)
  const pinnedPath = path("incoming.log")
  await click("Add task")
  await page.getByLabel("Task name").fill("Current files")
  await click("Start monitoring")
  await complete(1002)
  const job = (channel) => page.locator('#tasks tr[data-channel="' + channel + '"]')
  await job(2).getByRole("button", { name: "Pause Current files" }).click()
  await switchView("Filter tasks", "paused")
  assert.deepEqual(
    await page.locator("#tasks tr").evaluateAll((list) => list.map((row) => row.dataset.channel)),
    ["2"],
  )
  await switchView("Filter tasks", "any")
  await click("Add task")
  await page.getByLabel("Task name").fill("Incoming")
  await switchView("Task source", "files")
  const watchPaths = page.getByLabel("Task paths")
  await watchPaths.fill([input, input].join("\n"))
  await click("Start monitoring")
  await page.getByRole("alert").filter({ hasText: "Use each file only once." }).waitFor()
  await watchPaths.fill(pinnedPath)
  await page.getByLabel("Task parameter").fill("rate")
  await click("Start monitoring")
  assert.equal(await page.getByRole("button", { name: "Add task" }).isDisabled(), true)
  // A new file may legitimately appear after the watcher starts. Once
  // sampled, replacing the prefix invalidates that watch and its exports.
  await page
    .locator('#tasks tr[data-channel="3"][data-state="Waiting for data"][data-generation="1"]')
    .waitFor()
  await writeFile(join(project, pinnedPath), emulatedLog(180))
  await complete(180)
  await writeFile(join(project, pinnedPath), emulatedLog(120))
  await job(3).getByRole("button", { name: "Reconnect Incoming" }).waitFor()
  assert.equal(await page.getByRole("button", { name: "Export", exact: true }).isDisabled(), true)
  await shot("failed-task")
  await click("Reconnect Incoming")
  await complete(120)
  assert.equal(await job(2).getAttribute("data-state"), "Paused view")
  const ids = await Promise.all([0, 2, 3].map((i) => job(i).getAttribute("data-id")))
  const exportWatch = path("incoming.json")
  await click("Export")
  await page.getByLabel("Primary output", { exact: true }).fill(exportWatch)
  await appendFile(join(project, pinnedPath), "120000\t67580\t-300\t3.0\t504\t0.03\n")
  await click("Export snapshot")
  await complete(121)
  const watchText = await readFile(join(project, exportWatch), "utf8")
  const watchSnapshot = JSON.parse(watchText)
  assert.equal(watchSnapshot.chains[0].complete, 120)
  check.monitorSnapshots.push({
    channel: 3,
    generation: watchSnapshot.generation,
    complete: watchSnapshot.chains[0].complete,
    sha256: hash(watchText),
  })
  assert.notEqual(await job(3).getAttribute("data-id"), ids[2])
  for (const [i, channel] of [0, 2].entries())
    assert.equal(await job(channel).getAttribute("data-id"), ids[i])
  await shot("pinned-monitor")
  for (const name of ["Incoming", "Current files"]) {
    await click("Stop " + name)
    await click("Stop monitoring")
  }
  await complete(1002)
  assert.equal(await page.locator("#tasks tr").count(), 1)
  step("pinned monitor isolation, file errors, resume from new input and independent snapshot export")
  await click("Details")
  await field("complete", 1002)
  await page.keyboard.press("Control+r")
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
  step("all shared Rust options covered by action forms, workspace requests or export controls")
  await nav("Settings")
  const workers = page.getByLabel("Worker threads")
  await workers.fill("0")
  await page.getByRole("alert").waitFor()
  assert.equal(await page.getByRole("button", { name: "Apply limits" }).isDisabled(), true)
  await layout("settings-narrow", ".ice-preferences", 640, 560)
  await workers.scrollIntoViewIfNeeded()
  await shot("settings-invalid")
  await workers.fill("1")
  await page.getByRole("button", { name: "Apply limits" }).press("Enter")
  await page.getByText("Resource settings applied").waitFor()
  await layout("settings", ".ice-preferences", 1360, 860)
  step("compute limits validation and keyboard submission in compact settings")
  await nav("Traces")
  await row("numMuts").click()
  await traceTab("trace")
  await requestDialog()
  assert.equal(JSON.parse(await page.getByTestId("request-json").inputValue()).threads, 1)
  await click("Done")
  await page.locator("#chart-traces .ice-trace-row svg").first().waitFor()
  await page.locator("button[data-column=rate]").click()
  await wait(
    () =>
      document.querySelector("button[data-column=rate]")?.getAttribute("aria-pressed") === "true" &&
      document.querySelector("#traceHeading")?.dataset.column === "rate" &&
      !!document.querySelector("#mean"),
  )
  await page.setViewportSize({ width: 800, height: 550 })
  await click("Toggle properties")
  await shot("narrow")
  step("minimum window")
  await page.setViewportSize({ width: 1360, height: 860 })
  await freshProject()
  const wide = path("wide.log")
  await writeFile(join(project, wide), wideLog(260))
  await drop([wide])
  await page.locator("button[data-column='param.000']").waitFor()
  await nav("Distributions")
  await switchView("Distribution", "trace")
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
  // LogAnalyzer has its own filter, independent from Tracer.
  assert.equal(await filter.inputValue(), "")
  await filter.fill("param.20")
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
  await click("Advanced")
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await click("Close properties")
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
  await click("Advanced")
  await page.getByRole("switch", { name: "Fixed topology" }).click()
  await page.getByRole("switch", { name: "Compact clades" }).click()
  await click("Close properties")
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
