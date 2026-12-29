import type { CSSProperties } from "react"
import figureStyle from "../../../../crates/trace/assets/figure-style.json"
export { figureStyle }
export const anchors = figureStyle.discrete
export const chainVariables = Object.fromEntries(
  figureStyle.chain_order.map((key, i) => ["--sp-chain-" + (i + 1), anchors[key]]),
) as CSSProperties

/** Exact series styles from the Rust renderer, prior to compositing on the page. */
export interface Paint {
  color: string
  dash: string
  alpha: number
}
export function lineType(paint: Paint) {
  return paint.dash === "none" ? ("solid" as const) : paint.dash.split(" ").map(Number)
}
export function fillColor(color: string, alpha: number) {
  return (
    "rgba(" + [1, 3, 5].map((i) => Number.parseInt(color.slice(i, i + 2), 16)).join(",") + "," + alpha + ")"
  )
}

export function palette(count: number) {
  if (count >= 2 && count < 6)
    return Array.from({ length: count }, (_, i) => anchors[Math.floor((i * 5) / (count - 1))])
  if (count <= anchors.length) return anchors.slice(0, count)
  const channel = (i: number, start: number) => Number.parseInt(anchors[i].slice(start, start + 2), 16)
  return Array.from({ length: count }, (_, i) => {
    const x = (i / (count - 1)) * (anchors.length - 1)
    const a = Math.min(anchors.length - 2, Math.floor(x))
    return (
      "#" +
      [1, 3, 5]
        .map((k) => {
          const v = channel(a, k)
          return Math.round(v + (channel(a + 1, k) - v) * (x - a))
            .toString(16)
            .padStart(2, "0")
        })
        .join("")
    )
  })
}

// Chain numbers survive filtering. Repeated hues are distinguished by dash.
export function chainPalette(count: number) {
  const order = figureStyle.chain_order
  return Array.from({ length: count }, (_, i) => anchors[order[i % order.length]])
}
