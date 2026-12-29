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
await page.exposeFunction("realWorker", send)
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
  const bytes = await page.screenshot({ path: join(folder, name + ".png") })
  check.screenshots.push({ name, sha256: hash(bytes), size: page.viewportSize() })
}
const step = (name) => {
  check.tests.push(name)
  console.log("OK", name)
}
const drop = (paths) => page.evaluate((p) => window.dropFiles(p), paths)
const switchView = async (name, value) => page.getByLabel(name, { exact: true }).selectOption(value)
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
  await nav("Demography")
  await table("History")
  await shot("history")
  await controls("demography")
  await switchView("History table", "0")
  await table("Grid")
  step("estimates, distributions, diagnostics and demographic grids")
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
  await click("Pause")
  await page.getByRole("banner").getByRole("button", { name: "Export", exact: true }).click()
  const target = path("snapshot.json")
  await page.getByLabel("Primary output", { exact: true }).fill(target)
  await click("Write files")
  await page.getByRole("dialog").getByText("Export complete").waitFor()
  await click("Done")
  const snapshot = JSON.parse(await readFile(join(project, target), "utf8"))
  assert.equal(snapshot.chains[0].complete, 1001)
  step("monitor pause, resume and verified static export")
  await field("complete", 1001)
  await switchView("Monitor mode", "snapshot")
  await field("complete", 1001)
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
