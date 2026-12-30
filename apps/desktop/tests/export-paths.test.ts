import { describe, expect, it } from "vitest"
import type { Catalog, Task } from "../src/lib/engine"
import { chooseOutput, exportPaths, initialFormat, selectedOutputs } from "../src/lib/exportPaths"
import { initial, makeTask } from "../src/lib/workspace"

const specs = ["raw-trace", "selected-trace", "panel-data", "pdf", "svg"].map((name) => ({ name }))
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
  outputs: specs.map((s) => s.name),
  version: "0.0.1",
}
const trace = makeTask(
  {
    ...initial,
    screen: "Traces",
    logs: [
      { path: "/skip/ignored.log", enabled: false },
      { path: "/server/results/run.02.log.gz", enabled: true },
      { path: "/another/run.01.log", enabled: true },
    ],
  },
  catalog,
)
const empty = { checked: {}, edits: {} }

describe("Export file names", () => {
  it("uses the first included chain and keeps every trace destination distinct", () => {
    const { defaults } = exportPaths(trace, "json", specs, false, "estimates")
    expect(defaults).toEqual({
      primary: "/server/results/run.02.trace-estimates.json",
      "raw-trace": "/server/results/run.02.trace-estimates.raw-trace.tsv",
      "selected-trace": "/server/results/run.02.trace-estimates.selected-trace.tsv",
      "panel-data": "/server/results/run.02.trace-estimates.panel-data.tsv",
      pdf: "/server/results/run.02.trace-estimates.pdf",
      svg: "/server/results/run.02.trace-estimates.svg",
    })
    expect(trace.output).toBeNull()
    expect(trace.options).toEqual({ panel: "trace" })
  })

  it.each([
    ["/first.log", "/first.trace.json"],
    ["../runs/one.txt", "../runs/one.trace.json"],
    ["./.sample.log.gz", "./.sample.trace.json"],
    ["single", "single.trace.json"],
    ["C:\\Runs 1\\组甲.log", "C:\\Runs 1\\组甲.trace.json"],
    ["D:\\data/round 2\\run.log.GZ", "D:\\data/round 2\\run.trace.json"],
    ["\\\\host\\share\\run.1.log", "\\\\host\\share\\run.1.trace.json"],
    ["//host/share/mix\\run.1.log", "//host/share/mix\\run.1.trace.json"],
  ])("preserves the input directory for %s", (source, expected) => {
    expect(exportPaths({ ...trace, inputs: [source] }, "json").defaults.primary).toBe(expected)
  })

  it("keeps long Unicode file names within the component limit", () => {
    const source = "/inputs/" + "链".repeat(53) + "🧬".repeat(21) + ".log"
    const { defaults } = exportPaths({ ...trace, inputs: [source] }, "json", specs, false, "marginal")
    for (const path of Object.values(defaults)) {
      expect(path.startsWith("/inputs/" + "链".repeat(53) + ".")).toBe(true)
      expect(new TextEncoder().encode(path.slice("/inputs/".length)).length).toBeLessThanOrEqual(255)
    }
  })

  it("respects particle roots and directory discovery", () => {
    const combine: Task = {
      ...trace,
      action: "combine",
      inputs: ["run.log"],
      options: { "particle-dir": "D:\\runs" },
    }
    expect(exportPaths(combine, "native").defaults.primary).toBe("D:\\runs\\run.merged.log")
    const discovery = { ...combine, inputs: ["/runs/one"], options: { discover: "true", trees: "true" } }
    expect(exportPaths(discovery, "native").defaults.primary).toBe("/runs/one/merged.trees")
    expect(exportPaths(discovery, "json", [], true).defaults.primary).toBe("/runs/one/combine.json")
    const recursive = { ...trace, options: { recursive: "true" } }
    expect(exportPaths(recursive, "tsv").defaults.primary).toBe("/server/results/run.02.trace.tsv")
    expect(exportPaths({ ...recursive, inputs: ["../logs/"] }, "json").defaults.primary).toBe(
      "../logs/trace.json",
    )
  })

  it("distinguishes models and ignores unsafe user-entered suffixes", () => {
    const task: Task = { ...trace, action: "demography", options: { model: "skygrid" } }
    expect(exportPaths(task, "tsv").defaults.primary).toBe("/server/results/run.02.demography-skygrid.tsv")
    task.options.model = "..\\elsewhere/plot"
    expect(exportPaths(task, "tsv").defaults.primary).toBe("/server/results/run.02.demography.tsv")
  })

  it("preserves tool format defaults and chooses the correct extensions for non-trace tasks", () => {
    const tree: Task = { ...trace, inputs: ["trees/post.trees.gz"], action: "annotate" }
    expect(initialFormat(tree)).toBe("json")
    expect(initialFormat(tree, "custom.tree")).toBe("native")
    expect(initialFormat({ ...trace, action: "combine" })).toBe("native")
    expect(initialFormat({ ...trace, action: "analyse", options: { fields: "mean" } }, "a.tsv")).toBe("tsv")
    expect(exportPaths(tree, "native", [{ name: "tree-output" }, { name: "tree-summary" }]).defaults).toEqual(
      {
        primary: "trees/post.annotate.tree",
        "tree-output": "trees/post.annotate.tree-output.tree",
        "tree-summary": "trees/post.annotate.tree-summary.json",
      },
    )
    expect(
      exportPaths({ ...trace, action: "monitor" }, "json", [{ name: "snapshot-config" }]).defaults,
    ).toEqual({
      primary: "/server/results/run.02.monitor.json",
      "snapshot-config": "/server/results/run.02.monitor.snapshot-config.json",
    })
  })
})

describe("Export selection", () => {
  const { defaults } = exportPaths(trace, "json", specs)
  it("does not write suggestions until selected and can export just one figure", () => {
    expect(selectedOutputs(defaults, empty)).toEqual({ output: "", paths: {} })
    for (const key of ["svg", "pdf"]) {
      expect(selectedOutputs(defaults, chooseOutput(empty, key, true))).toEqual({
        output: "",
        paths: { [key]: defaults[key] },
      })
    }
  })

  it("updates automatic extensions but retains explicit destinations through format changes and toggles", () => {
    const tsv = exportPaths(trace, "tsv", specs).defaults
    let state = chooseOutput(empty, "primary", true)
    expect(selectedOutputs(tsv, state).output).toBe("/server/results/run.02.trace.tsv")
    state = chooseOutput(state, "primary", "../custom.txt.gz")
    state = chooseOutput(state, "pdf", "figure.pdf")
    state = chooseOutput(state, "primary", false)
    expect(selectedOutputs(defaults, state)).toEqual({ output: "", paths: { pdf: "figure.pdf" } })
    state = chooseOutput(state, "primary", true)
    expect(selectedOutputs(tsv, state).output).toBe("../custom.txt.gz")
    state = chooseOutput(state, "primary", "")
    expect(selectedOutputs(tsv, state).output).toBe("")
    expect(selectedOutputs(defaults, chooseOutput(state, "primary", true)).output).toBe(defaults.primary)
  })

  it("keeps mapping and audit mutually exclusive, preserving either edited path for reuse", () => {
    const fields = { mapping: "mapping.tsv", audit: "audit.tsv" }
    let state = chooseOutput(empty, "mapping", "custom.tsv")
    state = chooseOutput(state, "audit", true)
    expect(selectedOutputs(fields, state).paths).toEqual({ audit: "audit.tsv" })
    expect(selectedOutputs(fields, chooseOutput(state, "mapping", true)).paths).toEqual({
      mapping: "custom.tsv",
    })
  })
})
