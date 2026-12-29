// Run after npm run build. From apps/desktop:
// SOPHY=../../bin/sophy CHROMIUM=$(command -v chromium) node tests/publication-browser.mjs
// Set SOPHY_DIST to test an isolated snapshot of the production bundle.
// The two deterministic logs are test inputs. Every figure comes from Rust.
import { strict as assert } from "node:assert"
import { spawn } from "node:child_process"
import { createHash } from "node:crypto"
import { createReadStream } from "node:fs"
import { access, mkdir, mkdtemp, readFile, readdir, writeFile } from "node:fs/promises"
import { join, relative, resolve, sep } from "node:path"
import { createInterface } from "node:readline"
import { fileURLToPath } from "node:url"
import { isDeepStrictEqual } from "node:util"
import { inflateSync } from "node:zlib"
import { chromium } from "playwright-core"

const app = fileURLToPath(new URL("../", import.meta.url))
const project = resolve(app, "../..")
const dist = resolve(process.env.SOPHY_DIST || join(app, "dist"))
const exe = resolve(
  process.env.SOPHY || join(project, "bin", process.platform === "win32" ? "sophy.exe" : "sophy"),
)
await Promise.all([
  access(exe),
  access(join(dist, "index.html")),
  mkdir(join(app, ".local"), { recursive: true }),
])
const folder = await mkdtemp(join(app, ".local", "publication-"))
const output = (file) => relative(project, join(folder, file))
console.log(output("report.json"))

async function digest(path) {
  const h = createHash("sha256")
  for await (const bytes of createReadStream(path)) h.update(bytes)
  return h.digest("hex")
}
const stylePath = join(project, "crates", "trace", "assets", "figure-style.json")
const style = JSON.parse(await readFile(stylePath, "utf8"))
assert.equal(style.discrete[style.chain_order[1]], "#d55e00", "chain 2 colour contract")
const paged = Array.from({ length: 9 }, (_, i) => "skygrid.logPopSize" + (i + 1))
const numeric = paged.slice(0, 6)
const factors = ["region", "model"]
const inputs = []
for (const k of [1, 2]) {
  const rows = [["state", ...paged, ...factors]]
  for (let i = 0; i < 72; i++) {
    rows.push([
      1000 * i,
      ...paged.map((_, j) => ((i * (7 + 2 * j) + k * 3) % 67) + (j + 1) / 16),
      "R" + ((i + k) % 3),
      // Deliberately different cell probabilities reveal a stale chain switch.
      "M" + (k === 2 && i % 5 === 0 ? 0 : (i + k) % 2),
    ])
  }
  const path = output("synthetic-" + k + ".log")
  await writeFile(join(project, path), rows.map((row) => row.join("\t")).join("\n") + "\n", { flag: "wx" })
  inputs.push(path)
}
const cases = [
  ["trace", "trace", numeric.slice(0, 1)],
  ["trace-overlay", "trace", numeric.slice(0, 1)],
  ["trace-no-burn", "trace", numeric.slice(0, 1)],
  ["trace-chain2", "trace", numeric.slice(0, 1), true],
  ["estimates-chain2", "estimates", numeric.slice(0, 1), true],
  ["density", "marginal", numeric.slice(0, 3)],
  ["density-paged", "marginal", paged],
  ["histogram", "marginal", numeric.slice(0, 2)],
  ["violin", "marginal", numeric],
  ["box", "marginal", numeric],
  ["scatter", "joint", numeric.slice(0, 2)],
  ["frequencies", "joint", factors],
  ["conditional", "joint", [numeric[0], factors[0]]],
  ["correlation", "joint", numeric],
]

// Inspect only Sophy's own one-page svg2pdf output, using the classic
// xref offsets and direct stream lengths. No rasterisation or image diff.
function pdfPanels(bytes) {
  const pdf = bytes.toString("latin1")
  assert.ok(pdf.startsWith("%PDF-"))
  const start = Number(pdf.match(/startxref\s+(\d+)\s+%%EOF\s*$/)?.[1])
  const [header, count, ...rows] = pdf.slice(start).split(/\r?\n/)
  assert.equal(header, "xref")
  const objects = new Map()
  for (let id = 1; id < Number(count.split(" ")[1]); id++) {
    if (!rows[id].endsWith(" n")) continue
    const at = parseInt(rows[id], 10)
    assert.ok(pdf.startsWith(id + " 0 obj\n", at))
    const end = pdf.indexOf("\nendobj", at)
    assert.ok(end > at)
    objects.set(id, pdf.slice(at, end))
  }
  const pages = [...objects.values()].filter((obj) => /\/Type \/Page\b/.test(obj))
  assert.equal(pages.length, 1)
  const page = pages[0]
  const content = objects.get(Number(page.match(/\/Contents (\d+) 0 R/)[1]))
  const offset = content.indexOf("stream\n") + 7
  const length = Number(content.match(/\/Length (\d+)/)[1])
  const buffer = Buffer.from(content.slice(offset, offset + length), "latin1")
  assert.equal(buffer.length, length)
  const commands = (content.includes("/FlateDecode") ? inflateSync(buffer) : buffer).toString("latin1")
  const states = new Map()
  for (const [_, key, id] of page.matchAll(/\/(gs\d+) (\d+) 0 R/g)) {
    const obj = objects.get(Number(id))
    states.set("/" + key, {
      fillAlpha: Number(obj.match(/\/ca ([\d.]+)/)?.[1] ?? 1),
      strokeAlpha: Number(obj.match(/\/CA ([\d.]+)/)?.[1] ?? 1),
    })
  }
  // svg2pdf emits one operator per line, saves graphics state with q/Q,
  // and paints fills and strokes separately, in SVG paint order.
  const panels = [],
    stack = []
  let state = { fillAlpha: 1, strokeAlpha: 1, strokeWidth: 1 }
  let points = []
  for (const line of commands.split("\n")) {
    const args = line.trim().split(/\s+/)
    const op = args.pop()
    if (op === "q") stack.push({ ...state })
    else if (op === "Q") {
      state = stack.pop()
      assert.ok(state, "unbalanced PDF graphics state")
    } else if (op === "gs") {
      assert.ok(states.has(args[0]), "unresolved PDF graphics state")
      Object.assign(state, states.get(args[0]))
    } else if (op === "w") state.strokeWidth = Number(args[0])
    else if (op === "m")
      points = [args.map(Number)] // discards the initial empty subpath
    else if (op === "l") points.push(args.map(Number))
    else if (op === "W" || op === "W*") {
      const axes = [0, 1].map((i) => [...new Set(points.map((p) => p[i]))].sort((a, b) => a - b))
      assert.ok(
        axes.every((axis) => axis.length === 2) && new Set(points.map((p) => p.join())).size === 4,
        "expected a rectangular PDF clip",
      )
      const [[x, right], [y, bottom]] = axes
      state.panel = { rect: [x, y, right - x, bottom - y], paint: [] }
      panels.push(state.panel)
    } else if (op === "cm" || op === "Tm") {
      const [a, b, c, d] = args.map(Number).map(Math.abs)
      assert.ok((a < 1e-6 && d < 1e-6) || (b < 1e-6 && c < 1e-6), "diagonal PDF text or drawing matrix")
    } else if (op === "scn" || op === "SCN") {
      assert.equal(args.length, 3, "expected sRGB paint")
      const rgb = args
        .map((v) =>
          Math.round(+v * 255)
            .toString(16)
            .padStart(2, "0"),
        )
        .join("")
      state[op === "scn" ? "fill" : "stroke"] = "#" + rgb
    } else if (state.panel && ["S", "f", "f*"].includes(op)) {
      const mode = op === "S" ? "stroke" : "fill"
      state.panel.paint.push([
        mode,
        state[mode],
        state[mode + "Alpha"],
        mode === "stroke" ? state.strokeWidth : 0,
      ])
    } else if (state.panel)
      assert.ok(!["Do", "B", "B*", "b", "b*", "sh"].includes(op), "unexpected PDF paint " + op)
  }
  assert.equal(stack.length, 0)
  return panels
}

// Keep the displayed image in its browser sandbox. Parse a detached XML
// document and resolve inherited presentation attributes on each mark.
async function inspectFigure(image) {
  const live = typeof image !== "string"
  if (live) await image.decode()
  const svg = live ? await (await fetch(image.src)).text() : image
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml")
  if (doc.querySelector("parsererror")) throw Error("Invalid SVG preview")
  const view = doc.documentElement.viewBox.baseVal
  const bounds = live ? image.getBoundingClientRect() : view
  const displayError = Math.abs(bounds.height - (bounds.width * view.height) / view.width)
  if (!bounds.width || !bounds.height) throw Error("Empty GUI preview")
  const axes = Array.from(doc.querySelectorAll(".tidy-axes"))
  const clips = Array.from(doc.querySelectorAll("clipPath"))
  const panels = clips.map((clip, index) => {
    if (clip.querySelectorAll("rect").length !== 1) throw Error("Expected one rectangle per clipPath")
    const box = clip.querySelector("rect")
    const rect = ["x", "y", "width", "height"].map((key) => Number(box.getAttribute(key)))
    const root = doc.querySelector('g[clip-path="url(#' + clip.id + ')"]')
    const ticks = Array.from(axes[index].querySelectorAll("text")).filter(
      (t) => Number(t.getAttribute("y")) > rect[1] + rect[3] + 5,
    )
    const labels = ticks.map((t) => t.textContent)
    const paint = []
    const shapes = {}
    for (const node of root.querySelectorAll("path,rect,circle,line,polygon,polyline")) {
      // Zero-count histogram bins have zero area and no PDF mark.
      if (node.localName === "rect" && ["height", "width"].some((k) => Number(node.getAttribute(k)) === 0))
        continue
      shapes[node.localName] = (shapes[node.localName] || 0) + 1
      const attr = (name) => node.closest("[" + name + "]")?.getAttribute(name)
      let opacity = 1
      for (let p = node; p; p = p.parentElement) opacity *= Number(p.getAttribute("opacity") ?? 1)
      for (const mode of ["fill", "stroke"]) {
        let color = (attr(mode) ?? (mode === "fill" ? "black" : "none")).toLowerCase()
        if (color === "none") continue
        if (color === "white") color = "#ffffff"
        if (color === "black") color = "#000000"
        if (!/^#[0-9a-f]{6}$/.test(color)) throw Error("Unexpected SVG paint " + color)
        paint.push([
          mode,
          color,
          opacity * Number(attr(mode + "-opacity") ?? 1),
          mode === "stroke" ? Number(attr("stroke-width") ?? 1) : 0,
        ])
      }
    }
    const inks = Array.from(root.querySelectorAll("text"), (node) =>
      node.closest("[fill]")?.getAttribute("fill"),
    )
    return { rect, paint, shapes, labels, inks }
  })
  const angles = Array.from(doc.querySelectorAll("[transform]"), (node) =>
    Number(node.getAttribute("transform").match(/^rotate\(([-.\d]+)(?:,[-.\d]+,[-.\d]+)?\)$/)?.[1]),
  )
  return { svg, panels, angles, displayError, axes: axes.length }
}

// Observe what ECharts really paints. Call the browser's own function before
// recording its state, and keep only distinct combinations per canvas.
function observeCanvas() {
  let seen = new WeakMap()
  let angled = new WeakSet()
  window.resetFigurePaint = () => {
    seen = new WeakMap()
    angled = new WeakSet()
  }
  window.figurePaint = (canvas) => [...(seen.get(canvas)?.values() ?? [])]
  window.angledFigureText = (canvas) => angled.has(canvas)
  for (const mode of ["stroke", "fill", "fillText", "strokeText"]) {
    const context = CanvasRenderingContext2D.prototype
    const draw = context[mode]
    context[mode] = function (...args) {
      const result = Reflect.apply(draw, this, args)
      const canvas = this.canvas
      if (canvas.closest(".tracer-canvas")) {
        if (mode.endsWith("Text")) {
          const { a, b, c, d } = this.getTransform()
          if (Math.hypot(a, d) > 1e-6 && Math.hypot(b, c) > 1e-6) angled.add(canvas)
          return result
        }
        if (!seen.has(canvas)) seen.set(canvas, new Map())
        // ECharts scales a unit symbol per bubble and compensates lineWidth
        // for that transform. Compare the actual pen width on the canvas.
        const { a, b, c, d } = this.getTransform()
        const scale = Math.sqrt(Math.abs(a * d - b * c)) / devicePixelRatio
        const width = mode === "stroke" ? this.lineWidth * scale : 0
        const entry = [mode, this[mode + "Style"], this.globalAlpha, width]
        seen.get(canvas).set(entry.join(), entry)
      }
      return result
    }
  }
}
async function panelPaint(page, name) {
  const kind = { density: "kde", frequencies: "bubble", conditional: "box" }[name] ?? name
  const panel = page.locator('.tracer-panel[data-panel="' + kind + '"]')
  await panel.waitFor()
  await page.mouse.move(1, 1)
  const selector = { frequencies: "Frequency chain", correlation: "Correlation chain" }[name]
  const panes = []
  for (const index of selector ? [0, 1] : [0]) {
    if (selector) {
      const select = page.getByLabel(selector, { exact: true })
      assert.equal(await select.locator("option").count(), 2)
      if (index > 0) await page.evaluate(() => window.resetFigurePaint())
      await select.selectOption(String(index))
    }
    const pane = await panel.evaluate(async (root) => {
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
      const ctx = document.createElement("canvas").getContext("2d")
      const color = (value) => {
        if (!CSS.supports("color", value)) throw Error("Invalid colour " + value)
        ctx.fillStyle = value
        return ctx.fillStyle
      }
      const cells = root.querySelectorAll(".tracer-matrix td[data-r]")
      if (cells.length)
        return {
          cells: Array.from(cells, (td) => {
            const s = getComputedStyle(td)
            return [color(s.backgroundColor), color(s.borderTopColor), color(s.color), Number(s.opacity)]
          }),
        }
      const intervals = root.querySelectorAll("[data-distribution] :is(rect,circle,path,line)")
      if (intervals.length)
        return {
          paint: Array.from(intervals).flatMap((node) => {
            const s = getComputedStyle(node)
            return ["fill", "stroke"].flatMap((mode) => {
              if (s[mode] === "none" || (node.localName === "line" && mode === "fill")) return []
              let alpha = Number(s[mode + "Opacity"])
              for (let p = node; p; p = p.parentElement) alpha *= Number(getComputedStyle(p).opacity)
              return [[mode, color(s[mode]), alpha, mode === "stroke" ? parseFloat(s.strokeWidth) : 0]]
            })
          }),
        }
      const canvases = [...root.querySelectorAll("canvas")]
      if (canvases.some(window.angledFigureText)) throw Error("Diagonal ECharts label")
      return { paint: canvases.flatMap(window.figurePaint) }
    })
    assert.ok(pane.cells?.length || pane.paint?.length, "empty interactive " + name)
    panes.push(pane)
  }
  if (selector) assert.notDeepEqual(panes[0], panes[1], "chain selector did not update " + name)
  return panes
}

function comparePanelPaint(display, panels) {
  assert.equal(display.length, panels.length, "interactive and published panel counts differ")
  for (const [i, { cells, paint }] of display.entries()) {
    const expected = panels[i]
    if (cells) {
      const backgrounds = expected.paint.filter((p) => p[0] === "fill")
      const borders = expected.paint.filter((p) => p[0] === "stroke")
      assert.equal(backgrounds.length, cells.length)
      assert.equal(borders.length, cells.length)
      assert.equal(expected.inks.length, cells.length)
      for (const [j, cell] of cells.entries()) {
        assert.deepEqual(
          cell,
          [backgrounds[j][1], borders[j][1], expected.inks[j], backgrounds[j][2]],
          "matrix cell " + j,
        )
      }
    } else {
      for (const [mode, c, alpha, width] of expected.paint) {
        assert.ok(
          paint.some(
            (v) =>
              v[0] === mode && v[1] === c && Math.abs(alpha - v[2]) < 1e-6 && Math.abs(width - v[3]) < 1e-6,
          ),
          "interactive panel " + i + " lacks " + [mode, c, alpha, width],
        )
      }
    }
  }
}

// Inspect the visible, computed colour. A CSS variable or an inherited style
// can change the displayed stroke even when the SVG attribute is unchanged.
async function mainChart(page, view, slots, overlay, showBurn) {
  const group = view === "trace" ? "#traces svg g[data-trace-chain]" : "#density svg g[data-slot-id]"
  const locator = page.locator(group)
  await page.waitForFunction(
    ({ group, slots }) => {
      const layers = [...document.querySelectorAll(group)]
      return (
        layers.length === slots.length &&
        layers.every(
          (g, i) =>
            Number(g.dataset.traceChain ?? g.dataset.slotId) === slots[i] && g.querySelector("path[stroke]"),
        )
      )
    },
    { group, slots },
  )
  await page.mouse.move(1, 1)
  const layers = await locator.evaluateAll((groups) => {
    const ctx = document.createElement("canvas").getContext("2d")
    return groups.map((g) => {
      const trace = g.hasAttribute("data-trace-chain")
      const line = g.querySelector(trace ? '[data-burn="false"] path[stroke]' : "path[stroke]")
      const style = getComputedStyle(line)
      const color = (value) => {
        if (!CSS.supports("color", value)) throw Error("Invalid computed colour " + value)
        ctx.fillStyle = value
        return ctx.fillStyle
      }
      function opacity(node, key) {
        let value = Number(getComputedStyle(node)[key])
        for (let p = node; p; p = p.parentElement) value *= Number(getComputedStyle(p).opacity)
        return value
      }
      const fill = trace ? null : g.querySelector('path[fill]:not([fill="none"])')
      const burn = g.querySelector('[data-burn="true"] path[stroke]')
      const area = g.querySelector("rect.ice-burn")
      return {
        slot: Number(g.dataset.traceChain ?? g.dataset.slotId),
        count: g.ownerSVGElement.querySelectorAll("[data-trace-chain]").length,
        burn: burn
          ? { stroke: color(getComputedStyle(burn).stroke), alpha: opacity(burn, "strokeOpacity") }
          : null,
        area: area ? { fill: color(getComputedStyle(area).fill), alpha: opacity(area, "fillOpacity") } : null,
        stroke: color(style.stroke),
        strokeAlpha: opacity(line, "strokeOpacity"),
        strokeWidth: parseFloat(style.strokeWidth),
        fill: fill ? color(getComputedStyle(fill).fill) : null,
        fillAlpha: fill ? opacity(fill, "fillOpacity") : null,
      }
    })
  })
  if (view === "trace")
    for (const curve of layers) {
      assert.equal(curve.count, overlay ? slots.length : 1, "interactive chain layout")
      assert.deepEqual(
        curve.burn,
        showBurn ? { stroke: curve.stroke, alpha: style.burn_alpha } : null,
        "interactive burn-in stroke",
      )
      assert.deepEqual(
        curve.area,
        showBurn ? { fill: curve.stroke, alpha: style.burn_area / curve.count } : null,
        "interactive burn-in area",
      )
    }
  return layers
}

function checkPaint(panel, panes, main) {
  const paint = panes.flatMap((p) => p.paint)
  const fills = paint.filter(([mode, c]) => mode === "fill" && c !== style.marker_fill)
  const strokes = paint.filter(([mode]) => mode === "stroke")
  const alpha = {
    density: style.density_fill,
    violin: style.violin_fill,
    box: style.box_fill,
    histogram: style.bar_fill,
    conditional: style.box_fill,
    scatter: style.scatter_alpha,
  }[panel]
  if (alpha != null) assert.ok(fills.length && fills.every((p) => p[2] === alpha), panel + " fill alpha")
  if (["violin", "box", "conditional"].includes(panel))
    assert.ok(
      paint.some(([mode, c]) => mode === "fill" && c === style.marker_fill),
      "missing mean marker",
    )
  const width = { trace: style.stroke, density: style.stroke, histogram: style.bar_edge }[panel]
  if (width != null)
    assert.ok(strokes.length && strokes.every((p) => p[3] === width), panel + " stroke width")
  if (!main) return
  if (panel === "trace")
    for (const { paint } of panes) {
      const colors = new Set(paint.filter((p) => p[0] === "stroke").map((p) => p[1]))
      for (const color of colors) {
        const burned = paint.filter((p) => p[0] === "stroke" && p[1] === color && p[2] !== 1).map((p) => p[2])
        const areas = paint.filter((p) => p[0] === "fill" && p[1] === color).map((p) => p[2])
        assert.deepEqual(burned, main[0].burn ? [style.burn_alpha] : [], "exported burn-in stroke")
        assert.deepEqual(areas, main[0].area ? [style.burn_area / colors.size] : [], "exported burn-in area")
      }
    }
  const expected = new Set()
  for (const curve of main) {
    const c = style.discrete[style.chain_order[curve.slot - 1]]
    expected.add(c)
    assert.equal(curve.stroke, c, "interactive colour for chain " + curve.slot)
    assert.equal(curve.strokeWidth, style.stroke, "interactive stroke width")
    assert.ok(
      strokes.some((p) => p[1] === c && p[2] === curve.strokeAlpha),
      "missing matching retained stroke for chain " + curve.slot,
    )
    if (panel === "density") {
      assert.equal(curve.fill, c, "interactive density colour")
      assert.ok(
        fills.some((p) => p[1] === curve.fill && p[2] === curve.fillAlpha),
        "interactive density alpha differs",
      )
    }
  }
  assert.deepEqual(new Set(strokes.map((p) => p[1])), expected, "unexpected exported chain colours")
}

function compare(name, preview, pdf, main) {
  assert.ok(preview.displayError <= 2, "image aspect ratio changed in the GUI")
  for (const angle of preview.angles)
    assert.ok([0, 90, -90].includes(angle), "unexpected SVG rotation " + angle)
  const panels = pdfPanels(pdf)
  assert.ok(panels.length > 0, "no PDF plot clips")
  assert.equal(preview.panels.length, panels.length, "different number of SVG and PDF clips")
  assert.equal(preview.axes, panels.length, "expected axes for every plot")
  const result = []
  for (const [i, pane] of preview.panels.entries()) {
    const { rect, paint, shapes, labels } = pane
    const rendered = panels[i]
    assert.ok(labels.length > 0 && labels.every(Boolean), "missing X tick labels")
    assert.ok(paint.length > 0, "no SVG data marks")
    assert.equal(rendered.paint.length, paint.length, "different number of paint operations")
    for (const [j, [mode, color, alpha, strokeWidth]] of paint.entries()) {
      const actual = rendered.paint[j]
      assert.ok(
        mode === actual[0] &&
          color === actual[1] &&
          Math.abs(alpha - actual[2]) < 1e-6 &&
          Math.abs(strokeWidth - actual[3]) < 1e-6,
        "pane " + i + " paint " + j + " SVG " + paint[j] + " PDF " + actual,
      )
    }
    // PDF path coordinates are emitted as f32. The original SVG is checked exactly.
    assert.ok(
      rect.every((v, j) => Math.abs(v - rendered.rect[j]) < 0.001),
      "PDF clip differs from SVG",
    )
    const [, , width, height] = rect
    assert.ok(width > 0 && width === height, "non-square SVG plot " + width + " × " + height)
    assert.ok(Math.abs(rendered.rect[2] - rendered.rect[3]) < 0.001, "non-square PDF plot")
    if (name === "trace") assert.ok(shapes.path > 0, "missing trace")
    if (name === "scatter" || name === "frequencies") assert.ok(shapes.circle > 0, "missing points")
    if (["box", "conditional", "correlation", "histogram"].includes(name))
      assert.ok(shapes.rect > 0, "missing rectangles")
    if (["density", "violin"].includes(name)) assert.ok(shapes.path > 0, "missing curves")
    result.push({
      rect,
      pdfRect: rendered.rect,
      shapes,
      ticks: labels.length,
      operations: paint.length,
      palette: [...new Set(paint.map((p) => p.join(" ")))],
    })
  }
  checkPaint(name, preview.panels, main)
  return result
}

const writes = [],
  renders = []
async function fingerprints() {
  const files = [
    "index.html",
    ...(await readdir(join(dist, "assets"))).sort().map((file) => "assets/" + file),
  ]
  const bundle = {}
  for (const file of files) bundle[file] = await digest(join(dist, file))
  const source = {}
  for (const file of inputs) source[file] = await digest(join(project, file))
  return { bundle, source, engine: await digest(exe), style: await digest(stylePath) }
}
const report = { hashes: await fingerprints(), cases: [], errors: [] }
const worker = spawn(exe, ["worker", "--stdio"], { cwd: project, stdio: ["pipe", "pipe", "inherit"] })
const lines = createInterface({ input: worker.stdout })[Symbol.asyncIterator]()
async function send(request) {
  if (request.op === "recent_list") return [] // native host history is outside the worker
  if (request.op === "render") renders.push(request.task)
  if (request.op === "publish" || (request.op === "start" && request.mode === "export")) writes.push(request)
  worker.stdin.write(JSON.stringify(request) + "\n")
  const reply = JSON.parse((await lines.next()).value)
  if (!reply.ok) throw Error(reply.error)
  return reply.result
}
async function attach(page) {
  let queue = Promise.resolve()
  await page.exposeFunction("workerRpc", (request) => {
    const answer = queue.then(() => send(request))
    queue = answer.catch(() => {})
    return answer
  })
  await page.addInitScript(observeCanvas)
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, params) => {
        if (cmd === "rpc") return window.workerRpc(params.request)
        if (cmd === "plugin:event|listen") return 1
        if (cmd === "plugin:event|unlisten") return
        throw Error("Unexpected native command " + cmd)
      },
      transformCallback: () => 1,
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    }
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} }
  })
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url())
    const file = resolve(dist, "." + (url.pathname === "/" ? "/index.html" : url.pathname))
    if (url.origin !== "https://sophy.test" || !file.startsWith(dist + sep)) return route.abort()
    return route.fulfill({ path: file })
  })
  page.on("pageerror", (e) => report.errors.push(e.message))
  page.setDefaultTimeout(15000)
}

let browser, page
try {
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM })
  report.chromium = browser.version()
  page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  await attach(page)
  const click = (name) => page.getByRole("button", { name, exact: true }).click()
  const tab = (value) => page.locator('[data-tracer-tab="' + value + '"]').click()
  await page.goto("https://sophy.test/")
  await click("Enter paths")
  await page.getByLabel("File paths").fill(inputs.join("\n"))
  await click("Import")
  await page.getByRole("heading", { name: "Review files" }).waitFor()
  await click("Import files")
  await page.locator("#trace[data-tab=estimates]").waitFor()
  const interactive = page.locator('.sp-board[aria-busy="false"]')
  const image = page.getByTestId("publication").getByRole("img")
  const writeFigure = async (slug) => {
    const svg = output(slug + ".svg"),
      pdf = output(slug + ".pdf")
    await click("Export")
    await page.getByLabel("SVG", { exact: true }).fill(svg)
    await page.getByLabel("PDF", { exact: true }).fill(pdf)
    const before = writes.length
    await click("Write files")
    await page.getByRole("dialog").getByText("Export complete").waitFor()
    await click("Done")
    assert.equal(writes.length, before + 1, "one simultaneous export expected")
    const request = writes.at(-1)
    const paths = request.extras ?? request.task.options
    assert.equal(paths.svg, svg)
    assert.equal(paths.pdf, pdf)
    const primary = join(project, svg)
    const vector = join(project, pdf)
    return {
      request,
      svg: await readFile(primary, "utf8"),
      pdf: await readFile(vector),
      hashes: {
        svg: await digest(primary),
        pdf: await digest(vector),
        screen: await digest(join(folder, slug + ".png")),
      },
    }
  }
  for (const theme of ["light", "dark"]) {
    await page.getByLabel("Appearance").selectOption(theme)
    await page.waitForFunction(
      (dark) => document.documentElement.classList.contains("dark") === dark,
      theme === "dark",
    )
    for (const [name, view, columns, single] of cases) {
      const slug = theme + "-" + name
      report.activeCase = slug
      const slots = single ? [2] : [1, 2]
      const checkPage = name === "density-paged"
      const kind = view === "trace" ? "trace" : view === "estimates" || checkPage ? "density" : name
      const panel = view === "joint" && name !== "correlation" ? "joint" : kind
      await tab("estimates")
      await page.selectOption("#chain", single ? "c2" : "all")
      for (const [i, column] of columns.entries()) {
        await page
          .locator('#parameterList [data-column="' + column + '"]')
          .click({ modifiers: i ? ["ControlOrMeta"] : [] })
      }
      await page.evaluate(() => window.resetFigurePaint())
      await tab(view)
      const overlay = name === "trace-overlay" || name === "trace-no-burn"
      const showBurn = name !== "trace-no-burn"
      if (view === "trace") {
        await page.getByLabel("Chain layout", { exact: true }).selectOption(overlay ? "overlay" : "rows")
        await page.getByRole("checkbox", { name: "Show Burn-in", exact: true }).setChecked(showBurn)
      }
      if (view === "marginal") await page.getByLabel("Display", { exact: true }).selectOption(kind)
      await interactive.waitFor()
      assert.deepEqual(
        await page
          .locator('#parameterList [aria-selected="true"]')
          .evaluateAll((rs) => rs.map((r) => r.dataset.column)),
        columns,
      )
      const isMain = view === "trace" || view === "estimates"
      const main = isMain ? await mainChart(page, view, slots, overlay, showBurn) : undefined
      const display = isMain ? undefined : await panelPaint(page, kind)
      let lastPage
      if (checkPage) {
        await page.evaluate(() => window.resetFigurePaint())
        await click("Next parameter group")
        await interactive.waitFor()
        await page.locator('#trace[data-field="' + columns.at(-1) + '"]').waitFor()
        lastPage = await panelPaint(page, kind)
      }
      assert.ok(
        await interactive.locator("svg text").evaluateAll((texts) =>
          texts.every((t) => {
            const { a, b, c, d } = t.getScreenCTM()
            return Math.hypot(a, d) < 1e-6 || Math.hypot(b, c) < 1e-6
          }),
        ),
        "diagonal interactive SVG label",
      )
      await page.screenshot({ path: join(folder, slug + "-interactive.png") })
      const direct = await writeFigure(slug + "-interactive")
      await interactive.waitFor()
      await click("View settings")
      await click("Publication figure")
      await image.waitFor()
      await page
        .locator(".figure-footer")
        .getByRole("button", { name: /^\d+%$/ })
        .click()
      const zoomOut = page.getByRole("button", { name: "Zoom out", exact: true })
      for (let level = 0; level < 2 && (await zoomOut.isEnabled()); level++) {
        if (!(await image.evaluate((img) => img.clientHeight > img.parentElement.clientHeight + 1))) break
        await zoomOut.click()
      }
      const preview = await image.evaluate(inspectFigure)
      await writeFile(join(folder, slug + ".preview.svg"), preview.svg, { flag: "wx" })
      await page.screenshot({ path: join(folder, slug + ".png") })
      if (await image.evaluate((img) => img.clientHeight > img.parentElement.clientHeight + 1)) {
        await image.evaluate((img) => {
          img.parentElement.scrollTop = img.clientHeight
        })
        await page.screenshot({ path: join(folder, slug + "-bottom.png") })
      }
      const saved = await writeFigure(slug)
      const task = saved.request.task
      const { svg, pdf, ...options } = task.options
      assert.equal(task.action, "trace")
      assert.equal(options.panel, panel)
      if (isMain) assert.equal(options["plot-slots"], slots.join(","))
      if (view === "trace") assert.equal(options[showBurn ? "display-burnin" : "hide-burnin"], "true")
      assert.deepEqual(
        task.inputs,
        slots.map((id) => inputs[id - 1]),
      )
      assert.deepEqual(task.columns, columns)
      assert.ok(
        renders.some((t) => isDeepStrictEqual(t, { ...task, options })),
        "missing matching Rust render task",
      )
      const item = {
        theme,
        name,
        columns,
        slots,
        main,
        display,
        lastPage,
        preview: await digest(join(folder, slug + ".preview.svg")),
        ...saved.hashes,
        angles: [...new Set(preview.angles)],
      }
      report.cases.push(item)
      try {
        assert.ok(preview.svg === saved.svg, "preview blob differs from exported SVG")
        item.panels = compare(kind, preview, saved.pdf, main)
        const parsed = await page.evaluate(inspectFigure, direct.svg)
        item.interactive = { ...direct.hashes, panels: compare(kind, parsed, direct.pdf, main) }
        if (!checkPage) {
          assert.equal(item.interactive.svg, item.svg, "interactive export and publication SVG differ")
          assert.equal(item.interactive.pdf, item.pdf, "interactive export and publication PDF differ")
        }
        if (checkPage) {
          assert.equal(options["plot-columns"], "1/9")
          assert.equal(direct.request.task.options["plot-columns"], "9/9")
          assert.deepEqual(direct.request.task.columns, columns.slice(-1))
          comparePanelPaint([{ paint: [...display[0].paint, ...lastPage[0].paint] }], preview.panels)
          comparePanelPaint(lastPage, parsed.panels)
          assert.deepEqual(
            new Set(parsed.panels[0].paint.map((p) => p[1])),
            new Set([style.discrete[8]]),
            "last page palette",
          )
        } else if (display) {
          comparePanelPaint(display, preview.panels)
          comparePanelPaint(display, parsed.panels)
        }
        if (theme === "dark") {
          const light = report.cases.find((c) => c.name === name && c.theme === "light")
          assert.equal(item.svg, light.svg, "publication SVG changed with application theme")
          assert.equal(item.pdf, light.pdf, "publication PDF changed with application theme")
          assert.equal(item.interactive.svg, light.interactive.svg, "interactive SVG changed with theme")
          assert.equal(item.interactive.pdf, light.interactive.pdf, "interactive PDF changed with theme")
        }
        console.log("OK", slug, item.panels.length, "panel(s)")
      } catch (error) {
        report.errors.push(slug + " " + error.message)
        console.error("FAIL", slug, error.message)
      }
      await click("View settings")
      await click("Back to Tracer")
      await page.locator('#trace[data-tab="' + view + '"]').waitFor()
    }
  }
  delete report.activeCase
  assert.equal(report.cases.length, cases.length * 2)
  assert.equal(
    writes.length,
    2 * report.cases.length,
    "both interactive and publication exports are required",
  )
  assert.deepEqual(
    await fingerprints(),
    report.hashes,
    "GUI, worker, styles, or inputs changed during the run",
  )
  assert.equal(report.errors.length, 0, "publication regression, see report.json")
  const panels = report.cases.flatMap((c) => [...c.panels, ...c.interactive.panels])
  report.summary = {
    cases: report.cases.length,
    svgPdfPairs: writes.length,
    panels: panels.length,
    operations: panels.reduce((n, p) => n + p.operations, 0),
    maxPdfEdgeDifference: Math.max(...panels.map((p) => Math.abs(p.pdfRect[2] - p.pdfRect[3]))),
  }
  console.log(report.summary)
} catch (error) {
  report.errors.push(error.message)
  if (page && !page.isClosed()) await page.screenshot({ path: join(folder, "failure.png") }).catch(() => {})
  throw error
} finally {
  await browser?.close()
  worker.stdin.end()
  await writeFile(join(folder, "report.json"), JSON.stringify(report, null, 2) + "\n")
}
