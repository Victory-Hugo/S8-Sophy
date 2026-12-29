import { isRow, rows, type Burnin } from "@/lib/engine"
import { locale } from "@/lib/i18n"
import type { Source } from "@/lib/workspace"
import type { Curve, Point } from "./traceAxis"

type Interval = [number, number] | null
type Metric = number | null

export interface Summary {
  count: number
  mean: Metric
  median: Metric
  sd: Metric
  mcse: Metric
  hpd95: Interval
  ess: Metric
  ess_method: string
  ess_reason: string | null
  rhat: Metric
  rhat_method: string
  rhat_reason: string | null
  warnings: string[]
}

export interface Diagnostics {
  reason: string | null
  used: number[]
  discarded: number[]
  state_ranges: ([string, string] | null)[]
  split_length: number
  rhat: Metric
  rhat_rank: Metric
  rhat_folded: Metric
  ess_bulk: Metric
  ess_tail: Metric
  ess_mean: Metric
  mcse_mean: Metric
}

export interface TraceView {
  version: 1
  unit: string
  width: number
  state_min: string
  state_max: string
  raw_first_state: string
  raw_last_state: string
  first_retained_state: string | null
  last_retained_state: string | null
  burnin_segments: Point[][]
  segments: Point[][]
  density: Curve
  density_method: string
  density_reason: string | null
  ess_method: string
  ess_reason: string | null
  restarts: number
  gaps: number
  labels: string[]
  summary?: Summary
}

interface TraceRow {
  chain: number
  file: string
  column: string
  retained: number
  count: number
  missing: number
  removed: number
  thin: number
  burnin: Burnin
  mean: Metric
  median: Metric
  mode?: string
  sd: Metric
  mcse: Metric
  hpd95: Interval
  ess: Metric
  warnings: string[]
  diagnostics?: Diagnostics
  workspace: TraceView
}

export interface Chain extends TraceRow {
  slot: number
}

export interface Snapshot {
  chains: Chain[]
  summary: Summary
  diagnostics?: Diagnostics
  unit: string
  labels: string[]
  width: number
  stateMin: string
  stateMax: string
}

export function snapshot(data: unknown, column: string, sources: Source[]): Snapshot | undefined {
  const result = rows(data).filter((row) => (row.source_column ?? row.column) === column)
  const enabled = sources.map((s, i) => ({ ...s, slot: s.slot ?? i + 1 })).filter((s) => s.enabled)
  if (!result.length || !enabled.length || !column) return
  const chains: Chain[] = []
  for (const row of result) {
    const v = row.workspace
    if (
      typeof row.chain !== "number" ||
      !isRow(v) ||
      v.version !== 1 ||
      typeof v.state_min !== "string" ||
      typeof v.state_max !== "string" ||
      !Array.isArray(v.burnin_segments) ||
      !Array.isArray(v.segments) ||
      !Array.isArray(v.density)
    )
      return
    const slot = enabled.length === result.length ? enabled[row.chain - 1]?.slot : row.chain
    chains.push({ ...(row as unknown as TraceRow), slot: slot ?? row.chain })
  }
  const first = chains[0]
  const { unit, labels, width, summary, state_min, state_max } = first.workspace
  if (!summary) return
  return {
    chains,
    summary,
    diagnostics: first.diagnostics,
    unit,
    labels,
    width,
    stateMin: state_min,
    stateMax: state_max,
  }
}

export function burnText(burn?: Burnin | null) {
  if (!burn) return "Default"
  if ("percent" in burn) return burn.percent + "%"
  if ("samples" in burn) return burn.samples + (burn.samples === 1 ? " sample" : " samples")
  return "state " + burn.states
}
export function burnSummary(settings: (Burnin | null)[]) {
  const labels = [...new Set(settings.map(burnText))]
  return labels.length === 1 ? "Burn-in " + labels[0] : "Per chain"
}
export function bracketUnit(unit?: string) {
  if (!unit) return ""
  const compact: Record<string, string> = {
    "years before latest tip": "yr",
    "calendar year": "year",
    years: "yr",
    "per year": "yr⁻¹",
    "population years": "pop. yr",
    "log population years": "log pop. yr",
  }
  return " (" + (compact[unit] || unit) + ")"
}

const short = new Intl.NumberFormat(locale, { maximumSignificantDigits: 6 })
const integer = new Intl.NumberFormat(locale)
export function pretty(value: Metric | undefined) {
  if (value == null || !Number.isFinite(value)) return "—"
  if (Number.isSafeInteger(value)) return integer.format(value)
  if (Math.abs(value) < 0.0001 || Math.abs(value) >= 1e10)
    return value
      .toExponential(5)
      .replace(/\.?0+e/, "e")
      .replace("e+", "e")
  return short.format(value)
}
export function interval(bounds?: Interval) {
  if (!bounds) return "—"
  let [a, b] = bounds.map(pretty)
  if (a === b && bounds[0] !== bounds[1]) [a, b] = bounds.map(String)
  return a + " – " + b
}
const narrow = new Intl.NumberFormat(locale, { maximumSignificantDigits: 4 })
export function essLabel(value: number | null) {
  if (value == null || value < 0.001 || value >= 1e6) return pretty(value)
  return narrow.format(value)
}
export function exact(value: unknown) {
  return value == null ? "Unavailable" : Array.isArray(value) ? value.join(" – ") : String(value)
}
export function parameterName(raw: string) {
  // Derive typography only. The ID passed to Rust and exposed on hover is unchanged.
  if (raw.length < 3 || /[^a-zA-Z_]/.test(raw)) return raw
  return raw
    .replace(/_/g, " ")
    .replace(/([a-z])([A-Z])/g, (_, a: string, b: string) => a + " " + b.toLowerCase())
    .replace(/^[a-z]/, (x) => x.toUpperCase())
}
export function chainTitle(c: Chain) {
  return [
    "Chain " + c.slot,
    c.file,
    c.workspace.ess_method,
    c.workspace.ess_reason,
    c.workspace.restarts ? c.workspace.restarts + " restarts" : "",
    c.workspace.gaps ? c.workspace.gaps + " gaps" : "",
    ...(c.warnings ?? []),
  ]
    .filter(Boolean)
    .join(" · ")
}
