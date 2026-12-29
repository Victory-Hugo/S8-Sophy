export function display(value: unknown, compact = true): string {
  if (value == null || value === "") return "—"
  if (Array.isArray(value)) return value.map(v => display(v, compact)).join(" – ")
  if (typeof value === "object") return JSON.stringify(value)
  if (compact && typeof value === "number" && !Number.isInteger(value)) return Number(value.toPrecision(6)).toString()
  return String(value)
}
export const number = new Intl.NumberFormat("en-US")
export const short = (v: number) => Number(v.toPrecision(4)).toString()
export function bytes(n: number) {
  return n < 1024 ? n + " B" : n < 2 ** 20 ? (n / 1024).toFixed(1) + " KiB" : (n / (2 ** 20)).toFixed(1) + " MiB"
}
