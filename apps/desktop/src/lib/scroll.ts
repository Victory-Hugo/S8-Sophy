import { useLayoutEffect, useRef, type UIEvent } from "react"
import type { Screen } from "./workspace"
import { useApp } from "./store"

type Location = { path: number[]; top: number; left: number }
const views = new Map<Screen, Map<string, Location>>()
// Remember only nodes that actually scrolled. Child indices avoid storing
// private file names or query text and do not require a layout measurement.
export function useViewScroll(screen: Screen) {
  const ref = useRef<HTMLElement>(null)
  const loaded = useApp((s) => !!s.result)
  const host = useApp((s) => s.host)
  const reload = useApp((s) => s.reload)
  useLayoutEffect(() => {
    views.clear()
  }, [host, reload])
  useLayoutEffect(() => {
    if (screen === "Traces") return // The virtual parameter table owns its scroll model.
    const saved = views.get(screen)
    if (!saved?.size) return
    for (const position of saved.values()) {
      let node = ref.current
      for (const i of position.path) node = node?.children[i] as HTMLElement | null
      if (node instanceof HTMLElement) node.scrollTo(position.left, position.top)
    }
  }, [screen, loaded])
  function onScrollCapture(event: UIEvent<HTMLElement>) {
    if (screen === "Traces") return
    let node = event.target as HTMLElement
    const { scrollTop: top, scrollLeft: left } = node
    const path: number[] = []
    while (node !== ref.current) {
      if (!node.parentElement) return
      path.unshift(Array.prototype.indexOf.call(node.parentElement.children, node))
      node = node.parentElement
    }
    const saved = views.get(screen) ?? new Map<string, Location>()
    const key = path.join(".")
    if (top || left) saved.set(key, { path, top, left })
    else saved.delete(key)
    views.set(screen, saved)
  }
  return { ref, onScrollCapture }
}
