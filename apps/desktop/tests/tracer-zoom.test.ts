import { it, expect } from "vitest"
import { brushRange, validRange, drawingBudget } from "../src/ice/traceZoom"
import { pageColumns } from "../src/ice/traceLayers"

it("anchors a reversed drag in exact state space and rounds only the range edges outward", () => {
  const n = 2n ** 100n
  expect(brushRange(String(n), String(n + 20n), 80, 20, 100)).toEqual([String(n + 4n), String(n + 16n)])
  expect(brushRange("-7", "12", 25, 75, 100)).toEqual(["-3", "8"])
  expect(brushRange("0", "1000", -4, 120, 100)).toEqual(["0", "1000"])
  expect(brushRange("0", "1000", 45, 48, 100)).toBeUndefined()
  expect(brushRange("1", "1", 10, 95, 100)).toBeUndefined()
  expect(validRange(["-9", "1"], "-9", "12")).toBe(true)
  expect(validRange(["2", "1"], "-9", "12")).toBe(false)
  expect(validRange(["1e2", "500"], "-9", "500")).toBe(false)
})

it("keeps chart requests bounded and independent of parameter-dependent axis labels", () => {
  expect(drawingBudget(621, 1)).toBe(576)
  expect(drawingBudget(604, 1)).toBe(drawingBudget(621, 1))
  expect(drawingBudget(621, 2)).toBeGreaterThan(drawingBudget(621, 1))
  expect(drawingBudget(4096, 3)).toBe(2048)
})

it("keeps every selected name visible across bounded plot pages and overlaps short matrix tails", () => {
  const names = Array.from({ length: 17 }, (_, i) => "col" + i)
  expect(pageColumns(names, "estimates", 8).names).toBe(names)
  expect(pageColumns(names, "marginal", 8).names).toEqual(names.slice(8, 16))
  expect(pageColumns(names, "trace", 16).names).toEqual(names.slice(16))
  expect(pageColumns(names, "joint", 16).names).toEqual(names.slice(14))
  expect(pageColumns(names.slice(0, 2), "joint", 0).names).toEqual(names.slice(0, 2))
})
