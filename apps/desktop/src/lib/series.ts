import { rows, type Row } from "./engine"

import type { Paint } from "./palette"
export type HistoryAxis = {
  x: [number, number]
  y: [number, number]
  log: boolean
  positive: boolean
  band_alpha: number
}
export type BandPoint = [time: number, lower: number, upper: number]
export interface Series {
  paint?: Paint
  name: string
  data: unknown[]
  kind?: "line" | "bar" | "scatter"
  shade?: boolean
  dashed?: boolean
  colorGroup?: number
  threshold?: number
  categorical?: boolean
  parameter?: string
  traceIndex?: number
  chainContrast?: boolean
  unit?: string
  history?: HistoryAxis
  guides?: [number, string][]
  band?: BandPoint[][]
  showInterval?: boolean
  hpd?: boolean
  center?: string
}
export function layers(data: Row[], by?: string, mark = "line"): Series[] {
  const row = data[0]
  if (!row) return []
  const metadata = rows(row.layers)
  const chains = new Set(metadata.map((layer) => layer.chain))
  const chainContrast = !by && chains.size > 1
  const keys = new Map<unknown, number>()
  const used = new Map<unknown, number>()
  return rows(row.preview).map((layer, i) => {
    const meta = metadata[i]
    const type = String(meta?.kind || row.panel)
    const source = data.find((r) => r.chain === meta?.chain && r.column === meta?.column)
    const discrete = type === "bar" && Array.isArray(source?.frequencies)
    const points = discrete
      ? rows(source.frequencies).map((f) => [String(f.label), f.probability])
      : Array.isArray(layer.points)
        ? layer.points
        : []
    const boundary = source?.first_state
    const key =
      chainContrast || by === "file"
        ? meta?.chain
        : by === "both"
          ? layer.label
          : (meta?.group ?? meta?.column)
    if (!keys.has(key)) keys.set(key, keys.size)
    const colorGroup = keys.get(key)!
    const occurrence = used.get(key) ?? 0
    used.set(key, occurrence + 1)
    return {
      name:
        type === "diagnostics" && meta?.chain === 0 ? "Across chains · " + meta.column : String(layer.label),
      data: points,
      paint: layer.paint as Paint | undefined,
      categorical: discrete,
      colorGroup,
      chainContrast,
      traceIndex: chainContrast ? colorGroup + chains.size * occurrence : occurrence,
      parameter: typeof meta?.column === "string" ? meta.column : undefined,
      kind: ["histogram", "bar", "frequency"].includes(type)
        ? "bar"
        : (type === "trace" && mark === "points") ||
            ["joint", "scatter", "bubble", "correlation"].includes(type)
          ? "scatter"
          : "line",
      shade: ["density", "kde"].includes(type),
      threshold:
        type === "trace" &&
        meta?.state_origin === "0" &&
        typeof boundary === "number" &&
        Array.isArray(points[0]) &&
        points[0][0] < boundary
          ? boundary
          : undefined,
    }
  })
}
