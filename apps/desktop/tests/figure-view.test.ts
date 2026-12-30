import { afterEach, describe, expect, it } from "vitest"
import { resetTracerUI, setTracerUI } from "../src/ice/TraceLayout"
import { initial, type Workspace } from "../src/lib/workspace"
import type { Task } from "../src/lib/engine"
import {
  figureDefaults,
  figureForExport,
  plottedLayers,
  registerFigure,
  registerHistory,
} from "../src/lib/figureView"
import { historyTarget, skygridMethod } from "../src/lib/analysis"
import { intervalSegments } from "../src/components/History"

const trace: Task = {
  version: 1,
  inputs: ["sample.log"],
  action: "trace",
  compat: "sophy",
  input_format: "auto",
  burnin: null,
  chain_burnin: {},
  thin: 1,
  columns: ["alpha"],
  output: null,
  format: "json",
  threads: 1,
  memory_limit: 2 ** 30,
  temp_dir: ".",
  temp_limit: 2 ** 30,
  options: { panel: "histogram" },
}
const w: Workspace = { ...initial, screen: "Traces", tracerTab: "marginal" }
const layers = [
  { index: 2, caption: "alpha", pane: "a" },
  { index: 3, caption: "beta", pane: "b" },
  { index: 6, caption: "gamma", pane: "a" },
  { index: 8, caption: "delta", pane: "c" },
]
afterEach(resetTracerUI)
describe("Export the active plot", () => {
  it("preserves original layer colour IDs and both axes of the remaining facets", () => {
    expect(
      plottedLayers(layers, { beta: false }, ["10..20", "30..40", "50..60"], ["0..2", "0..7", "0..19"])
        .options,
    ).toEqual({
      "plot-layers": "2,6,8",
      "plot-x-ranges": "10..20,50..60",
      "plot-y-ranges": "0..2,0..19",
    })
    expect(plottedLayers(layers, { alpha: false, beta: false, gamma: false, delta: false }).empty).toBe(true)
    expect(plottedLayers(layers, {}, ["1..2", undefined, "3..4"]).options).not.toHaveProperty("plot-x-ranges")
  })
  it("leaves publication mode alone and never picks up a previous canvas", () => {
    setTracerUI({ separateScales: true, labels: false })
    const dispose = registerFigure("marginal", () => ({ options: { "plot-layers": "1" } }))
    const newer = registerFigure("marginal", () => plottedLayers(layers))
    try {
      dispose()
      expect(figureForExport(w, trace, false).options).toEqual({
        "plot-layout": "parameter",
        "plot-layers": "2,3,6,8",
        legend: "none",
      })
      expect(figureForExport(w, trace, true).options).toEqual({})
      expect(figureForExport({ ...w, screen: "Dashboard" }, trace, false).options).toEqual({})
    } finally {
      newer()
    }
    expect(figureForExport(w, trace, false).options).not.toHaveProperty("plot-layers")
  })
  it("keeps exact trace state IDs and changes only the lane ordering", () => {
    const traceTab: Workspace = {
      ...w,
      tracerTab: "trace",
      tracerRange: ["9007199254740992", "9007199254740993"],
    }
    expect(figureDefaults(traceTab, trace)).toEqual({
      "plot-layout": "layer",
      "x-range": "9007199254740992..9007199254740993",
    })
    setTracerUI({ overlay: true })
    expect(figureDefaults(traceTab, trace)["plot-layout"]).toBe("parameter")
  })
  it("collects each visible temporal canvas in Rust order", () => {
    const task: Task = { ...trace, action: "demography", options: {} }
    const disposeB = registerHistory(() => [
      { index: 4, caption: "third", pane: "density", x: "0..3", y: "0..1" },
    ])
    const disposeA = registerHistory(() => [
      { index: 1, caption: "first", pane: "population", x: "2..4", y: "1..100" },
      { index: 3, caption: "second", pane: "population", x: "2..4", y: "1..100" },
    ])
    try {
      expect(figureForExport({ ...w, screen: "Temporal" }, task, false).options).toEqual({
        "plot-layers": "1,3,4",
        "plot-x-ranges": "2..4,0..3",
        "plot-y-ranges": "1..100,0..1",
        legend: "top",
      })
    } finally {
      disposeB()
      disposeA()
    }
  })
  it("keeps the existing profile when editing and selects Tracer for fresh SkyGrid curves", () => {
    expect(skygridMethod(w)).toBe("tracer")
    const fresh = { ...w, ...historyTarget(w, { model: "skygrid" }, undefined, skygridMethod(w)) }
    expect(fresh.compat).toBe("tracer")
    expect(fresh.logs).toBe(w.logs)
    expect(fresh.burnin).toBe(w.burnin)
    expect(skygridMethod({ ...fresh, compat: "sophy" })).toBe("sophy")
    expect(skygridMethod({ ...fresh, compat: "sophy", options: { demography: { model: "skyline" } } })).toBe(
      "tracer",
    )
  })
  it("never draws HPD across an unavailable interval", () => {
    expect(
      intervalSegments([
        { time: 1, lower: 2, upper: 3 },
        { time: 2, lower: 1, upper: null },
        { time: 3, lower: 0, upper: 2 },
      ]),
    ).toEqual([[[1, 2, 3]], [[3, 0, 2]]])
  })
})
