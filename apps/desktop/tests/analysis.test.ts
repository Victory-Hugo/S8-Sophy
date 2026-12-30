import { describe, expect, it } from "vitest"
import {
  activeGrid,
  analysisLabels,
  emptyTemporal,
  gridError,
  gridFields,
  historyTarget,
  modelNames,
  sourceOptions,
  temporalTitle,
  withGrid,
} from "../src/lib/analysis"
import { type Layer, layersOf, withLayers, layerTitles, applyLayer, sharedOptions } from "../src/lib/temporal"
import { initial, makeTask, type Workspace } from "../src/lib/workspace"
import { openProject } from "../src/lib/project"
import { get, change, update } from "../src/lib/store"
import type { Catalog } from "../src/lib/engine"

const base = { model: "temporal", bins: "25", "time-range": "0..8" }
const traces: Workspace = {
  ...initial,
  screen: "Traces",
  name: "Window test",
  logs: [
    { path: "skip", enabled: false },
    { path: "log", enabled: true, burnin: { samples: 4 } },
  ],
  selected: ["posterior"],
  thin: 3,
  options: { trace: { filter: "x=1..2", panel: "scatter", types: "tag=categorical" } },
}
const catalog = {
  outputs: [],
  defaults: {},
  actions: {
    demography: [
      "model",
      "overlay",
      "bins",
      "time-range",
      "filter",
      "types",
      "trees",
      "map",
      "density-column",
    ].map((name) => ({ name, value: "VAL", help: "" })),
    trace: ["filter", "panel", "types"].map((name) => ({ name, value: "VAL", help: "" })),
  },
} as unknown as Catalog

describe("Analysis menu and grid", () => {
  it("uses the SkyGrid age and keeps an inactive range out of the request", () => {
    expect(gridFields({}, true)).toEqual({ bins: "100", min: "", max: "", youngest: "0.0", direction: "" })
    expect(gridFields({}).youngest).toBe("")
    const saved = {
      "age-of-youngest": "2025",
      "time-range": "1900..2025",
      bins: "77",
      "max-height": "median",
    }
    const grid = gridFields(saved, true)
    expect(withGrid(saved, activeGrid(grid, true))).toEqual(saved)
    const automatic = activeGrid(grid, false)
    expect(withGrid(saved, automatic)).toEqual({
      "age-of-youngest": "2025",
      bins: "77",
      "max-height": "median",
    })
    expect(gridError(automatic, true)).toContain("both")
    expect(activeGrid(grid, true)).toEqual(grid)
  })
  it("exposes the ten menu choices and 16 demographic parameterizations", () => {
    expect(Object.keys(analysisLabels)).toHaveLength(10)
    expect(Object.keys(modelNames)).toHaveLength(16)
  })
  it("copies selected inputs into their own grid and preserves the source tool", () => {
    const previous = get()
    try {
      update({ w: traces, tools: {} })
      change(historyTarget(traces, { ...sourceOptions(traces), ...base }, "Run A"))
      const target = get().w
      expect(temporalTitle(target)).toBe("Run A")
      expect(emptyTemporal(target)).toBe(true)
      expect(makeTask(target, catalog)).toMatchObject({
        action: "demography",
        inputs: ["log"],
        chain_burnin: { "1": { samples: 4 } },
        columns: [],
        thin: 3,
      })
      expect(target.options.demography).toEqual({ ...base, filter: "x=1..2", types: "tag=categorical" })
      change({ screen: "Traces" })
      change({ logs: [{ path: "other", enabled: true }] })
      expect(get().w.selected).toEqual(["posterior"])
      change({ screen: "Temporal" })
      expect(get().w.logs).toEqual(traces.logs)
      expect(get().w.options.demography).toEqual(target.options.demography)
    } finally {
      update(previous, true)
    }
  })
  it("requires a complete, ascending explicit time axis and retains calendar inputs", () => {
    for (const [bins, range] of [
      ["1", "0..8"],
      ["2001", "0..8"],
      ["3", "3..2"],
      ["99", "1.."],
      ["20", ""],
    ])
      expect(gridError(gridFields({ bins, "time-range": range }), true)).not.toBe("")
    const calendar = {
      bins: "2000",
      "time-range": "2019-07-01..2025-01-01",
      "age-of-youngest": "2025-03-01",
      direction: "calendar",
    }
    expect(gridError(gridFields(calendar), true)).toBe("")
    expect(withGrid({}, gridFields(calendar))).toEqual(calendar)
    expect(gridError(gridFields({}), false)).toBe("")
  })
})

describe("Temporal curve bindings", () => {
  const simple = {
    ...base,
    overlay: "constant,skyline,time-density",
    map: "n0=pop",
    "density-column": "t1",
    trees: "chain.trees",
    groups: "size",
  }
  it("keeps the original compact syntax when the layers can share it", () => {
    expect(withLayers(simple, layersOf(simple))).toEqual(simple)
    const single = withLayers(simple, [{ model: "constant" }])
    expect(single).toEqual({ ...base, overlay: "constant" })
    expect(withLayers(simple, [])).toEqual(base)
  })
  it("never overwrites earlier density or population bindings on Add", () => {
    const twice = applyLayer(simple, { ...sharedOptions(simple), "density-column": "t2" }, "time-density")
    const three = applyLayer(twice, { ...sharedOptions(twice), map: "n0=other" }, "constant")
    expect(three.trees).toBe(simple.trees)
    expect(three.map).toBeUndefined()
    expect(three["density-column"]).toBeUndefined()
    expect(layerTitles(layersOf(three))).toEqual([
      "constant",
      "skyline",
      "time-density",
      "time-density #2",
      "constant #2",
    ])
    const edit = applyLayer(three, { ...sharedOptions(three), "density-column": "t3" }, "time-density", 2)
    expect(layersOf(edit)).toEqual([
      { model: "constant", map: "n0=pop" },
      { model: "skyline", groups: "size" },
      { model: "time-density", "density-column": "t3" },
      { model: "time-density", "density-column": "t2" },
      { model: "constant", map: "n0=other" },
    ])
    const w = { ...traces, ...historyTarget(traces, edit, "Overlay") }
    expect(openProject({ workspace: w, host: "" }, catalog, "").w).toEqual(w)
  })
  it("isolates an explicit population binding from another auto-detected model", () => {
    const layers: Layer[] = [{ model: "constant", map: "n0=other" }, { model: "exponential" }]
    const options = withLayers(base, layers)
    expect(layersOf(options)).toEqual(layers)
    expect(options.map).toBeUndefined()
  })
  it("rejects malformed or foreign curve records while loading a project", () => {
    for (const overlay of [
      "[{",
      '["fake"]',
      '[{"model":"constructor"}]',
      '[{"model":"constant","output":"a"}]',
      '[{"model":"time-density","density-column":42}]',
    ]) {
      const w = { ...traces, ...historyTarget(traces, { ...base, overlay }, "Overlay") }
      expect(() => openProject({ workspace: w, host: "" }, catalog, "")).toThrow()
    }
  })
})
