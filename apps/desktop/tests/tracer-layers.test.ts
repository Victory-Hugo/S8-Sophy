import { expect, it } from "vitest"
import { indexByColumn, tableNames, typeCode } from "../src/ice/traceIndex"
import {
  alignedFrequencies,
  distributionGroups,
  pageColumns,
  panelLayers,
  type Layer,
} from "../src/ice/traceLayers"

it("sorts skygrid suffixes numerically and filters ESS before sorting with missing estimates last", () => {
  const names = ["skygrid.logPopSize12", "skygrid.logPopSize2", "skygrid.logPopSize10", "posterior"]
  const rows = indexByColumn([
    { column: names[0], ess: 199.99 },
    { column: names[1], ess: 200 },
    { column: names[2], ess: null },
    { column: names[3], ess: 17 },
  ])
  expect(tableNames(names, rows, "skyGRID", "statistic", false)).toEqual([names[1], names[2], names[0]])
  expect(tableNames(names, rows, "", "ess", false, "below", 200)).toEqual([names[3], names[0]])
  expect(tableNames(names, rows, "", "ess", true)).toEqual([names[1], names[0], names[3], names[2]])
  expect(tableNames(names, rows, "", "ess", true, "missing")).toEqual([names[2]])
  expect(tableNames(names, rows, "", "ess", true, "available")).toEqual([names[1], names[0], names[3]])
  expect(tableNames(names, rows, "posterior", undefined, false, "below", 17)).toEqual([])
  expect(typeCode("categorical")).toBe("C")
  expect(typeCode("Real")).toBe("R")
})

it("covers each selected name on all chart pages, including matrix tails", () => {
  const names = Array.from({ length: 77 }, (_, i) => String(i))
  for (const tab of ["trace", "marginal", "joint"]) {
    for (let length = 1; length <= names.length; length++) {
      const selection = names.slice(0, length)
      const step = tab === "joint" ? 16 : 8
      const seen = new Set<string>()
      for (let i = 0; i < length; i += step) {
        const page = pageColumns(selection, tab, i)
        expect(page.names.length).toBeLessThanOrEqual(step)
        if (tab === "joint" && length > 2) expect(page.names.length).toBeGreaterThanOrEqual(3)
        for (const name of page.names) seen.add(name)
      }
      expect(Array.from(seen)).toEqual(selection)
    }
  }
})

it("reads matrix coefficients and Rust slot numbers without replacing undefined cells by zero", () => {
  const first = { kind: "correlation", column: "a", chain: 1, label: "a" }
  const second = { ...first, chain: 2, label: "b" }
  const layers = panelLayers(
    [
      {
        layers: [first, second],
        preview: [
          {
            label: "b",
            points: [
              [0, 1],
              [1, null],
            ],
          },
          {
            label: "a",
            points: [
              [0, 1],
              [1, 0],
            ],
          },
        ],
        preview_omitted_layers: 2,
      },
    ],
    [1, 4],
  )
  expect(layers?.layers.map((l) => l.chain)).toEqual([4, 1])
  expect(layers?.layers.map((l) => l.samples[1][1])).toEqual([null, 0])
  expect(layers?.omitted).toBe(2)
  expect(panelLayers([], [])).toBeUndefined()
})

it("keeps categorical probabilities separate from densities and aligns chains by label", () => {
  const a: Layer = {
    kind: "bar",
    column: "location",
    x_labels: ["B", "A"],
    samples: [
      [0, 0.3],
      [1, 0.7],
    ],
    label: "location",
    caption: "Chain 1",
    unit: "",
    group: null,
    chain: 1,
    count: 10,
    width: null,
    relative: false,
    y_labels: [],
    summary: null,
  }
  const b: Layer = {
    ...a,
    chain: 2,
    x_labels: ["A", "C", "B"],
    samples: [
      [0, 0.2],
      [1, 0.7],
      [2, 0.1],
    ],
  }
  const c = { ...a, column: "another" }
  const density = { ...a, kind: "kde", column: "posterior", x_labels: [] }
  const groups = distributionGroups([a, density, b, c])
  expect(groups.map((g) => g.layers)).toEqual([[density], [a, b], [c]])
  const aligned = alignedFrequencies(groups[1].layers)
  expect(aligned[0].x_labels).toEqual(["B", "A", "C"])
  expect(aligned[1].samples).toEqual([
    [1, 0.2],
    [2, 0.7],
    [0, 0.1],
  ])
  expect(b.samples).toEqual([
    [0, 0.2],
    [1, 0.7],
    [2, 0.1],
  ])
  expect(alignedFrequencies(groups[0].layers)).toBe(groups[0].layers)
})
