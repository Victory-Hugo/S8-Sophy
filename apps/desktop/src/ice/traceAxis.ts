import { figureStyle } from "@/lib/palette"
// Display geometry only. The plotted points, gaps and distributions all come
// from the same Rust snapshot. Never derive estimates from these previews.
export type Point = [state: string, value: number]
export type Curve = [number, number][]
export type Tick = { at: number; label: string; exact: string }

export function extent() {
  let lo = Infinity,
    hi = -Infinity
  return {
    include(v: number | null | undefined) {
      if (v == null || !Number.isFinite(v)) return
      if (v < lo) lo = v
      if (v > hi) hi = v
    },
    domain(): [number, number] | null {
      return lo <= hi ? [lo, hi] : null
    },
  }
}

// Shorten exact multiples only. A 12,345 state must not read "12k".
function stateLabel(value: bigint) {
  if (value === 0n) return "0"
  for (const [n, suffix] of [
    [1000000000000n, "T"],
    [1000000000n, "B"],
    [1000000n, "M"],
    [1000n, "k"],
  ] as const)
    if (value % n === 0n) return String(value / n) + suffix
  return String(value)
}

function decimalStep(minimum: bigint) {
  const scale = 10n ** BigInt(String(minimum).length - 1)
  for (const n of [1n, 2n, 5n]) if (n * scale >= minimum) return n * scale
  return scale * 10n
}

export function stateAxis(min: string, max: string, width: number) {
  const base = BigInt(min),
    end = BigInt(max),
    distance = end - base
  const position = (s: string) => (distance === 0n ? 0.5 : Number(BigInt(s) - base) / Number(distance))
  if (distance === 0n)
    return { position, caption: "MCMC state", ticks: [{ at: 0.5, label: min, exact: min }] }
  // Position every sample and tick in state space, preserving dense integer
  // sequences above 2^53. The exact origin remains visible on offset axes.
  const offset = (base > 9999999n || base < -9999999n) && distance < (base < 0n ? -base : base) / 100n
  const origin = offset ? base : 0n
  const count = BigInt(Math.max(1, Math.floor(width / 60)))
  const step = decimalStep((distance + count - 1n) / count)
  const start = base - origin
  const first = (start <= 0n ? start / step : (start + step - 1n) / step) * step
  const ticks: Tick[] = []
  for (let n = first; n <= end - origin; n += step) {
    const exact = String(origin + n)
    ticks.push({ at: position(exact), label: stateLabel(n), exact })
  }
  if (ticks.length < 2 && width >= 125) {
    ticks.length = 0
    ticks.push(
      { at: 0, label: stateLabel(start), exact: min },
      { at: 1, label: stateLabel(end - origin), exact: max },
    )
  }
  if (!ticks.length) ticks.push({ at: 0, label: stateLabel(start), exact: min })
  return { position, caption: offset ? "MCMC state · offset from " + min : "MCMC state", ticks }
}

function compact(value: number, digits: number) {
  if (value === 0) return "0"
  const absolute = Math.abs(value)
  const suffix = absolute >= 1e3 && absolute < 1e12 ? (absolute >= 1e9 ? 3 : absolute >= 1e6 ? 2 : 1) : 0
  const scaled = value / 1000 ** suffix
  const text = Number(scaled.toPrecision(digits))
  if (!Number.isFinite(text)) return value.toExponential(digits - 1).replace("e+", "e")
  if (absolute >= 1e12 || absolute < 0.001) return text.toExponential().replace("e+", "e")
  return String(text) + ["", "k", "M", "B"][suffix]
}

function distinct(values: number[]) {
  // Increase precision for close ticks instead of printing identical labels.
  for (let n = 3; n <= 15; n++) {
    const labels = values.map((v) => compact(v, n))
    if (new Set(labels).size === values.length) return labels
  }
  return values.map(String)
}

export function valueAxis(domain: [number, number], count: number) {
  const [min, max] = domain
  const span = max - min
  const position = (v: number) =>
    min === max ? 0.5 : Number.isFinite(span) ? (v - min) / span : (v / 2 - min / 2) / (max / 2 - min / 2)
  let values: number[] = []
  if (min === max) values = [min]
  else {
    const dx = span / Math.max(1, count)
    const scale = Math.pow(10, Math.floor(Math.log10(dx)))
    const step = ([1, 2, 2.5, 5, 10].find((n) => n * scale >= dx) ?? 10) * scale
    const start = Math.ceil(min / step)
    if (Number.isFinite(step) && step > 0 && Number.isSafeInteger(start)) {
      for (let i = 0; i <= count + 1; i++) {
        const value = (start + i) * step
        if (value >= min && value <= max && value !== values[values.length - 1]) values.push(value)
      }
    }
    if (values.length < 2) values = [min, max]
  }
  const labels = distinct(values)
  const ticks = values.map((v, i) => ({ at: position(v), label: labels[i], exact: String(v) }))
  return { position, ticks }
}

export function chainColor(slot: number) {
  return "var(--sp-chain-" + (((slot - 1) % figureStyle.chain_order.length) + 1) + ")"
}
export function chainDash(slot: number) {
  const dash =
    figureStyle.chain_dash[
      Math.floor((slot - 1) / figureStyle.chain_order.length) % figureStyle.chain_dash.length
    ]
  return dash === "none" ? undefined : dash
}
