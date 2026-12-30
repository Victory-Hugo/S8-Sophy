// Exercise the real desktop and CLI on an existing numeric log. All output
// paths point at a disposable, local copy of the input next to the figures.
const path = require("node:path"),
  fs = require("node:fs")
const assert = require("node:assert/strict")
const { execFileSync } = require("node:child_process")
const hash = (b) => require("node:crypto").createHash("sha256").update(b).digest("hex")
module.exports = async ({ page, dir, review, btn, nav, tab, screenshot, meta, cli }) => {
  const checks = meta.checks
  const log = path.join(dir, "combine-chain.log")
  const rel = path.relative(process.cwd(), log)
  const dialog = page.getByRole("dialog")
  const field = (name) => page.getByLabel(name, { exact: true })
  const output = (name) =>
    dialog
      .locator(
        '[data-option="' + name + '"] input[type=text], [data-option="' + name + '"] input:not([type])',
      )
      .first()
  const report = (args) =>
    JSON.parse(
      execFileSync(cli, [...args, log], { windowsHide: true, timeout: 25000, maxBuffer: 12 * 1024 * 1024 }),
    )
  const ready = () =>
    page.waitForFunction(() => document.querySelector("[aria-label=Export]")?.disabled === false)
  const exported = async (name, expected, custom = false) => {
    await ready()
    if (name === "lanes") {
      // Trigger a real ResizeObserver delivery during a pointer press. Changing
      // only the lane width keeps the toolbar stationary in the test host.
      await page.evaluate(() => {
        window.exportEvents.length = 0
        document.querySelector("[aria-label=Export]").addEventListener(
          "pointerdown",
          () => {
            const lane = document.querySelector(".tracer-multi .ice-trace-scroll")
            lane.style.width = "320px"
            lane.style.maxWidth = "320px"
          },
          { once: true },
        )
      })
      await page.getByRole("button", { name: "Export", exact: true }).click({ delay: 175 })
      const events = await page.evaluate(() => window.exportEvents.slice())
      const from = events.findIndex((v) => v[1] === "pointerdown")
      const to = events.findIndex((v) => v[1] === "pointerup")
      console.log("Trace export press", events)
      assert.ok(from >= 0 && to > from && !events.slice(from, to + 1).some((v) => v[2]))
      checks.export_press_stable = true
    } else await btn("Export")
    try {
      await dialog.waitFor()
    } catch (error) {
      console.log(name, await page.evaluate(() => window.exportEvents.slice(-10)))
      throw error
    }
    const fields = await dialog
      .locator("input:not([type=checkbox])")
      .evaluateAll((inputs) => inputs.map((x) => x.value))
    assert.ok(fields.length >= 3 && fields.every((p) => p.length && path.resolve(path.dirname(p)) === dir))
    assert.equal(await dialog.locator("input[type=checkbox]:checked").count(), 0)
    assert.equal(await dialog.getByRole("button", { name: "Write files" }).isDisabled(), true)
    const files = []
    for (const ext of ["pdf", "svg"]) {
      const dest = path.join(dir, name + "." + ext)
      if (custom) await output(ext).fill(path.relative(process.cwd(), dest))
      else {
        assert.equal(path.resolve(await output(ext).inputValue()), dest)
        await field("Write " + ext.toUpperCase()).check()
      }
      files.push(dest)
    }
    assert.equal(await dialog.locator("input[type=checkbox]:checked").count(), 2)
    if (!custom) await screenshot(name + "-paths")
    const before = fs.readdirSync(dir)
    await btn("Write files")
    await dialog.getByText("Export complete", { exact: true }).waitFor()
    assert.deepEqual(
      fs
        .readdirSync(dir)
        .filter((f) => !before.includes(f))
        .sort(),
      files.map((f) => path.basename(f)).sort(),
    )
    const svg = fs.readFileSync(files[1], "utf8")
    const pdf = fs.readFileSync(files[0])
    assert.equal(pdf.subarray(0, 5).toString(), "%PDF-")
    assert.equal((svg.match(/<clipPath /g) || []).length, expected)
    assert.ok(!svg.includes("NaN") && !svg.includes("Infinity"))
    checks[name] = { pdf: hash(pdf), svg: hash(svg), panes: expected, paths: fields.length }
    await btn("Done")
    await dialog.waitFor({ state: "hidden" })
    return svg
  }
  const errors = []
  page.on("pageerror", (e) => errors.push(String(e.name)))
  await field("Appearance").selectOption("light")
  await btn("Enter paths")
  await review([rel])
  await page.locator("#trace[data-tab=estimates][data-ready=true]").waitFor()
  await page.waitForFunction(
    () => document.querySelectorAll("#parameterList .sp-param[data-column]").length === 77,
  )
  // Keep enough evidence to diagnose an Export click during a resize.
  await page.evaluate(() => {
    const events = (window.exportEvents = [])
    const control = document.querySelector("[aria-label=Export]")
    const record = (event) => events.push([Math.round(performance.now()), event, control.disabled])
    for (const type of ["pointerdown", "pointerup", "click"])
      control.addEventListener(type, () => record(type), true)
    new MutationObserver(() => record("disabled")).observe(control, {
      attributes: true,
      attributeFilter: ["disabled"],
    })
  })
  const col = (n) => page.locator('#parameterList .sp-param[data-column="frequencies' + n + '"]')
  await col(1).click()
  await col(3).click({ modifiers: ["Shift"] })
  assert.equal(await page.locator("#parameterList .sp-param[aria-selected=true]").count(), 3)
  await tab("marginal")
  await field("Display").selectOption("histogram")
  await page.locator("[data-panel=histogram] canvas").first().waitFor()
  await field("Separate scales").check()
  await page.locator(".tracer-plot-frame[data-separate=true] canvas").first().waitFor()
  await ready()
  await screenshot("histogram")
  const hist = await exported("combine-chain.trace-marginal", 3)
  for (const name of ["frequencies1", "frequencies2", "frequencies3"]) assert.ok(hist.includes(name))
  assert.ok((hist.match(/<rect [^>]*fill-opacity="0.46"/g) || []).length > 240)
  const box = await page.locator(".tracer-canvas").boundingBox()
  const flip = () => page.mouse.click(box.x + box.width / 2, box.y + 15)
  await flip()
  const two = await exported("two-visible", 2, true)
  assert.ok(!two.includes("frequencies2") && two.includes("frequencies1") && two.includes("frequencies3"))
  assert.ok(!two.includes("#009e73") && two.includes("#0072b2") && two.includes("#d55e00"))
  await flip()
  await page.mouse.move(box.x + box.width * 0.55, box.y + box.height * 0.26)
  await page.keyboard.down("Control")
  await page.mouse.wheel(0, -120)
  await page.keyboard.up("Control")
  await screenshot("zoom")
  const zoom = await exported("zoomed", 3, true)
  assert.notEqual(zoom, hist)
  await btn("Reset zoom")
  await field("Legend").uncheck()
  await field("Separate scales").uncheck()
  const shared = await exported("overlay", 1, true)
  assert.ok(!shared.includes("frequencies2"))
  await field("Legend").check()
  await field("Separate scales").check()
  await field("Relative").check()
  await ready()
  const relative = await exported("relative-histogram", 3, true)
  assert.equal((relative.match(/>Relative density<\/text>/g) || []).length, 3)
  await field("Relative").uncheck()
  await field("Display").selectOption("density")
  await page.locator("[data-panel=kde] canvas").first().waitFor()
  const kde = await exported("density", 3, true)
  assert.ok(kde.includes("frequencies2") && kde.includes("#009e73"))
  await field("Display").selectOption("histogram")
  await page.locator("[data-panel=histogram] canvas").first().waitFor()
  const columns = ["frequencies1", "frequencies2", "frequencies3"]
  const ref = report([
    "trace",
    "--panel",
    "histogram",
    "--burnin-percent",
    "10",
    "--plot-layout",
    "parameter",
    "--plot-columns",
    "1/3",
    "--plot-layers",
    "1,2,3",
    "--legend",
    "top",
    ...columns.flatMap((name) => ["--column", name]),
    "--preview-width",
    "1200",
  ])
  checks.parameters = ref.map((v) => ({ mean: v.mean, ess: v.ess, count: v.retained }))
  assert.equal(ref[0].retained, 8827)
  await tab("trace")
  await page.locator("#trace[data-tab=trace][data-ready=true]").waitFor()
  // Finish the initial layout before deliberately injecting a second
  // resize. The toolbar is genuinely disabled while the first preview
  // width is being queried. The press must begin on an enabled button.
  await screenshot("trace-lanes")
  await ready()
  const lanes = await exported("lanes", 3, true)
  assert.ok(lanes.includes("frequencies3"))
  await tab("marginal")
  await ready()
  await btn("Analysis")
  await page.locator("[data-analysis=skygrid]").click()
  assert.equal(await field("Reconstruction method").inputValue(), "tracer")
  await page.waitForFunction(() => document.querySelectorAll(".binding-origin").length === 3)
  await screenshot("skygrid-method")
  await btn("Reconstruct")
  await page.locator("[data-testid=plot][data-y-scale=log][data-interval=solid] canvas").waitFor()
  await ready()
  await screenshot("skygrid")
  await btn("Inspect original result")
  const [actual] = JSON.parse(await page.locator(".source-code").innerText())
  await btn("Inspect original result")
  const [refSky] = report([
    "demography",
    "--model",
    "skygrid",
    "--compat",
    "tracer",
    "--solid-interval",
    "--burnin-percent",
    "10",
    "--preview-width",
    "1200",
  ])
  for (const field of [
    "compat",
    "mapping",
    "first_state",
    "last_state",
    "removed",
    "retained",
    "grid",
    "root",
    "points",
    "preview",
  ])
    assert.deepEqual(actual[field], refSky[field], field)
  assert.equal(actual.points.length, 49)
  assert.deepEqual(actual.preview[0].axis.y, [10, 1e7])
  checks.skygrid = {
    retained: actual.retained,
    removed: actual.removed,
    points: actual.points.length,
    axis: actual.preview[0].axis,
    guides: actual.preview[0].root_lines,
    cli_equal: true,
  }
  const sky = await exported("combine-chain.demography-skygrid", 1)
  assert.ok(sky.includes('class="credible-band"'))
  assert.equal((sky.match(/class="root-guide"/g) || []).length, 2)
  assert.ok(sky.includes("log10"))
  await field("Appearance").selectOption("dark")
  await screenshot("skygrid-dark")
  await field("Population scale").selectOption("linear")
  await page.locator("[data-testid=plot][data-y-scale=linear]").waitFor()
  await field("Solid interval").uncheck()
  await page.locator("[data-testid=plot][data-interval=bounds]").waitFor()
  await field("Show summary").selectOption("mean")
  await page.waitForFunction(() => document.querySelector('[aria-label="Show summary"]')?.value === "mean")
  await ready()
  await screenshot("mean-bounds")
  const bounds = await exported("mean-linear", 1, true)
  assert.ok(!bounds.includes("log10") && !bounds.includes("credible-band") && bounds.includes("5 3"))
  await field("95% HPD").uncheck()
  await page.locator("[data-testid=plot]:not([data-interval])").waitFor()
  const hidden = await exported("mean-hidden", 1, true)
  assert.ok(!hidden.includes("credible-band") && !hidden.includes('stroke-dasharray="5 3"'))
  await nav("Traces")
  await page.locator(".tracer-plot-frame[data-separate=true] canvas").first().waitFor()
  assert.deepEqual(errors, [])
  checks.no_page_errors = true
}
