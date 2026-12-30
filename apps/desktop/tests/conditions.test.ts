import { expect, it } from "vitest"
import {
  categoryValues,
  conditionProblem,
  newCondition,
  readConditions,
  writeCondition,
} from "../src/lib/conditions"
import { amendOption, initial, setField } from "../src/lib/workspace"

it("keeps the original spelling, order and repeated trace names of valid filters", () => {
  const source = "skygrid.logPopSize.10=-1.5e-5..;date=..2020-03-01;group=001|1|A=B|红;group=红|001;other=.."
  const conditions = readConditions(source)
  expect(conditions.map(conditionProblem)).toEqual(["", "", "", "", ""])
  expect(conditions.map(writeCondition).join(";")).toBe(source)
  expect(readConditions("")).toEqual([])
})

it("accepts pasted category lists and protects the trace condition delimiters", () => {
  expect(categoryValues("a b\r\nA=b|c\n")).toEqual(["a b", "A=b", "c"])
  const set = newCondition("group", true)
  expect(writeCondition({ ...set, values: "001\n1|Z" })).toBe("group=001|1|Z")
  for (const values of ["", "||", "a;x=3", "x..y"]) expect(conditionProblem({ ...set, values })).not.toBe("")
  expect(conditionProblem(newCondition("x=1"))).not.toBe("")
  expect(() => readConditions("x=1..;y")).toThrow()
})

it("checks bounds without converting calendar or scientific notation for the engine", () => {
  for (const [lower, upper] of [
    ["3", "2"],
    ["1.", "2"],
    ["-Infinity", ""],
    ["1e400", ""],
    ["2", "2;foo=3"],
  ])
    expect(conditionProblem({ ...newCondition("time"), lower, upper })).not.toBe("")
  const rule = { ...newCondition("time"), lower: " -1e-5 ", upper: "+.05" }
  expect(conditionProblem(rule)).toBe("")
  expect(writeCondition(rule)).toBe("time=-1e-5..+.05")
})

it("applying or clearing conditions preserves options in other tools", () => {
  const workspace = { ...initial, options: { trace: { panel: "density" }, analyse: { filter: "x=0..1" } } }
  const options = amendOption(workspace, "trace", "filter", "group=001|1")
  expect(options.analyse).toBe(workspace.options.analyse)
  expect(setField(options.trace!, "filter", "")).toEqual(workspace.options.trace)
})
