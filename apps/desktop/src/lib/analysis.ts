import type { Options } from "./engine"
import { action, setField, type Workspace } from "./workspace"

// The three groups follow Tracer 1.7.2's AnalysisMenuFactory. These IDs are
// UI commands, never options sent to the Rust worker.
export const analysisLabels = {
  demographic: "Demographic Reconstruction",
  skyline: "Bayesian Skyline Reconstruction",
  skyride: "GMRF Skyride Reconstruction",
  skygrid: "SkyGrid Reconstruction",
  lineages: "Lineages Through Time",
  createTemporal: "Create Temporal Analysis",
  appendDemographic: "Add Demographic Reconstruction",
  appendSkyline: "Add Bayesian Skyline Reconstruction",
  appendDensity: "Add Time Density",
  conditional: "Find Conditional Posterior Distributions",
} as const
export type AnalysisCommand = keyof typeof analysisLabels
export const standalone = ["demographic", "skyline", "skyride", "skygrid", "lineages"] as const
export const additions = ["appendDemographic", "appendSkyline", "appendDensity"] as const
export type Reconstruction = (typeof standalone)[number] | (typeof additions)[number]
export function addsCurve(key: Reconstruction) {
  return key.startsWith("append")
}
export const modelNames = {
  constant: "Constant Population",
  exponential: "Exponential Growth (Growth Rate)",
  "exponential-doubling": "Exponential Growth (Doubling Time)",
  logistic: "Logistic Growth (Growth Rate)",
  "logistic-doubling": "Logistic Growth (Doubling Time)",
  expansion: "Expansion (Growth Rate)",
  "expansion-doubling": "Expansion (Doubling Time)",
  "constant-exponential": "Constant-Exponential",
  "constant-logistic": "Constant-Logistic",
  "constant-exponential-constant-size": "Constant-Exponential-Constant (Ancestral Size)",
  "constant-exponential-constant-rate": "Constant-Exponential-Constant (Growth Rate)",
  "exponential-exponential": "Exponential-Exponential",
  "exponential-logistic": "Exponential-Logistic",
  "boom-bust": "Boom-Bust",
  "two-epoch": "Two Epoch Exponential",
  "three-epoch": "Three Epoch Exponential",
} satisfies Record<keyof typeof import("./options").roles, string>

export function modelFor(key: Reconstruction, previous: Options) {
  switch (key) {
    case "appendDensity":
      return "time-density"
    case "appendSkyline":
      return "skyline"
    case "appendDemographic":
      return "constant"
    case "demographic":
      return Object.prototype.hasOwnProperty.call(modelNames, previous.model) ? previous.model : "constant"
    default:
      return key
  }
}

export function emptyTemporal(w: Workspace) {
  return (
    w.screen === "Temporal" && w.options.demography?.model === "temporal" && !w.options.demography.overlay
  )
}
export const temporalTitle = (w: Workspace) => String(w.toolLayout?.["Temporal.title"] || "Temporal Analysis")

// Carry the exact log order, filtering and burn-in of the source. Never
// reuse an unrelated Demography workspace's active chains or tree paths.
export function sourceOptions(w: Workspace) {
  const active = w.options[action(w)]
  const result: Options = {}
  for (const key of ["filter", "types", "missing", "recursive", "until-state"]) {
    if (active?.[key]) result[key] = active[key]
  }
  return result
}

export function skygridMethod(w: Workspace) {
  // Editing an existing curve must not change the project's statistical profile.
  return w.screen === "Demography" && w.options.demography?.model === "skygrid" && w.compat !== "tracer"
    ? "sophy"
    : "tracer"
}
export function historyTarget(
  w: Workspace,
  options: Options,
  newTitle?: string,
  method?: "sophy" | "tracer",
): Partial<Workspace> {
  const temporal = options.model === "temporal"
  const layout = newTitle == null ? {} : { toolLayout: { "Temporal.title": newTitle } }
  return {
    screen: temporal ? "Temporal" : "Demography",
    logs: w.logs,
    trees: w.trees,
    compat: method ?? (w.compat === "tracer" ? "tracer" : "sophy"),
    burnin: w.burnin,
    format: w.format,
    thin: w.thin,
    options: { ...w.options, demography: options },
    ...layout,
  }
}

export type GridFields = { bins: string; min: string; max: string; youngest: string; direction: string }
export function gridFields(options: Options, skygrid = false): GridFields {
  const [min, max] = options["time-range"]?.split("..") ?? []
  return {
    bins: options.bins || "100",
    min: min ?? "",
    max: max ?? "",
    youngest: options["age-of-youngest"] ?? (skygrid ? "0.0" : ""),
    direction: options.direction ?? "",
  }
}
// Preserve values while toggling the checkbox, but never validate or submit
// an inactive range. Other reconstruction dialogs keep their optional limits.
export function activeGrid(grid: GridFields, manual?: boolean): GridFields {
  return manual === false ? { ...grid, min: "", max: "" } : grid
}
export function gridError(grid: GridFields, required: boolean) {
  if (!/^\d+$/.test(grid.bins) || Number(grid.bins) < 2 || Number(grid.bins) > 2000)
    return "Choose 2 to 2,000 bins."
  const lo = grid.min.trim(),
    hi = grid.max.trim()
  if ((required || lo || hi) && !(lo && hi)) return "Enter both minimum and maximum time."
  if (lo && hi && Number(lo) >= Number(hi)) return "Maximum time must be greater than minimum time."
  return ""
}
export function withGrid(options: Options, grid: GridFields) {
  const next = { ...options, bins: grid.bins }
  const low = grid.min.trim()
  const high = grid.max.trim()
  const range = low && high ? low + ".." + high : ""
  return setField(
    setField(setField(next, "time-range", range), "age-of-youngest", grid.youngest.trim()),
    "direction",
    grid.direction,
  )
}
