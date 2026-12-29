export type StateRange = [string, string]

// Project pixels to integer states without rounding an absolute MCMC state
// through Number. Keep the full set of samples inside the brush endpoints.
export function brushRange(
  min: string,
  max: string,
  start: number,
  end: number,
  width: number,
): StateRange | undefined {
  if (!Number.isFinite(width) || width <= 0 || !Number.isFinite(start) || !Number.isFinite(end)) return
  const low = Math.max(0, Math.min(start, end)),
    high = Math.min(width, Math.max(start, end))
  if (high - low < 4) return
  const base = BigInt(min),
    span = BigInt(max) - base
  if (span <= 0n) return
  const units = (v: number) => BigInt(Math.round(v * 1024))
  const scale = units(width)
  const left = base + (span * units(low)) / scale
  const right = base + (span * units(high) + scale - 1n) / scale
  return [String(left), String(right)]
}

export function validRange(range: StateRange, min: string, max: string) {
  if (!range.every((v) => /^-?\d+$/.test(v) && v.length <= 40)) return false
  const [lo, hi] = range.map(BigInt)
  return BigInt(min) <= lo && lo <= hi && hi <= BigInt(max)
}

export function drawingBudget(width: number, dpr: number) {
  // Reserve a stable gutter independent of values and tick text. Rounding
  // up takes small window changes off the IPC path without losing extrema.
  return Math.min(2048, Math.max(64, Math.ceil((Math.max(1, width - 68) * dpr) / 64) * 64))
}
