import { describe, expect, it } from "vitest"
import { initial, type Source, type Workspace } from "../src/lib/workspace"
import {
  burnValue,
  fillBurnin,
  numberingPatch,
  orderedSources,
  removeSources,
  resamplePatch,
  selectionRange,
  toolOptions,
  treeChoices,
} from "../src/components/ToolModel"

describe("Input file controls", () => {
  const items: Source[] = [
    { path: "a.log", enabled: true },
    { path: "b.log", enabled: false, burnin: { states: "9007199254740993" } },
    { path: "c.log", enabled: true, burnin: { percent: 5 } },
    { path: "d.log", enabled: true },
  ]

  it("preserves integer MCMC states exactly while checking sample and percentage bounds", () => {
    expect(burnValue("states", "9007199254740993")).toEqual({ states: "9007199254740993" })
    expect(burnValue("states", "-1")).toEqual({ states: "-1" })
    expect(burnValue("samples", "9007199254740993")).toBeUndefined()
    expect(burnValue("samples", "-1")).toBeUndefined()
    expect(burnValue("samples", "")).toBeUndefined()
    expect(burnValue("samples", "0")).toEqual({ samples: 0 })
    expect(burnValue("percent", "101")).toBeUndefined()
    expect(burnValue("percent", "10.5")).toBeUndefined()
    expect(burnValue("percent", "10")).toEqual({ percent: 10 })
  })

  it("fills from the first selected row without altering inclusion or other files", () => {
    expect(selectionRange(items, "d.log", 1)).toEqual(["b.log", "c.log", "d.log"])
    const next = fillBurnin(items, new Set(["d.log", "b.log"]))
    expect(next[1].enabled).toBe(false)
    expect(next[2]).toEqual(items[2])
    expect(next[3].burnin).toEqual({ states: "9007199254740993" })
    expect(fillBurnin(items, new Set(["a.log", "b.log"]))[1].burnin).toBeUndefined()
    expect(items[3].burnin).toBeUndefined()
  })

  it("moves slots with files and invalidates stale column names only after losing the active log", () => {
    const next = orderedSources(items, 1, 1)
    expect(next.map((s) => s.slot)).toEqual([1, 3, 2, 4])
    expect(next[2].burnin).toEqual(items[1].burnin)
    expect(orderedSources(items, 0, -1)).toBe(items)
    const w = { ...initial, logs: items, selected: ["rate"] }
    expect(removeSources(w, "logs", new Set(["b.log"])).selected).toBeUndefined()
    const patch = removeSources(w, "logs", new Set(["c.log", "a.log"]))
    expect(patch.logs?.map((s) => s.slot)).toEqual([2, 4])
    expect(patch.selected).toEqual([])
  })
})

describe("Tool request options", () => {
  const w: Workspace = {
    ...initial,
    screen: "Combine",
    thin: 3,
    options: { combine: { "thin-offset": "5", "keep-states": "true", decimal: "true" } },
  }

  it("switches resampling modes without conflicting thinning or stale state anchors", () => {
    const next = { ...w, ...resamplePatch(w, "resample") }
    expect(next.thin).toBe(1)
    expect(next.options.combine).toEqual({ "keep-states": "true", resample: "1", decimal: "true" })
    const anchored = { ...next, options: toolOptions(next, { resample: "50000", "resample-start": "10" }) }
    expect(resamplePatch(anchored, "include-every").options?.combine).toEqual({
      "keep-states": "true",
      "include-every": "1",
      decimal: "true",
    })
    expect(resamplePatch(anchored, "").options?.combine).toEqual({ "keep-states": "true", decimal: "true" })
    expect(numberingPatch(w, true).options?.combine).toEqual({
      "thin-offset": "5",
      renumber: "true",
      decimal: "true",
    })
  })

  it("displays Rust profile defaults without writing a new topology or height", () => {
    const tree: Workspace = { ...initial, screen: "Trees" }
    expect(treeChoices(tree)).toMatchObject({ topology: "mcc", height: "mean" })
    const fx = treeChoices({ ...tree, compat: "beast2" })
    expect(fx).toMatchObject({ topology: "mcc", height: "ca" })
    expect(fx.targets.map(([name]) => name)).toEqual(["mcc", "mscc", "target"])
    const x = treeChoices({ ...tree, compat: "beastx" })
    expect(x).toMatchObject({ topology: "hipstr", height: "mean" })
    expect(x.targets.map(([name]) => name)).toEqual(["hipstr", "mrhipstr", "mcc", "majority", "target"])
    expect(x.heights.map(([name]) => name)).toEqual(["mean", "median", "ca"])
    expect(x.heights[2][1]).toBe("Clade MRCA mean heights")
    expect(fx.heights.map(([name]) => name)).toEqual(["median", "ca", "mean", "keep"])
    expect(
      treeChoices({ ...tree, options: { annotate: { target: "chosen.tree", heights: "MRCA" } } }),
    ).toMatchObject({ topology: "target", height: "ca" })
    expect(tree.options).toEqual({})
  })
})
