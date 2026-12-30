import { isRow, rows } from "@/lib/engine"

import type { Paint } from "@/lib/palette"
export interface Layer {
  plotIndex?: number
  paint?: Paint
  cells?: [string, string][]
  kind: string
  label: string
  caption: string
  unit: string
  group: string | null
  column: string
  chain: number
  count: number
  width: number | null
  relative: boolean
  x_labels: string[]
  y_labels: string[]
  summary: { min: number; max: number; low: number; high: number; median: number; mean: number } | null
  samples: [number, number | null][]
}

export function panelLayers(data: unknown, slots: number[]) {
  const row = rows(data)[0]
  const preview = row?.preview
  const meta = row?.layers
  if (!Array.isArray(preview) || !Array.isArray(meta)) return
  const layers: Layer[] = []
  for (let i = 0; i < preview.length; i++) {
    const points = preview[i]
    if (!isRow(points) || !Array.isArray(points.points)) continue
    const source = meta[i]?.label === points.label ? meta[i] : meta.find((v) => v?.label === points.label)
    if (!isRow(source) || typeof source.chain !== "number" || typeof source.column !== "string") continue
    const chain = source.chain ? (slots[source.chain - 1] ?? source.chain) : 0
    const prefix = chain === 0 ? "Combined" : slots.length > 1 ? "Chain " + chain : ""
    const caption = [prefix, source.column, source.group].filter((v) => v != null && v !== "").join(" · ")
    layers.push({
      ...source,
      plotIndex: i + 1,
      chain,
      caption,
      samples: points.points,
      paint: points.paint,
      cells: points.cells,
    } as Layer)
  }
  return { layers, omitted: Number(row.preview_omitted_layers ?? 0) }
}

export function pageColumns(selected: string[], tab: string, offset = 0) {
  if (tab === "estimates") return { names: selected, start: 0, step: Math.max(1, selected.length) }
  const step = tab === "joint" ? 16 : 8
  const start = Math.max(0, Math.min(offset, selected.length - (tab === "joint" ? 3 : 1)))
  return { names: selected.slice(start, start + step), start, step }
}

// Density overlays share a numeric axis. Independent frequency tables need
// the same categorical axis even when chains encounter levels in a different
// order. Keep the Rust probability for each observed label exactly as sent.
export function alignedFrequencies(layers: Layer[]) {
  if (layers.length < 2 || layers[0].kind !== "bar") return layers
  const order = new Map<string, number>()
  for (const layer of layers)
    for (const label of layer.x_labels) {
      if (!order.has(label)) order.set(label, order.size)
    }
  const labels = Array.from(order.keys())
  return layers.map((layer) => ({
    ...layer,
    x_labels: labels,
    samples: layer.samples.map(([index, p]): [number, number | null] => [
      order.get(layer.x_labels[index]) ?? index,
      p,
    ]),
  }))
}

export function distributionGroups(layers: Layer[]) {
  const groups = new Map<string, { id: string; title: string; layers: Layer[] }>()
  for (const layer of layers) {
    const discrete = layer.kind === "bar"
    const intervals = ["box", "violin", "interval"].includes(layer.kind)
    const id = discrete ? "bar:" + layer.column : intervals ? "intervals" : "numeric"
    let group = groups.get(id)
    if (!group) {
      const title = discrete ? "Frequencies · " + layer.column : intervals ? "Intervals" : "Numeric densities"
      group = { id, title, layers: [] }
      groups.set(id, group)
    }
    group.layers.push(layer)
  }
  return Array.from(groups.values()).sort(
    (a, b) => Number(a.id.startsWith("bar:")) - Number(b.id.startsWith("bar:")),
  )
}
