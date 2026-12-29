import {
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type UIEvent,
} from "react"
import { create } from "zustand"
import type { SortKey } from "./traceIndex"

interface Layout {
  generation: number
  query: string
  filter: boolean
  criterion: "available" | "below" | "missing"
  threshold: string
  sort?: SortKey
  descending: boolean
  overlay: boolean
  labels: boolean
  separateScales: boolean
  jointLayer: number
  highlight?: number
  compareEss: boolean
  sampling: boolean
  methods: boolean
  distributionGroup?: string
}

// Transient UI state belongs to the tool, never to a Rust request. Search text
// and scroll positions stay in this window when navigating to another tool.
export const useTracerUI = create<Layout>(() => ({
  generation: 0,
  query: "",
  filter: false,
  criterion: "below",
  threshold: "200",
  descending: false,
  overlay: false,
  labels: true,
  separateScales: false,
  jointLayer: 0,
  compareEss: false,
  sampling: false,
  methods: false,
}))
export const setTracerUI = useTracerUI.setState

const scrolls = new Map<string, [number, number]>()
export const lanePositions = new Map<string, number>()
export const tableFocus: { parameter?: string; lead?: string; file?: string } = {}
export const fileStates = new Map<string, { state: string; samples: number }>()
export interface ChartWindow {
  identity: string
  start?: number
  end?: number
  selected?: Record<string, boolean>
}
export const chartWindows = new Map<"joint" | "marginal", ChartWindow>()
// A new project or host must not inherit searches, selected legend layers,
// transient dialogs, in-flight pointer gestures or positions from the old one.
// Stored divider widths are application preferences and contain no file data.
export function resetTracerUI() {
  scrolls.clear()
  lanePositions.clear()
  fileStates.clear()
  chartWindows.clear()
  delete tableFocus.file
  delete tableFocus.parameter
  delete tableFocus.lead
  setTracerUI({ ...useTracerUI.getInitialState(), generation: useTracerUI.getState().generation + 1 }, true)
}
export function clearScroll(key: string) {
  scrolls.delete(key)
}

// Reversing WebKit's animated End with Home can strand a scrollable panel
// one pixel from the edge. Jump only when the viewport itself has focus.
// Plots inside it use these keys to inspect their first and last samples.
export function jumpPanelEdge(e: KeyboardEvent<HTMLDivElement>) {
  const node = e.currentTarget
  if (
    (e.key !== "Home" && e.key !== "End") ||
    e.target !== node ||
    e.defaultPrevented ||
    e.shiftKey ||
    e.altKey ||
    e.ctrlKey ||
    e.metaKey ||
    node.scrollHeight <= node.clientHeight
  )
    return
  e.preventDefault()
  node.scrollTo({ top: e.key === "Home" ? 0 : node.scrollHeight, behavior: "instant" })
  return node.scrollTop
}

// These keys identify a fixed number of panels, never individual log files
// or parameters. Only virtualized views need a React update on vertical scroll.
export function usePanelScroll<T extends HTMLElement = HTMLDivElement>(
  key: string,
  ready: boolean,
  virtual = false,
) {
  const ref = useRef<T>(null)
  const [top, setTop] = useState(() => scrolls.get(key)?.[0] ?? 0)
  const [height, setHeight] = useState(400)
  useLayoutEffect(() => {
    const node = ref.current
    if (!node || !ready) return
    const [y, x] = scrolls.get(key) ?? [0, 0]
    if (x || y) node.scrollTo(x, y)
    if (!virtual) return
    setTop(node.scrollTop)
    setHeight(node.clientHeight)
    const observer = new ResizeObserver(([entry]) => setHeight(Math.round(entry.contentRect.height)))
    observer.observe(node)
    return () => observer.disconnect()
  }, [ready, virtual, key])
  function onScroll(e: UIEvent<T>) {
    const node = e.currentTarget
    if (ready) scrolls.set(key, [node.scrollTop, node.scrollLeft])
    if (virtual) setTop(node.scrollTop)
  }
  const moveTo = useCallback(
    (y: number) => {
      const node = ref.current
      if (!node) return
      node.scrollTop = y
      if (ready) scrolls.set(key, [node.scrollTop, node.scrollLeft])
      // Synchronize the virtual window before paint rather than waiting for
      // the next browser scroll event after a large jump.
      if (virtual) setTop(node.scrollTop)
    },
    [key, ready, virtual],
  )
  return { ref, onScroll, top, height, moveTo }
}

const storageKey = "sophy.tracer.sizes.v1"
const dimensions = ["params", "files", "side", "density", "statistic", "mean", "ess", "kind"] as const
type Dimension = (typeof dimensions)[number]
const sizes: Partial<Record<Dimension, number>> = {}
const variable = (name: Dimension) => "--tracer-" + name

function save() {
  try {
    localStorage.setItem(storageKey, JSON.stringify(sizes))
  } catch {
    // The workspace is still resizable with unavailable or read-only storage.
  }
}
export function useTraceSizes() {
  useLayoutEffect(() => {
    const root = document.querySelector<HTMLElement>(".sp-app")
    if (!root) return
    try {
      const stored = JSON.parse(localStorage.getItem(storageKey) || "{}")
      for (const name of dimensions) {
        const size = stored[name]
        if (Number.isFinite(size) && size > 0 && size <= 16384) sizes[name] = size
      }
    } catch {
      // Ignore invalid saved dimensions.
    }
    for (const name of dimensions) {
      if (sizes[name]) root.style.setProperty(variable(name), sizes[name] + "px")
    }
  }, [])
}

// The shared View settings dialog can reset the layout while a different
// tool is active and no Tracer panel is mounted.
function resetSizes() {
  scrolls.clear()
  lanePositions.clear()
  const root = document.querySelector<HTMLElement>(".sp-app")
  for (const name of dimensions) {
    root?.style.removeProperty(variable(name))
    delete sizes[name]
  }
  save()
}
if (typeof window !== "undefined") window.addEventListener("sophy:reset-tracer", resetSizes)

interface Drag {
  id: number
  start: number
  before?: number
  size: number
  max: number
}

export function TraceSplitter({
  name,
  label,
  target,
  min,
  max,
}: {
  name: Dimension
  label: string
  target: string
  min: number
  max: number
}) {
  const ref = useRef<HTMLDivElement>(null)
  const drag = useRef<Drag | undefined>(undefined)
  const horizontal = name === "files" || name === "density"
  const sign = name === "side" ? -1 : 1
  const coordinate = (e: PointerEvent) => (horizontal ? e.clientY : e.clientX)
  const control = () => document.getElementById(target)!
  const size = () => (horizontal ? control().offsetHeight : control().offsetWidth)
  function limit() {
    const parent = control().parentElement!
    const available = horizontal ? parent.clientHeight : parent.clientWidth
    const cap = max <= 1 ? Math.max(min, Math.floor(available * max)) : max
    // Reserve the summary height and divider required by .sp-sideplots.
    return name === "density" ? Math.max(min, Math.min(cap, available - 176)) : cap
  }
  function apply(value?: number, cap = max) {
    const root = ref.current?.closest<HTMLElement>(".sp-app")
    if (!root) return
    if (value == null) {
      delete sizes[name]
      root.style.removeProperty(variable(name))
    } else {
      const next = Math.round(Math.max(min, Math.min(cap, value)))
      sizes[name] = next
      root.style.setProperty(variable(name), next + "px")
    }
  }
  function finish(cancel = false) {
    const d = drag.current
    const node = ref.current
    if (!d || !node) return
    drag.current = undefined
    if (cancel) apply(d.before, d.max)
    if (node.hasPointerCapture(d.id)) node.releasePointerCapture(d.id)
    delete node.dataset.moving
    save()
  }
  useLayoutEffect(() => {
    const el = ref.current!
    const observer = new ResizeObserver(() => {
      if (!control() || !el.isConnected || !el.offsetWidth) return
      const value = size()
      el.setAttribute("aria-valuenow", String(value))
      el.setAttribute("aria-valuemax", String(Math.max(value, limit())))
      el.setAttribute("aria-valuetext", value + " px")
    })
    observer.observe(control())
    const cancel = () => finish(true)
    window.addEventListener("blur", cancel)
    return () => {
      observer.disconnect()
      window.removeEventListener("blur", cancel)
    }
  }, [target, max, min])
  return (
    <div
      ref={ref}
      className={["files", "params", "side", "density"].includes(name) ? "sp-grip" : "tracer-column-grip"}
      role="separator"
      tabIndex={0}
      data-tracer-split={name}
      aria-label={label}
      aria-controls={target}
      aria-valuemin={min}
      aria-orientation={horizontal ? "horizontal" : "vertical"}
      title="Drag or use arrow keys. Double-click or press Enter to reset."
      onPointerDown={(e) => {
        if (e.button !== 0 || drag.current || e.isPrimary === false) return
        e.preventDefault()
        drag.current = {
          id: e.pointerId,
          start: coordinate(e),
          size: size(),
          before: sizes[name],
          max: limit(),
        }
        e.currentTarget.setPointerCapture(e.pointerId)
        e.currentTarget.focus({ preventScroll: true })
        e.currentTarget.dataset.moving = "true"
      }}
      onPointerMove={(e) => {
        const d = drag.current
        if (d && d.id === e.pointerId) apply(d.size + sign * (coordinate(e) - d.start), d.max)
      }}
      onPointerUp={(e) => {
        if (e.pointerId === drag.current?.id) finish()
      }}
      onPointerCancel={() => finish(true)}
      onLostPointerCapture={() => finish(true)}
      onDoubleClick={() => {
        apply()
        save()
      }}
      onKeyDown={(e) => {
        const lower = horizontal ? "ArrowUp" : "ArrowLeft"
        const higher = horizontal ? "ArrowDown" : "ArrowRight"
        if (e.key === "Escape" && drag.current) return finish(true)
        if (![lower, higher, "Home", "End", "Enter"].includes(e.key)) return
        e.preventDefault()
        e.stopPropagation()
        const cap = limit()
        const delta = (e.shiftKey ? 32 : 8) * sign * (e.key === lower ? -1 : 1)
        apply(
          e.key === "Enter" ? undefined : e.key === "Home" ? min : e.key === "End" ? cap : size() + delta,
          cap,
        )
        save()
      }}
    />
  )
}
