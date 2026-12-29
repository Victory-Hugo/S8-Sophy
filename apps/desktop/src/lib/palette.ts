// tidyplots friendly and seaside, in the same order as the Rust PDF/SVG renderer.
// These are presentation colors only. No interpolated samples enter the data.
export const anchors = [
  "#0072b2",
  "#56b4e9",
  "#009e73",
  "#f5c710",
  "#e69f00",
  "#d55e00",
  "#8ecae6",
  "#219ebc",
  "#023047",
  "#ffb703",
  "#fb8500",
]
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

// Default interactive chain comparisons need high hue contrast even when
// overlaid. Pick blue/vermilion on paper, sky blue/orange on dark surfaces.
// The Rust publication palette and explicit grouping retain the given order.
export function chainPalette(count: number, dark: boolean) {
  if (count > anchors.length) return palette(count)
  const order = dark ? [1, 4, 2, 5, 3, 6, 10, 7, 9, 0, 8] : [0, 5, 2, 4, 8, 7, 10, 1, 9, 6, 3]
  return order.slice(0, count).map((i) => anchors[i])
}
