import { locale } from "./i18n"
export function display(value: unknown, compact = true, key = ""): string {
  if (value == null || value === "") return "—"
  if (Array.isArray(value)) {
    const fields = value.map((item) => display(item, compact))
    if (/^(hpd|cpd)\d+$/.test(key)) return fields.join(" – ")
    return "[" + fields.join(", ") + "]"
  }
  if (typeof value === "object") return JSON.stringify(value)
  if (compact && typeof value === "number" && !Number.isInteger(value))
    return Number(value.toPrecision(6)).toString()
  return String(value)
}
export const number = new Intl.NumberFormat(locale)
export function bytes(n: number) {
  return n < 1024
    ? n + " B"
    : n < 2 ** 20
      ? (n / 1024).toFixed(1) + " KiB"
      : (n / 2 ** 20).toFixed(1) + " MiB"
}
