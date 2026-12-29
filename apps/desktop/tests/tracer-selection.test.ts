import { expect, it } from "vitest"
import {
  beginSelection,
  centeredRow,
  edgeScroll,
  headerHeight,
  keyboardIndex,
  rowHeight,
  rowUnderPointer,
  visibleWindow,
} from "../src/ice/traceSelection"

const names = ["prior", "skygrid.logPopSize.2", "skygrid.logPopSize.10", "posterior", "clockRate"]
const plain = { shiftKey: false, ctrlKey: false, metaKey: false }
const shift = { ...plain, shiftKey: true }
const ctrl = { ...plain, ctrlKey: true }

it("previews and commits a bidirectional interval relative to the same anchor", () => {
  const selection = beginSelection(names, 2, names[0], new Set([names[1]]), plain)
  for (const end of [4, 3, 2, 1, 0, 4, 2]) {
    const expected = names.slice(Math.min(2, end), Math.max(2, end) + 1)
    expect(names.filter((_, i) => selection.includes(i, end))).toEqual(expected)
    expect(selection.commit(end)).toEqual(expected)
  }
})

it("extends with Shift, including when a sort changes visual order or a search hides the anchor", () => {
  const reversed = names.slice().reverse()
  expect(beginSelection(reversed, 0, names[1], new Set(), shift).commit(0)).toEqual(reversed.slice(0, 4))
  expect(beginSelection(names, 3, "missing", new Set(), shift).commit(3)).toEqual([names[3]])
})

it("toggles intervals with Ctrl or Command and keeps independent and hidden selections", () => {
  for (const keys of [ctrl, { ...plain, metaKey: true }]) {
    const base = new Set(["hidden", names[0], names[3]])
    const add = beginSelection(names, 1, names[0], base, keys)
    expect(add.commit(2)).toEqual([...base, names[1], names[2]])
    expect(add.commit(1)).toEqual([...base, names[1]])
    const remove = beginSelection(names, 3, names[0], base, keys)
    expect(remove.commit(0)).toEqual(["hidden"])
    expect(remove.commit(3)).toEqual(["hidden", names[0]])
    expect(beginSelection(names, 0, names[0], new Set([names[0]]), keys).commit(0)).toEqual([])
    expect(beginSelection(names, 3, names[4], base, { ...keys, shiftKey: true }).commit(3)).toEqual([
      ...base,
      names[4],
    ])
    expect(Array.from(base)).toEqual(["hidden", names[0], names[3]])
  }
})

it("moves the lead with arrows, Home, End and an overlapping page without escaping filtered rows", () => {
  expect(keyboardIndex("ArrowDown", -1, 300, 14)).toBe(0)
  expect(keyboardIndex("ArrowUp", -1, 300, 14)).toBe(299)
  expect(keyboardIndex("ArrowUp", 0, 300, 14)).toBe(0)
  expect(keyboardIndex("ArrowDown", 299, 300, 14)).toBe(299)
  expect(keyboardIndex("PageDown", 4, 300, 14)).toBe(17)
  expect(keyboardIndex("PageUp", 17, 300, 14)).toBe(4)
  expect(keyboardIndex("Home", 5, 300, 14)).toBe(0)
  expect(keyboardIndex("End", 5, 300, 14)).toBe(299)
  expect(keyboardIndex("ArrowDown", -1, 0, 14)).toBeUndefined()
  expect(keyboardIndex("Tab", 5, 300, 14)).toBeUndefined()
})

it("accounts for the pinned header during edge scrolling and pointer capture outside the list", () => {
  const box = headerHeight + 10 * rowHeight
  expect(rowUnderPointer(headerHeight, 2 * rowHeight, box, 18)).toBe(2)
  expect(rowUnderPointer(headerHeight + rowHeight, 2 * rowHeight, box, 18)).toBe(3)
  expect(rowUnderPointer(-500, 2 * rowHeight, box, 18)).toBe(2)
  expect(rowUnderPointer(box + 100, 2 * rowHeight, box, 18)).toBe(11)
  expect(rowUnderPointer(box + 100, 12 * rowHeight, box, 18)).toBe(17)
  expect(edgeScroll(20, box)).toBeLessThan(0)
  expect(edgeScroll(box / 2, box)).toBe(0)
  expect(edgeScroll(box - 8, box)).toBeGreaterThan(0)
  expect(edgeScroll(box + 100, box)).toBeGreaterThan(edgeScroll(box, box))
})

it("bounds mounted rows and clamps a stale offset when filtering a large file", () => {
  expect(visibleWindow(77, 50, 200)).toEqual([0, 77])
  const [first, last] = visibleWindow(50000, 200000, 250)
  expect(first).toBeLessThan(8000)
  expect(last).toBeGreaterThan(8009)
  expect(last - first).toBeLessThan(25)
  expect(visibleWindow(300, 200000, 250)[1]).toBe(300)
})

it("drops searches, sorting, overlay and scroll state when changing projects", async () => {
  const { chartWindows, fileStates, tableFocus, lanePositions, resetTracerUI, useTracerUI, setTracerUI } =
    await import("../src/ice/TraceLayout")
  const before = useTracerUI.getState().generation
  setTracerUI({
    query: "clock",
    filter: true,
    threshold: "150",
    sort: "mean",
    overlay: true,
    showBurn: false,
    labels: false,
    jointLayer: 4,
  })
  lanePositions.set("lanes-0", 400)
  tableFocus.parameter = "clock"
  chartWindows.set("marginal", { identity: "clock", start: 5, end: 25 })
  fileStates.set("chain1", { state: "30", samples: 4 })
  resetTracerUI()
  expect(tableFocus.parameter).toBeUndefined()
  expect(chartWindows.size).toBe(0)
  expect(fileStates.size).toBe(0)
  expect(lanePositions.size).toBe(0)
  expect(useTracerUI.getState()).toEqual({ ...useTracerUI.getInitialState(), generation: before + 1 })
})

it("reveals the selected search result after returning to a virtual 260-row list", () => {
  const viewport = 332
  const selected = 243
  const target = centeredRow(selected, viewport)
  const [first, last] = visibleWindow(260, target, viewport)
  expect(first).toBeLessThanOrEqual(selected)
  expect(last).toBeGreaterThan(selected)
  expect(selected * rowHeight).toBeGreaterThanOrEqual(target)
  expect((selected + 1) * rowHeight + headerHeight).toBeLessThanOrEqual(target + viewport)
  expect(centeredRow(0, viewport)).toBe(0)
})
