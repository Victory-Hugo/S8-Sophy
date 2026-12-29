import type { Compat, Options } from "./engine"
import { models, roles, setField } from "./options"

export const historyModels = models.filter((key) => key !== "temporal")
export function selectedModels(options: Options) {
  const list = options.model === "temporal" ? options.overlay : (options.model ?? "constant")
  return [...new Set((list || "").split(",").filter((name) => historyModels.includes(name)))]
}

// Bindings are CLI expressions. Only the Rust engine resolves column names,
// performs the transformations and validates the model parameters.
export function modelRoles(names: string[], compat: Compat) {
  const fields = names.flatMap((name) =>
    Object.prototype.hasOwnProperty.call(roles, name) ? roles[name as keyof typeof roles].split(" ") : [],
  )
  return [...new Set(fields)].filter((role) => role !== "n2" || compat === "tracer")
}
export function binding(options: Options, role: string) {
  const key = role + "="
  const pair = (options.map || "").split(",").find((item) => item.startsWith(key))
  return pair?.slice(key.length) ?? ""
}
export function bindRole(options: Options, role: string, expression: string) {
  const key = role + "="
  const pairs = (options.map || "").split(",").filter((item) => item && !item.startsWith(key))
  if (expression) pairs.push(key + expression)
  return setField(options, "map", pairs.join(","))
}
export function historyFields(names: string[]) {
  const result: string[] = []
  const paired = names.some((key) => ["skyline", "skyride", "lineages"].includes(key))
  if (paired) result.push("trees", "pairing")
  if (names.includes("skyline")) result.push("skyline-populations", "groups", "change", "growth-rate")
  if (names.includes("skyride")) result.push("skyride-populations")
  if (names.includes("skygrid")) result.push("skygrid-populations", "cutoff")
  if (names.includes("time-density")) result.push("density-column", "absolute-dates")
  return result
}
export function modelOptions(draft: Options, names: string[], temporal: boolean) {
  const list = names.join(",")
  const next = setField(draft, "model", temporal ? "temporal" : list)
  const valid = historyFields(names)
  const removed = historyFields(historyModels).filter((field) => field in next && !valid.includes(field))
  for (const key of removed) delete next[key]
  return { options: setField(next, "overlay", temporal ? list : ""), removed }
}
