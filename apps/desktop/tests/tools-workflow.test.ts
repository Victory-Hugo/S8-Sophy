import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { engine, type Catalog, type Job, type Task } from "../src/lib/engine"
import { openProject } from "../src/lib/project"
import { amendOption, initial, makeTask, tracerTask, type Workspace } from "../src/lib/workspace"
import { pageColumns } from "../src/ice/traceLayers"
import {
  change,
  clearPreviews,
  confirmFiles,
  get,
  previewIdentity,
  readPage,
  retry,
  showPreview,
  stablePreview,
  stop,
  update,
  useApp,
} from "../src/lib/store"

const catalog: Catalog = {
  actions: { analyse: [], trace: [], demography: [], annotate: [], treetrace: [], combine: [], monitor: [] },
  defaults: {
    version: 1,
    inputs: [],
    action: "trace",
    compat: "sophy",
    input_format: "auto",
    burnin: null,
    chain_burnin: {},
    thin: 1,
    columns: [],
    output: null,
    format: "json",
    threads: 2,
    memory_limit: 1024 ** 3,
    temp_dir: ".",
    temp_limit: 1024 ** 3,
    options: {},
  },
  outputs: ["pdf", "svg"],
  version: "0.0.1",
}
const source = (path: string, slot: number) => ({ path, enabled: true, slot })
const trace: Workspace = {
  ...initial,
  screen: "Traces",
  logs: [source("a.log", 1), source("b.log", 2)],
  selected: ["skygrid.logPopSize12", "skygrid.logPopSize13"],
  tracerTab: "trace",
  tracerRange: ["9007199254740993", "9007199254741993"],
  tracerOffset: 0,
}
const request = (w: Workspace) => tracerTask(w, makeTask(w, catalog), 672)

beforeEach(() => {
  useApp.setState({ ...useApp.getInitialState(), catalog, w: trace }, true)
})
afterEach(() => {
  stop()
  clearPreviews()
  vi.restoreAllMocks()
})

describe("per-tool project state", () => {
  it("round-trips chain selection, a zoomed state range, output paths and each tool's view", () => {
    update({ inspector: true, rail: false })
    change({ screen: "Combine" })
    change({
      logs: [{ ...source("merged-input.log", 3), burnin: { samples: 17 } }],
      toolOutput: "merged.log",
      toolLayout: { "Combine.Results.detail": "mapping" },
      burnin: { percent: 20 },
    })
    change({ screen: "Trees" })
    change({ trees: [source("run.trees", 1)], toolOutput: "summary.tree", treeAction: "treetrace" })
    change({ screen: "Settings", name: "Comparison", theme: "dark", resources: { threads: 3 } })
    change({ screen: "Traces" })
    expect(get()).toMatchObject({
      rail: false,
      inspector: true,
      w: { ...trace, name: "Comparison", theme: "dark", resources: { threads: 3 } },
    })
    const document = JSON.parse(JSON.stringify({ host: "", workspace: get().w, tools: get().tools }))
    const restored = openProject(document, catalog, "")
    update({ w: restored.w, tools: restored.tools ?? {} })
    change({ screen: "Combine" })
    expect(get().w).toMatchObject({
      toolOutput: "merged.log",
      toolLayout: { "Combine.Results.detail": "mapping" },
      burnin: { percent: 20 },
    })
    expect(makeTask(get().w, catalog).chain_burnin).toEqual({ "1": { samples: 17 } })
    change({ screen: "Trees" })
    expect(get().w.treeAction).toBe("treetrace")
    expect(get().w.toolOutput).toBe("summary.tree")
    expect(get().w.trees[0].path).toBe("run.trees")
    expect(() => openProject(document, catalog, "other")).toThrow(/Disconnect/)
    document.tools.Traces.w.options.trace = { svg: "forbidden.svg" }
    expect(() => openProject(document, catalog, "")).toThrow(/Invalid project option/)
  })

  it("does not discard small tree files using Tracer sample cutoffs", () => {
    change({ burnin: { samples: 740 }, thin: 7 })
    change({ screen: "Settings" })
    change({ screen: "Trees" })
    expect(get().w.burnin).toEqual(initial.burnin)
    expect(get().w.thin).toBe(initial.thin)
    change({ burnin: { states: "10" } })
    change({ screen: "Traces" })
    expect(get().w.burnin).toEqual({ samples: 740 })
    expect(get().w.thin).toBe(7)
    change({ screen: "Trees" })
    expect(get().w.burnin).toEqual({ states: "10" })
  })

  it("appends a Home import to the target tool, even when another tool was visited last", () => {
    change({ screen: "Combine" })
    change({ logs: [source("independent.log", 1)] })
    change({ screen: "Dashboard" })
    confirmFiles([{ path: "c.log" }, { path: "b.log" }])
    expect(get().w.screen).toBe("Traces")
    expect(get().w.logs.map((s) => s.path)).toEqual(["a.log", "b.log", "c.log"])
    expect(get().w.selected).toEqual(trace.selected)
    expect(get().w.tracerRange).toBeUndefined()
    change({ screen: "Combine" })
    expect(get().w.logs.map((s) => s.path)).toEqual(["independent.log"])
  })

  it("keeps diagnostics and distributions subordinate to the Tracer selection", () => {
    change({ screen: "Diagnostics" })
    change({ selected: ["posterior"] })
    change({ screen: "Distributions" })
    change({ screen: "Traces" })
    expect(get().w.selected).toEqual(["posterior"])
    expect(get().w.tracerTab).toBe("trace")
    expect(Object.keys(get().tools)).toEqual(["Traces"])
  })
})

describe("interactive requests", () => {
  it("sends only the chosen chart group, with unrounded state bounds", () => {
    const selected = Array.from({ length: 77 }, (_, i) => "skygrid.logPopSize" + (i + 1))
    for (const tab of ["trace", "marginal", "joint"] as const) {
      for (const offset of tab === "joint" ? [0, 16, 32, 48, 64] : [0, 8, 16, 24, 32, 40, 48, 56, 64, 72]) {
        const w = { ...trace, selected, tracerTab: tab, tracerOffset: offset }
        const task = request(w)
        expect(task.columns).toEqual(pageColumns(selected, tab, offset).names)
        expect(task.options["workspace-range"]).toBe(
          tab === "trace" ? trace.tracerRange?.join("..") : undefined,
        )
        expect(task.options["workspace-columns"]).toBe(tab === "trace" ? "true" : undefined)
        expect(task.options["pool-marginals"]).toBe(tab === "marginal" ? "true" : undefined)
        if (tab === "marginal") {
          expect(task.options["plot-columns"]).toBe(offset + 1 + "/77")
          expect(tracerTask(w, makeTask(w, catalog), 672, true).options["plot-columns"]).toBe("1/77")
        }
        expect(task.columns.length).toBeLessThanOrEqual(tab === "joint" ? 16 : 8)
        expect(tracerTask(w, makeTask(w, catalog), 672, true).columns).toEqual(selected)
      }
    }
    expect(request({ ...trace, tracerTab: "joint" }).options.panel).toBe("joint")
    expect(
      request({ ...trace, tracerTab: "marginal", tracerCombined: false }).options["pool-marginals"],
    ).toBeUndefined()
  })

  it("keeps the original file ink and visible plot when exporting a filtered chain", () => {
    const logs = [{ ...source("a.log", 1), enabled: false }, source("b.log", 2), source("g.log", 7)]
    for (const tab of ["trace", "estimates"] as const) {
      const w = { ...trace, logs, selected: ["posterior"], tracerTab: tab }
      const work = request(w)
      const publication = tracerTask(w, makeTask(w, catalog), 672, true)
      expect(work.options.workspace).toBe("true")
      expect(publication.options.workspace).toBeUndefined()
      for (const task of [work, publication]) {
        expect(task.options["plot-slots"]).toBe("2,7")
        expect(task.options["numeric-kde"]).toBe(tab === "estimates" ? "true" : undefined)
        expect(task.options.panel).toBe(tab === "estimates" ? "density" : "trace")
      }
    }
  })
  it("clears the opposite visibility flag when toggling the quick Burn-in control", () => {
    let w = trace
    for (const flag of ["display-burnin", "hide-burnin", "display-burnin"]) {
      w = { ...w, options: amendOption(w, "trace", flag, "true") }
      expect(w.options.trace).toStrictEqual({ [flag]: "true" })
      expect(request(w).options[flag]).toBe("true")
    }
  })
  it("shows the same burn-in on screen, in print preview and in the saved plot", () => {
    for (const hide of [true, false]) {
      const w = {
        ...trace,
        options: {
          ...trace.options,
          trace: hide ? { "hide-burnin": "true" } : ({} as Record<string, string>),
        },
      }
      for (const publication of [false, true]) {
        const task = tracerTask(w, makeTask(w, catalog), 672, publication)
        expect(task.options["display-burnin"]).toBe(hide ? undefined : "true")
        expect(task.options["hide-burnin"]).toBe(hide ? "true" : undefined)
      }
    }
  })
  it("preserves valid groups at a short final joint page", () => {
    const selected = Array.from({ length: 17 }, (_, n) => String(n))
    const task = request({ ...trace, selected, tracerTab: "joint", tracerOffset: 16 })
    expect(task.columns).toEqual(["14", "15", "16"])
    expect(task.options.panel).toBe("correlation")
  })
})

// Only empty transport envelopes are supplied here. Scientific agreement is
// checked with the actual Rust engine in the native and browser suites.
describe("bounded preview snapshots", () => {
  const key = (task: Task) => previewIdentity(get().host, get().reload, false, false) + JSON.stringify(task)
  async function stage(id: number, w: Workspace, bytes: number) {
    const task = request(w)
    const job: Job = {
      id,
      bytes,
      status: "ready",
      progress: null,
      pages: 1,
      elapsed_ms: 1,
      generation: 0,
      error: null,
    }
    update({ w, job, previewKey: key(task) })
    await readPage(0, id)
    return key(task)
  }
  it("restores a warmed selection synchronously and invalidates it on host, burn-in or reload changes", async () => {
    const fetch = vi.spyOn(engine, "page").mockResolvedValue({ offset: 0, pages: 1, text: null, data: [] })
    const a = { ...trace, selected: ["x"] },
      b = { ...trace, selected: ["y"] }
    const first = await stage(11, a, 450)
    await stage(12, b, 490)
    change({ selected: ["x"] })
    expect(get()).toMatchObject({ previewKey: first, recalled: true, job: { id: 11 }, pending: false })
    expect(fetch).toHaveBeenCalledTimes(2)
    const id = previewIdentity("", 0, false, false)
    expect(stablePreview(id, request(a))).not.toBe(
      stablePreview(id, request({ ...a, burnin: { samples: 1 } })),
    )
    expect(previewIdentity("remote", 0, false, false)).not.toBe(id)
    retry()
    stop()
    expect(showPreview(first, stablePreview(id, request(a)))).toBe(false)
  })
  it("evicts old results under the byte budget and never admits a single excessive page", async () => {
    vi.spyOn(engine, "page").mockResolvedValue({ offset: 0, pages: 1, text: null, data: [] })
    const keys = []
    for (let i = 0; i < 5; ++i)
      keys.push(await stage(i + 1, { ...trace, selected: [String(i)] }, (i === 4 ? 5 : 4) * 1024 ** 2))
    stop()
    expect(showPreview(keys[0], "")).toBe(false)
    expect(showPreview(keys[4], "")).toBe(false)
    expect(showPreview(keys[3], "")).toBe(true)
  })
})
