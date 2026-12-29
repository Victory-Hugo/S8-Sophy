import type { Burnin, Row } from "@/lib/engine"

export interface Estimates {
  mean: number | null
  median: number | null
  sd: number | null
  mcse: number | null
  hpd95: [number, number] | null
  ess: number | null
}

export interface ChainIndex extends Estimates {
  chain: number
  raw_last_state: string
  raw_count: number
  retained: number
  burnin: Burnin
}

export interface TraceIndex extends Estimates {
  column: string
  kind: string
  count: number
  chains: ChainIndex[]
  ess_method: string
  ess_reason: string | null
}

// The parameter table and the comparison view consume the same Rust rows.
// Missing fields stay missing, including categorical and constant estimates.
export function indexByColumn(rows: Row[]) {
  const byColumn = new Map<string, TraceIndex>()
  for (const row of rows) {
    if (typeof row.column === "string") byColumn.set(row.column, row as unknown as TraceIndex)
  }
  return byColumn
}

export type SortKey = "statistic" | "mean" | "ess" | "kind"
const collator = new Intl.Collator("en", { numeric: true, sensitivity: "base" })
export function tableNames(
  names: string[],
  index: Map<string, TraceIndex>,
  query: string,
  sort: SortKey | undefined,
  descending: boolean,
  criterion?: "available" | "below" | "missing",
  threshold?: number,
) {
  const search = query.trim().toLowerCase()
  const visible = names.filter((name) => {
    if (search && !name.toLowerCase().includes(search)) return false
    if (criterion == null) return true
    const ess = index.get(name)?.ess
    if (criterion === "missing") return ess == null
    return ess != null && (criterion !== "below" || (threshold != null && ess < threshold))
  })
  if (sort) {
    const order = descending ? -1 : 1
    visible.sort((a, b) => {
      if (sort === "statistic") return order * collator.compare(a, b)
      const l = index.get(a)?.[sort],
        r = index.get(b)?.[sort]
      if (l == null || r == null) return l == null ? (r == null ? 0 : 1) : -1
      return (
        order *
        (typeof l === "number" && typeof r === "number" ? l - r : collator.compare(String(l), String(r)))
      )
    })
  }
  return visible
}

export function typeCode(kind: string | undefined) {
  switch (kind?.toLowerCase()) {
    case "real":
      return "R"
    case "integer":
      return "I"
    case "categorical":
      return "C"
    case "time":
      return "T"
    case "boolean":
      return "B"
    default:
      return "—"
  }
}
