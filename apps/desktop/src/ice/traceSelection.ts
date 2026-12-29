// Selection is expressed in *display* order. A drag has a fixed origin and
// baseline set. Reversing direction never toggles an already visited row twice.
export interface Modifiers {
  ctrlKey: boolean
  metaKey: boolean
  shiftKey: boolean
}

export function beginSelection(
  names: string[],
  index: number,
  anchor: string | undefined,
  selected: Set<string>,
  keys: Modifiers,
) {
  const from = keys.shiftKey && anchor ? names.indexOf(anchor) : -1
  const start = from < 0 ? index : from
  const extend = keys.ctrlKey || keys.metaKey
  const remove = extend && !keys.shiftKey && selected.has(names[index])
  return {
    start,
    includes(row: number, end: number) {
      if (row >= Math.min(start, end) && row <= Math.max(start, end)) return !remove
      return extend && selected.has(names[row])
    },
    commit(end: number) {
      const range = names.slice(Math.min(start, end), Math.max(start, end) + 1)
      if (!extend) return range
      const next = new Set(selected)
      for (const name of range) {
        if (remove) next.delete(name)
        else next.add(name)
      }
      // Keep hidden selected rows when adding/removing a filtered row.
      return Array.from(next)
    },
  }
}

export function keyboardIndex(key: string, current: number, length: number, page: number) {
  if (!length) return
  if (key === "Home") return 0
  if (key === "End") return length - 1
  const down = key === "ArrowDown" || key === "PageDown"
  if (!down && key !== "ArrowUp" && key !== "PageUp") return
  if (current < 0) return down ? 0 : length - 1
  const distance = key.startsWith("Page") ? Math.max(1, page - 1) : 1
  return Math.max(0, Math.min(length - 1, current + (down ? distance : -distance)))
}

export const rowHeight = 25
export const headerHeight = 26

export function centeredRow(index: number, viewport: number) {
  const space = Math.max(0, viewport - headerHeight - rowHeight)
  return Math.max(0, Math.round(index * rowHeight - space / 2))
}

export function rowUnderPointer(y: number, scroll: number, height: number, length: number) {
  const offset = scroll + Math.max(0, Math.min(height - 1, y) - headerHeight)
  return Math.max(0, Math.min(length - 1, Math.floor(offset / rowHeight)))
}

// Pixels per second. A pointer just inside the margin advances by a few rows
// per second. Continuing past the edge accelerates, including on high-DPI displays.
export function edgeScroll(y: number, height: number) {
  const edge = Math.min(26, (height - headerHeight) / 3)
  const speed = (distance: number) => Math.min(1500, 80 + Math.max(0, distance) * 13)
  if (y < headerHeight + edge) return -speed(headerHeight + edge - y)
  if (y > height - edge) return speed(y - height + edge)
  return 0
}

export function visibleWindow(length: number, top: number, height: number, stride = rowHeight) {
  // Keep ordinary files entirely accessible to screen readers. Virtualize
  // long lists instead of mounting thousands of empty off-screen buttons.
  if (length <= 100) return [0, length] as const
  const rows = Math.max(1, Math.ceil(height / stride))
  const first = Math.min(Math.max(0, length - rows), Math.max(0, Math.floor(top / stride)))
  return [Math.max(0, first - 6), Math.min(length, first + rows + 6)] as const
}
