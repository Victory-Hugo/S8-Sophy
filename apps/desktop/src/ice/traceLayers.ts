import { isRow, rows } from "@/lib/engine"

export interface Layer {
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
    layers.push({ ...source, chain, caption, samples: points.points } as Layer)
  }
  return { layers, omitted: Number(row.preview_omitted_layers ?? 0) }
}

export function pageColumns(selected: string[], tab: string, offset = 0) {
  if (tab === "estimates") return { names: selected, start: 0, step: Math.max(1, selected.length) }
  const step = tab === "joint" ? 16 : 8
  const start = Math.max(0, Math.min(offset, selected.length - (tab === "joint" ? 3 : 1)))
  return { names: selected.slice(start, start + step), start, step }
}
