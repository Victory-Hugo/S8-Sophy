import { describe, expect, it } from "vitest"
import { actions, type Action, type Catalog, type Spec, type Task } from "../src/lib/engine"
import { translator } from "../src/lib/i18n"
import { display } from "../src/lib/format"
import { inputSpecs, outputSpecs, setField } from "../src/lib/options"
import { chainPalette, chainVariables, palette } from "../src/lib/palette"
import { layers } from "../src/lib/series"
import { distanceRows, lagRows } from "../src/lib/topology"
import { binding, bindRole, modelOptions, modelRoles, selectedModels } from "../src/lib/history"
import { openProject } from "../src/lib/project"
import { readRequest, taskJson } from "../src/lib/request"
import {
  action,
  columnTask,
  fileName,
  guessKind,
  initial,
  makeTask,
  type Workspace,
} from "../src/lib/workspace"

// Transport metadata only. The separate browser suite exercises the released
// executable and compares the actual result cells against an independent CLI run.
const defaults: Task = {
  version: 1,
  inputs: [],
  action: "analyse",
  burnin: null,
  chain_burnin: {},
  columns: [],
  thin: 1,
  compat: "sophy",
  input_format: "auto",
  output: null,
  format: "json",
  options: {},
  threads: 2,
  memory_limit: 1024 ** 3,
  temp_limit: 1024 ** 3,
  temp_dir: ".",
}
const specs: Spec[] = [
  { name: "pdf", value: "PATH", help: "PDF destination" },
  { name: "common-prefix", value: "", help: "Align chains" },
  { name: "filter", value: "RULES", help: "Conditional posterior" },
]
const catalog: Catalog = {
  version: "0.0.1",
  defaults,
  outputs: ["pdf", "mapping", "tree-output"],
  actions: Object.fromEntries(actions.map((a) => [a, specs])) as Record<Action, Spec[]>,
}
const workspace: Workspace = {
  ...initial,
  screen: "Traces",
  logs: [
    { path: "out.log", enabled: false },
    { path: "B.log", enabled: true, burnin: { samples: 3 } },
    { path: "A.log", enabled: true },
  ],
  trees: [{ path: "post.trees", enabled: true }],
  selected: ["x", "z"],
  format: "delphy",
  compat: "beast2",
}
describe("workspace → Rust request", () => {
  it("preserves chain order and indexes overrides after exclusions", () => {
    expect(makeTask(workspace, catalog)).toMatchObject({
      inputs: ["B.log", "A.log"],
      action: "trace",
      thin: 1,
      chain_burnin: { "1": { samples: 3 } },
      burnin: { percent: 10 },
      columns: ["x", "z"],
      input_format: "delphy",
      compat: "beast2",
      options: { panel: "trace" },
      output: null,
    })
  })
  it("routes each workspace to the shared action", () => {
    for (const [screen, expected] of Object.entries({
      Traces: "trace",
      Distributions: "trace",
      Estimates: "analyse",
      Combine: "combine",
      Diagnostics: "trace",
      Demography: "demography",
      Trees: "annotate",
      Monitor: "monitor",
    }))
      expect(action({ ...workspace, screen: screen as Workspace["screen"] })).toBe(expected)
    expect(action({ ...workspace, screen: "Trees", treeAction: "treetrace" })).toBe("treetrace")
  })
  it("does not send parameters or chain overrides from log views to a tree task", () => {
    const tree = makeTask(
      { ...workspace, screen: "Trees", options: { annotate: { "fixed-topology": "true" } } },
      catalog,
    )
    expect(tree).toMatchObject({
      inputs: ["post.trees"],
      columns: [],
      chain_burnin: {},
      options: { "fixed-topology": "true" },
    })
    const combine = makeTask({ ...workspace, screen: "Combine", combineKind: "trees" }, catalog)
    expect(combine.options.trees).toBe("true")
  })
  it("allows summary projections and keeps unsupported output paths out of previews", () => {
    const task = makeTask(
      {
        ...workspace,
        screen: "Estimates",
        useAll: false,
        options: { analyse: { pdf: "out.pdf", filter: "y=3..8" } },
      },
      catalog,
    )
    expect(task.columns).toEqual(workspace.selected)
    expect(task.options).toEqual({ filter: "y=3..8" })
  })
  it("preserves exact server paths across platforms", () => {
    for (const path of ["C:\\results\\run.trees.gz", "/srv/inputs/run.trees.gz"]) {
      expect(fileName(path)).toBe("run.trees.gz")
      expect(guessKind(path)).toBe("trees")
    }
    expect(guessKind("quoted name.log.gz")).toBe("logs")
  })
  it("keeps the directory resolution contract in header requests", () => {
    const task = makeTask(workspace, catalog)
    const options = { recursive: "true", "particle-dir": "/data", particles: "8", filter: "n0=1..2" }
    expect(columnTask({ ...task, options })).toMatchObject({
      options: { recursive: "true" },
      columns: [],
      burnin: null,
      chain_burnin: {},
      thin: 1,
    })
    expect(columnTask({ ...task, action: "combine", options }).options).toEqual({
      "particle-dir": "/data",
      particles: "8",
    })
    const discovery = setField(options, "discover", "true")
    expect(columnTask({ ...task, action: "combine", options: discovery }).options).toEqual({
      discover: "true",
    })
  })
  it("keeps conflicting controls exclusive", () => {
    expect(setField({ renumber: "true" }, "renumber-step", "500")).toEqual({ "renumber-step": "500" })
    expect(setField({ external: "true" }, "fixed-topology", "true")).toEqual({ "fixed-topology": "true" })
    expect(setField({ mapping: "a.tsv" }, "audit", "b.tsv")).toEqual({ audit: "b.tsv" })
    expect(inputSpecs(catalog, "trace").map((s) => s.name)).toEqual(["common-prefix", "filter"])
    expect(outputSpecs(catalog, "trace").map((s) => s.name)).toEqual(["pdf"])
  })
})
describe("project persistence", () => {
  const layout = { nav: false, rail: true, inspector: false, publication: false }
  const project = { workspace, layout, host: "" }
  it("round-trips all workspace and layout settings", () => {
    expect(openProject(JSON.parse(JSON.stringify(project)), catalog, "")).toEqual({ w: workspace, layout })
  })
  it("rejects server paths outside their original context", () => {
    expect(() => openProject({ ...project, host: "server" }, catalog, "")).toThrow(/SSH/)
    expect(() => openProject(project, catalog, "server")).toThrow(/local/)
  })
  it("refuses unknown fields, versions, outputs and malformed inputs", () => {
    for (const patch of [
      { version: 2 },
      { extra: true },
      { screen: "Nowhere" },
      { logs: [{}] },
      { options: { trace: { pdf: "out.pdf" } } },
      { options: { trace: { unknown: "1" } } },
      { thin: 0 },
      { options: { trace: { "common-prefix": "on" } } },
      { logs: [workspace.logs[0], workspace.logs[0]] },
    ]) {
      expect(() => openProject({ ...project, workspace: { ...workspace, ...patch } }, catalog, "")).toThrow()
    }
  })
})
describe("demographic model controls", () => {
  it("preserves order and role expressions in a temporal overlay", () => {
    const names = ["constant", "exponential", "time-density"]
    const draft = bindRole(bindRole({}, "rate", "neg(rateLog)"), "n0", "const:200")
    const { options } = modelOptions(draft, names, true)
    expect(options).toEqual({
      model: "temporal",
      overlay: names.join(","),
      map: "rate=neg(rateLog),n0=const:200",
    })
    expect(selectedModels(options)).toEqual(names)
    expect(modelRoles(names, "sophy")).toEqual(["n0", "rate"])
    expect(binding(options, "rate")).toBe("neg(rateLog)")
    expect(bindRole(options, "n0", "").map).toBe("rate=neg(rateLog)")
  })
  it("lists bindings and incompatible options when changing models", () => {
    expect(modelRoles(["two-epoch"], "tracer")).toContain("n2")
    expect(modelRoles(["two-epoch"], "sophy")).not.toContain("n2")
    const { options, removed } = modelOptions(
      { model: "temporal", overlay: "skyline", trees: "a.trees", pairing: "strict", bins: "45" },
      ["exponential"],
      false,
    )
    expect(removed).toEqual(["trees", "pairing"])
    expect(options).toEqual({ model: "exponential", bins: "45" })
  })
})
describe("CLI request exchange", () => {
  it("round-trips the entire i128 state range without JS arithmetic", () => {
    const states = "-170141183460469231731687303715884105728"
    const task = { ...defaults, burnin: { states }, chain_burnin: { "1": { states } } }
    const config = taskJson(task)
    expect(config).toContain('"states": ' + states)
    expect(readRequest(config, catalog)).toMatchObject({
      burnin: { states },
      chain_burnin: { "1": { states } },
    })
  })
  it("preserves quoted strings that look like config keys", () => {
    const name = 'a file "states": 98765432100123456789, end'
    expect(readRequest(taskJson({ ...defaults, inputs: [name] }), catalog).inputs).toEqual([name])
  })
  it("canonicalizes leading zeroes without rounding exact state anchors", () => {
    const source = taskJson({
      ...defaults,
      burnin: { states: "-0001" },
      chain_burnin: { "1": { states: "009007199254740993" } },
    })
    expect(readRequest(source, catalog)).toMatchObject({
      burnin: { states: -1 },
      chain_burnin: { "1": { states: "9007199254740993" } },
    })
  })
  it("suppresses pasted destinations, never rounds other unsafe numbers", () => {
    expect(readRequest('{"output":"x","options":{"mapping":"y","filter":"a"}}', catalog)).toEqual({
      options: { filter: "a" },
    })
    expect(() => readRequest('{"thin":9007199254740995}', catalog)).toThrow()
    expect(() => readRequest("[]", catalog)).toThrow()
  })
})
describe("presentation", () => {
  it("preserves exact source states and leaves unavailable RF fields empty", () => {
    const state = "9007199254740993"
    expect(distanceRows({ chain: 2, distance_trace: [{ source: { index: 11, state } }] })).toEqual([
      { chain: 2, index: 11, state, symmetric_rf: undefined, x_one_sided_rf: undefined },
    ])
    expect(lagRows({ chain: 2, lag_pairs: [1], lag_squares: [0], rho: [] }, 512)[0]).toMatchObject({
      lag: 512,
      pairs: 1,
      lag_squares: 0,
      rho: undefined,
    })
  })
  it("distinguishes credibility intervals from lists of clades", () => {
    expect(display([1, 2], false, "hpd95")).toBe("1 – 2")
    expect(display([1, 2], false, "clade")).toBe("[1, 2]")
    expect(
      display(
        [
          [1, 2],
          [3, 4],
        ],
        false,
        "rf",
      ),
    ).toBe("[[1, 2], [3, 4]]")
  })
  it("allows translated labels with an English fallback", () => {
    const t = translator({ Trees: "Arbres" })
    expect(t("Trees")).toBe("Arbres")
    expect(t("Monitor")).toBe("Monitor")
  })
  it("uses the publication color order and interpolates after eleven groups", () => {
    expect(palette(2)).toEqual(["#0072b2", "#d55e00"])
    expect(palette(3)).toEqual(["#0072b2", "#009e73", "#d55e00"])
    expect(palette(4)).toEqual(["#0072b2", "#56b4e9", "#f5c710", "#d55e00"])
    expect(palette(5)).toEqual(["#0072b2", "#56b4e9", "#009e73", "#f5c710", "#d55e00"])
    expect(palette(7)[6]).toBe("#8ecae6")
    expect(palette(21).filter((_, i) => i % 2 === 0)).toEqual(palette(11))
  })
  it("separates overlaid chains by color and line style by default", () => {
    const metadata = [
      { chain: 1, column: "x" },
      { chain: 2, column: "x" },
    ]
    const rows = [{ layers: metadata, preview: [{ label: "1 · x" }, { label: "2 · x" }] }]
    const automatic = layers(rows)
    expect(automatic.map((s) => [s.chainContrast, s.colorGroup, s.traceIndex])).toEqual([
      [true, 0, 0],
      [true, 1, 1],
    ])
    expect(chainPalette(2)).toEqual(["#0072b2", "#d55e00"])
    expect(chainPalette(8).slice(6)).toEqual(chainPalette(2))
    expect(Object.values(chainVariables)).toEqual(chainPalette(6))
    expect(layers(rows, "trace").map((s) => s.colorGroup)).toEqual([0, 0])
  })
})
