import type { ECharts } from "echarts/core"
import type { Options, Task } from "./engine"
import type { Workspace } from "./workspace"
import { useTracerUI } from "@/ice/TraceLayout"

// Read chart presentation only at export time. Never copy the posterior,
// request a new preview, or subscribe the application to pointer movement.
type View = { options: Options; empty?: boolean }
type Reader = () => View
const mounted = new Map<string, Reader>()
type HistoryLayer = FigureLayer & { x?: string; y?: string }
const histories = new Set<() => HistoryLayer[]>()
// A temporal analysis can have several independently zoomed canvases.
// Each canvas reports its visible layers, with the axes used to display them.
export function registerHistory(read: () => HistoryLayer[]) {
  histories.add(read)
  return () => {
    histories.delete(read)
  }
}
function historyView(): View {
  const layers = [...histories].flatMap((read) => read()).sort((a, b) => a.index - b.index)
  const units = [...new Map(layers.map((l) => [l.pane, l])).values()]
  const view = plottedLayers(
    layers,
    undefined,
    units.map((l) => l.x),
    units.map((l) => l.y),
  )
  view.options.legend = "top"
  return view
}

export function registerFigure(panel: string, read: Reader) {
  mounted.set(panel, read)
  return () => {
    if (mounted.get(panel) === read) mounted.delete(panel)
  }
}

export function figureDefaults(w: Workspace, task: Task): Options {
  if (w.screen !== "Traces") return {}
  const state = useTracerUI.getState()
  if (w.tracerTab === "trace") {
    const options: Options = { "plot-layout": state.overlay ? "parameter" : "layer" }
    if (w.tracerRange && BigInt(w.tracerRange[0]) < BigInt(w.tracerRange[1]))
      options["x-range"] = w.tracerRange.join("..")
    return options
  }
  if (w.tracerTab !== "marginal" && w.tracerTab !== "joint") return {}
  const options: Options = { legend: state.labels ? "top" : "none" }
  if (
    w.tracerTab === "marginal" &&
    state.separateScales &&
    ["histogram", "density"].includes(task.options.panel)
  )
    options["plot-layout"] = "parameter"
  return options
}

export function figureForExport(w: Workspace, task: Task, publication: boolean): View {
  if (publication) return { options: {} }
  if (task.action === "demography" && histories.size) return historyView()
  const id = w.screen === "Traces" ? w.tracerTab : undefined
  const shown = id ? mounted.get(id)?.() : undefined
  return { options: { ...figureDefaults(w, task), ...shown?.options }, empty: shown?.empty }
}

export type FigureLayer = { index: number; caption: string; pane: string }
export function plottedLayers(
  layers: FigureLayer[],
  selected?: Record<string, boolean>,
  ranges?: (string | undefined)[],
  yRanges?: (string | undefined)[],
): View {
  const options: Options = {}
  const visible = layers.filter((l) => selected?.[l.caption] !== false)
  if (!visible.length) return { options, empty: true }
  // Indices are from the original Rust layer list. Filtering after assigning
  // colour preserves the same hue when the first legend entry is hidden.
  options["plot-layers"] = visible.map((l) => l.index).join(",")
  for (const [name, values] of [
    ["plot-x-ranges", ranges],
    ["plot-y-ranges", yRanges],
  ] as const) {
    if (!values?.length) continue
    const order = [...new Set(layers.map((l) => l.pane))]
    const used = [...new Set(visible.map((l) => l.pane))]
    const chosen = used.map((pane) => values[order.indexOf(pane)])
    if (chosen.every(Boolean)) options[name] = chosen.join(",")
  }
  return { options }
}

// ECharts has already resolved the slider percentages against each axis.
// Capture actual data coordinates, including non-identical facet ranges.
export function visibleRanges(chart: ECharts | undefined, axes: number, axis = "xAxis") {
  if (!chart || chart.isDisposed()) return
  type Model = {
    getComponent: (
      type: string,
      index: number,
    ) =>
      | {
          axis: { scale: { getExtent: () => number[] } }
        }
      | undefined
  }
  const model = (chart as unknown as { getModel: () => Model }).getModel()
  return Array.from({ length: axes }, (_, i) => {
    const extent = model.getComponent(axis, i)?.axis.scale.getExtent()
    if (extent && extent.every(Number.isFinite) && extent[0] < extent[1]) return extent.join("..")
  })
}
