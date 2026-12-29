import { expect, it } from "vitest"
import { chainColor, chainDash, extent, stateAxis, valueAxis } from "../src/ice/traceAxis"
import { bracketUnit, burnSummary, interval, pretty, essLabel } from "../src/ice/traceModel"

it("keeps adjacent integer states above the JavaScript safe limit separate", () => {
  const origin = 90071992547409930005n
  const axis = stateAxis(String(origin), String(origin + 20n), 540)
  expect(axis.position(String(origin + 1n))).toBe(1 / 20)
  expect(axis.position(String(origin + 19n))).toBe(19 / 20)
  expect(axis.caption).toContain(String(origin))
  for (const tick of axis.ticks) expect(BigInt(tick.exact) - origin).toBe(BigInt(tick.label))
})

it("places irregular states in shared coordinates without extending shorter chains", () => {
  const axis = stateAxis("-1000", "9000", 640)
  expect(axis.position("0")).toBe(0.1)
  expect(axis.position("700")).toBe(0.17)
  expect(axis.position("4000")).toBe(0.5)
  expect(axis.position("9000")).toBe(1)
  expect(stateAxis("4", "4", 230).position("4")).toBe(0.5)
  expect(stateAxis("0", "40000000", 480).ticks.at(-1)?.label).toBe("40M")
})

it("keeps ticks distinct across tight, negative, constant and extreme numeric domains", () => {
  for (const bounds of [
    [67580, 67600],
    [-1e-9, -1e-12],
    [3, 3],
    [-1, 1],
    [1, 1 + Number.EPSILON],
    [-1e300, 1e300],
    [0, Number.MIN_VALUE],
  ] as [number, number][]) {
    const axis = valueAxis(bounds, 4)
    const labels = axis.ticks.map((t) => t.label)
    expect(new Set(labels).size).toBe(labels.length)
    expect(labels.length).toBeGreaterThanOrEqual(bounds[0] === bounds[1] ? 1 : 2)
    for (const t of axis.ticks) {
      expect(t.at).toBeGreaterThanOrEqual(0)
      expect(t.at).toBeLessThanOrEqual(1)
      expect(t.label).not.toMatch(/NaN|Infinity/)
    }
  }
  const y = extent()
  expect(y.domain()).toBeNull()
  for (const v of [null, undefined, 0, -1, 4]) y.include(v)
  expect(y.domain()).toEqual([-1, 4])
})

it("binds the palette to persistent slots and adds line patterns on reuse", () => {
  expect(chainColor(2)).toBe("var(--sp-chain-2)")
  expect(chainColor(7)).toBe(chainColor(1))
  expect(chainDash(7)).not.toBe(chainDash(1))
  expect(new Set(Array.from({ length: 32 }, (_, i) => chainColor(i + 1) + chainDash(i + 1))).size).toBe(32)
})

it("distinguishes burn-in units, missing results, zero and narrow HPD endpoints", () => {
  expect(burnSummary([{ percent: 10 }, { samples: 10 }])).toBe("Per chain")
  expect(burnSummary([{ states: "10000000000000001" }, { states: "10000000000000000" }])).toBe("Per chain")
  expect(burnSummary([{ percent: 20 }, { percent: 20 }])).toBe("Burn-in 20%")
  expect(pretty(null)).toBe("—")
  expect(essLabel(214.044)).toBe("214")
  expect(bracketUnit("years before latest tip")).toBe(" (yr)")
  expect(bracketUnit("per year")).toBe(" (yr⁻¹)")
  expect(pretty(0)).toBe("0")
  expect(pretty(1.23e-14)).toBe("1.23e-14")
  expect(interval([1, 1 + Number.EPSILON])).toBe("1 – 1.0000000000000002")
})
