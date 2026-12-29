// Discrete palettes 1 and 2, in the same order as the Rust PDF/SVG renderer.
// These are presentation colors only. No interpolated samples enter the data.
export const anchors = [
  "#0072b2",
  "#56b4e9",
  "#009e73",
  "#f0e442",
  "#e69f00",
  "#d55e00",
  "#8ecae6",
  "#219ebc",
  "#023047",
  "#ffb703",
  "#fb8500",
]
export function palette(count: number) {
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
