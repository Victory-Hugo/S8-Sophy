import type { Options } from "./engine"
import { modelNames, type Reconstruction } from "./analysis"

// The shared grid belongs to the session. Selecting a different population
// trace or time column in one layer must never rebind the earlier curves.
export type Layer = Options & { model: string }
const population = ["map"]
const skyline = ["groups", "skyline-populations", "change", "growth-rate"]
const density = ["density-column", "absolute-dates"]
const local = [...population, ...skyline, ...density]
const managed = new Set([
  "model",
  "overlay",
  "bins",
  "time-range",
  "age-of-youngest",
  "direction",
  "skyride-populations",
  "skygrid-populations",
  "cutoff",
  "populations",
  ...local,
])

export function isTemporalControl(key: string) {
  return managed.has(key)
}

export function layerCommand(model: string): Reconstruction {
  if (model === "skyline") return "appendSkyline"
  if (model === "time-density") return "appendDensity"
  return "appendDemographic"
}

export function layerName(model: string) {
  if (model === "skyline") return "Bayesian Skyline"
  if (model === "time-density") return "Time Density"
  return modelNames[model as keyof typeof modelNames] || model
}

function fields(model: string) {
  if (model === "skyline") return skyline
  if (model === "time-density") return density
  if (Object.prototype.hasOwnProperty.call(modelNames, model)) return population
  throw Error("Unsupported temporal curve")
}
export function toLayer(model: string, bindings: Options): Layer {
  const layer: Layer = { model }
  for (const key of fields(model)) if (bindings[key]) layer[key] = bindings[key]
  return layer
}

export function layersOf(options: Options): Layer[] {
  const value = options.overlay?.trim()
  if (!value) return []
  if (!value.startsWith("[")) return value.split(",").map((name) => toLayer(name, options))
  const rows: unknown = JSON.parse(value)
  if (!Array.isArray(rows) || !rows.length) throw Error("Invalid temporal analysis")
  return rows.map((row) => {
    if (!row || typeof row.model !== "string" || Object.values(row).some((x) => typeof x !== "string"))
      throw Error("Invalid temporal curve")
    const layer = toLayer(row.model, row)
    if (Object.keys(row).some((key) => !Object.prototype.hasOwnProperty.call(layer, key)))
      throw Error("Unknown temporal binding")
    return layer
  })
}

export function sharedOptions(options: Options) {
  const next = { ...options }
  for (const key of [...local, "overlay"]) delete next[key]
  next.model = "temporal"
  return next
}

export function withLayers(options: Options, layers: Layer[]) {
  const next = sharedOptions(options)
  if (!layers.some((x) => x.model === "skyline")) {
    delete next.trees
    delete next.pairing
  }
  if (!layers.length) return next
  // Use the original compact CLI syntax whenever the mappings are disjoint.
  // A shared --map would also affect automatic bindings on another model.
  const models = layers.map((l) => l.model)
  const parameters = layers.filter((l) => layerCommand(l.model) === "appendDemographic")
  if (new Set(models).size < models.length || (parameters.length > 1 && parameters.some((l) => l.map))) {
    next.overlay = JSON.stringify(layers)
  } else {
    next.overlay = models.join(",")
    for (const layer of layers) {
      for (const key of fields(layer.model)) if (layer[key]) next[key] = layer[key]
    }
  }
  return next
}
export function applyLayer(previous: Options, draft: Options, model: string, index?: number) {
  const all = layersOf(previous)
  all[index ?? all.length] = toLayer(model, draft)
  return withLayers(draft, all)
}
export function layerTitles(layers: Layer[]) {
  const seen = new Map<string, number>()
  return layers.map(({ model }) => {
    const n = (seen.get(model) ?? 0) + 1
    seen.set(model, n)
    return n === 1 ? model : model + " #" + n
  })
}
