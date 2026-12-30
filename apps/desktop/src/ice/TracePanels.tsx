import { memo, useLayoutEffect, useMemo, useRef, type ReactNode, type RefObject } from "react"
import { RotateCcw } from "lucide-react"
import { init, use, type ECharts, type EChartsCoreOption } from "echarts/core"
import { CustomChart, LineChart, ScatterChart, type CustomSeriesOption } from "echarts/charts"
import { CanvasRenderer } from "echarts/renderers"
import { DataZoomComponent, GridComponent, LegendComponent, TooltipComponent } from "echarts/components"
import { change, setOption, useApp } from "@/lib/store"
import { plottedLayers, registerFigure, visibleRanges } from "@/lib/figureView"
import { palette, figureStyle, lineType } from "@/lib/palette"
import { extent, valueAxis } from "./traceAxis"
import { TraceName } from "./TraceGrid"
import {
  type ChartWindow,
  chartWindows,
  jumpPanelEdge,
  lanePositions,
  setTracerUI,
  usePanelScroll,
  useTracerUI,
} from "./TraceLayout"
import { alignedFrequencies, distributionGroups, type Layer } from "./traceLayers"
import { exact, pretty } from "./traceModel"
import { useBox } from "./TracePlots"

use([
  CanvasRenderer,
  CustomChart,
  LineChart,
  ScatterChart,
  GridComponent,
  LegendComponent,
  TooltipComponent,
  DataZoomComponent,
])

function columnRects(width: number, color: string, alpha: number): CustomSeriesOption["renderItem"] {
  return (_, api) => {
    const x = Number(api.value(0))
    const [left, top] = api.coord([x - width / 2, api.value(1)])
    const [right, bottom] = api.coord([x + width / 2, 0])
    return {
      type: "rect",
      shape: { x: left, y: top, width: Math.max(0.5, right - left - 0.4), height: Math.max(0, bottom - top) },
      style: { fill: color, fillOpacity: alpha, stroke: color, lineWidth: figureStyle.bar_edge },
    }
  }
}

// Large differences in parameter units can collapse a density into a
// vertical line on a shared axis. Stack grids on one bounded canvas so
// separate axes do not require new Rust requests or extra chart instances.
function chartGrids(count: number, legend: boolean, height: number) {
  if (count === 1) return { left: 85, right: 24, top: legend ? 50 : 20, bottom: 69 }
  const top = legend ? 46 : 17
  const stride = (height - top - 17) / count
  return Array.from({ length: count }, (_, i) => ({
    left: 85,
    right: 24,
    top: top + i * stride,
    height: Math.max(56, stride - 54),
  }))
}
function chartOptions(
  layers: Layer[],
  names: string[],
  dark: boolean,
  legend: boolean,
  saved: ChartWindow,
  columns: string[],
  height: number,
) {
  const first = layers[0]
  const scatter = first.kind === "scatter" || first.kind === "bubble"
  const ink = dark ? "#c3d6dc" : "#46636a"
  const line = dark ? "#38545d" : "#d7e5e7"
  const fallback = palette(layers.length)
  const colors = layers.map((layer, i) => layer.paint?.color ?? fallback[i])
  const split = columns.length > 1
  const xAxisIndex = split ? columns.map((_, i) => i) : 0
  const axis = (name: string, labels: string[], horizontal: boolean) => ({
    name,
    type: "value",
    scale: horizontal || scatter,
    nameLocation: "middle",
    nameRotate: horizontal ? 0 : 90,
    nameGap: horizontal ? 30 : 55,
    nameTextStyle: { color: ink, fontSize: 12 },
    axisLine: { show: true, onZero: false, lineStyle: { color: line } },
    axisLabel: {
      rotate: 0,
      color: ink,
      fontSize: 11,
      hideOverlap: true,
      formatter: (v: number) => (labels.length ? (labels[v] ?? "") : pretty(v)),
    },
    splitLine: { lineStyle: { color: line, type: "dashed" } },
    ...(labels.length
      ? {
          minInterval: 1,
          min: -1,
          max: labels.length,
          axisPointer: {
            label: { formatter: ({ value }: { value: number }) => labels[Math.round(value)] ?? "" },
          },
        }
      : {}),
  })
  const options: EChartsCoreOption = {
    animation: false,
    color: colors,
    legend: {
      show: legend,
      selected: saved.selected,
      type: "scroll",
      left: "center",
      top: 4,
      textStyle: { color: ink },
      pageTextStyle: { color: ink },
      formatter: (name: string) => (first.chain === 0 ? name.replace(/^Combined · /, "") : name),
    },
    grid: chartGrids(split ? columns.length : 1, legend, height),
    tooltip: {
      trigger: scatter ? "item" : "axis",
      renderMode: "richText",
      confine: true,
      transitionDuration: 0,
    },
    xAxis: split
      ? columns.map((column, i) => ({ ...axis(column, [], true), gridIndex: i }))
      : axis(
          scatter
            ? names[0]
            : layers.every((l) => l.column === first.column)
              ? first.column
              : "Parameter value",
          first.x_labels,
          true,
        ),
    yAxis: split
      ? columns.map((_, i) => ({
          ...axis(first.relative ? "Relative density" : "Density", [], false),
          splitNumber: 2,
          gridIndex: i,
        }))
      : axis(
          scatter
            ? names[1]
            : first.relative
              ? "Relative density"
              : first.kind === "bar"
                ? "Probability"
                : "Density",
          first.y_labels,
          false,
        ),
    dataZoom: [
      {
        type: "inside",
        filterMode: "none",
        xAxisIndex,
        zoomOnMouseWheel: split ? "ctrl" : true,
        start: saved.start ?? 0,
        end: saved.end ?? 100,
      },
      {
        type: "slider",
        filterMode: "none",
        xAxisIndex,
        height: 14,
        bottom: 4,
        showDetail: false,
        showDataShadow: false,
      },
    ],
    series: layers.map((layer, i) => {
      const grid = split ? columns.indexOf(layer.column) : 0
      const series = {
        name: layer.caption,
        data: layer.samples,
        xAxisIndex: grid,
        yAxisIndex: grid,
        clip: true,
        animation: false,
      }
      if (layer.kind === "histogram" || layer.kind === "bar") {
        return {
          ...series,
          type: "custom",
          renderItem: columnRects(layer.width ?? 0.86, colors[i], layer.paint?.alpha ?? figureStyle.bar_fill),
          encode: { x: 0, y: 1 },
        }
      }
      if (layer.kind === "bubble") {
        const stride = layer.y_labels.length
        return {
          ...series,
          type: "scatter",
          data: layer.samples.flatMap(([index, probability], cell) => {
            if (!stride || probability == null || probability <= 0) return []
            const x = Math.floor(index / stride),
              y = index % stride
            return [
              {
                name: layer.x_labels[x] + " × " + layer.y_labels[y] + " · P = " + exact(probability),
                value: [x, y, probability],
                itemStyle: {
                  color: layer.cells?.[cell]?.[0] ?? colors[i],
                  borderColor: colors[i],
                  borderWidth: 1.3,
                },
              },
            ]
          }),
          symbolSize: (point: number[]) => Math.max(2, Math.sqrt(point[2]) * 80),
          itemStyle: { opacity: 1 },
        }
      }
      if (scatter)
        return {
          ...series,
          type: "scatter",
          symbolSize: 4,
          itemStyle: { color: colors[i], opacity: layer.paint?.alpha ?? figureStyle.scatter_alpha },
        }
      return {
        ...series,
        type: "line",
        showSymbol: false,
        showAllSymbol: false,
        connectNulls: false,
        lineStyle: {
          color: colors[i],
          width: figureStyle.stroke,
          type: layer.paint ? lineType(layer.paint) : "solid",
        },
        areaStyle: { color: colors[i], opacity: layer.paint?.alpha ?? figureStyle.density_fill },
      }
    }),
  }
  return options
}

const CanvasPlot = memo(function CanvasPlot({
  layers,
  names,
  dark,
  legend,
  split,
  chart,
}: {
  layers: Layer[]
  names: string[]
  dark: boolean
  legend: boolean
  split: boolean
  chart: RefObject<ECharts | undefined>
}) {
  const node = useRef<HTMLDivElement>(null)
  const frame = usePanelScroll("distribution-scales", split)
  const columns = useMemo(() => (split ? [...new Set(layers.map((l) => l.column))] : []), [split, layers])
  const layout = useRef({ count: 1, legend })
  // Partial repaints can erase clipped custom columns under a moving tooltip.
  // Keep dirty rectangles for curves and scatter plots, including large grids.
  const useDirtyRect = !layers.some((layer) => layer.kind === "histogram" || layer.kind === "bar")
  useLayoutEffect(() => {
    if (!split) return
    // ECharts cancels the browser's scroll inside each grid before checking
    // the dataZoom modifier. Let only Ctrl+wheel reach the chart. Keep native
    // scrolling, including touchpad inertia and the browser's line settings.
    const box = node.current!
    function routeWheel(event: Event) {
      if (!(event as WheelEvent).ctrlKey) event.stopPropagation()
    }
    const options = { capture: true, passive: true }
    box.addEventListener("wheel", routeWheel, options)
    box.addEventListener("mousewheel", routeWheel, options)
    return () => {
      box.removeEventListener("wheel", routeWheel, options)
      box.removeEventListener("mousewheel", routeWheel, options)
    }
  }, [split])
  useLayoutEffect(() => {
    const box = node.current!
    const instance = init(box, undefined, { renderer: "canvas", useDirtyRect })
    chart.current = instance
    const resize = new ResizeObserver(([entry]) => {
      const width = Math.round(entry.contentRect.width),
        height = Math.round(entry.contentRect.height)
      const changed = height !== instance.getHeight()
      if (!width || !height || (!changed && width === instance.getWidth())) return
      instance.resize({ width, height })
      if (changed && layout.current.count > 1)
        instance.setOption({ grid: chartGrids(layout.current.count, layout.current.legend, height) })
    })
    resize.observe(box)
    return () => {
      resize.disconnect()
      instance.dispose()
      chart.current = undefined
    }
  }, [useDirtyRect])
  useLayoutEffect(() => {
    const instance = chart.current!
    const type = layers[0].kind === "bubble" || layers[0].kind === "scatter" ? "joint" : "marginal"
    layout.current = { count: Math.max(columns.length, 1), legend }
    const identity = JSON.stringify([split, layers.map((l) => [l.kind, l.caption])])
    const old = chartWindows.get(type)
    const saved: ChartWindow = old?.identity === identity ? old : { identity }
    chartWindows.set(type, saved)
    instance.setOption(chartOptions(layers, names, dark, legend, saved, columns, instance.getHeight()), {
      notMerge: true,
      lazyUpdate: false,
    })
    // Event payloads carry the changed range and legend. Avoid getOption(),
    // which would clone all series on every wheel event.
    function zoom(event: unknown) {
      type Zoom = { start?: number; end?: number }
      const data = event as Zoom & { batch?: Zoom[] }
      const { start, end } = data.batch?.[0] ?? data
      if (start != null && end != null) {
        saved.start = start
        saved.end = end
      }
    }
    function select(event: unknown) {
      saved.selected = (event as { selected: Record<string, boolean> }).selected
    }
    instance.on("datazoom", zoom)
    instance.on("legendselectchanged", select)
    return () => {
      if (instance.isDisposed()) return
      instance.off("datazoom", zoom)
      instance.off("legendselectchanged", select)
    }
  }, [layers, names, dark, legend, columns, split, chart])
  return (
    <div
      className="tracer-plot-frame"
      ref={frame.ref}
      onScroll={frame.onScroll}
      onKeyDown={jumpPanelEdge}
      data-separate={split}
      tabIndex={split ? 0 : undefined}
    >
      <div
        ref={node}
        className="tracer-canvas"
        style={{ minHeight: split ? columns.length * 156 + (legend ? 65 : 36) : undefined }}
        role="img"
        aria-label={layers.map((l) => l.caption).join(", ")}
      />
    </div>
  )
})

function DistributionPlot({ layers, tracer }: { layers: Layer[]; tracer: boolean }) {
  const { element, width, height } = useBox()
  useLayoutEffect(() => {
    const saved = lanePositions.get("intervals")
    if (width && saved && element.current) element.current.scrollLeft = saved
  }, [element, width, layers])
  const range = useMemo(() => {
    const domain = extent()
    for (const layer of layers) {
      const s = layer.summary
      if (s) for (const value of [s.min, s.low, s.median, s.mean, s.high, s.max]) domain.include(value)
      if (layer.kind === "violin") for (const [value] of layer.samples) domain.include(value)
    }
    return domain.domain()
  }, [layers])
  const axis = range ? valueAxis(range, Math.max(2, Math.floor(height / 65))) : undefined
  const left = axis ? Math.max(52, ...axis.ticks.map((t) => t.label.length * 7 + 12)) : 52
  const slot = Math.max(86, (width - left - 8) / layers.length)
  const bottom = Math.max(30, height - 68)
  const py = (value: number) => bottom - (axis?.position(value) ?? 0) * (bottom - 10)
  return (
    <div
      className="tracer-distributions"
      ref={element}
      onScroll={(e) => lanePositions.set("intervals", e.currentTarget.scrollLeft)}
    >
      {axis && width > 0 && (
        <svg
          role="img"
          aria-label="Marginal distributions"
          width={left + slot * layers.length}
          height={height}
        >
          {axis.ticks.map((t) => (
            <g key={t.exact}>
              <line
                className="ice-grid"
                x1={left}
                x2="100%"
                y1={bottom - t.at * (bottom - 10)}
                y2={bottom - t.at * (bottom - 10)}
              />
              <text className="ice-tick" x={left - 6} y={4 + bottom - t.at * (bottom - 10)} textAnchor="end">
                {t.label}
              </text>
            </g>
          ))}
          {layers.map((layer, i) => {
            const s = layer.summary
            if (!s) return null
            const x = left + slot * (i + 0.5)
            const color = layer.paint?.color ?? palette(layers.length)[i]
            const half = Math.min(36, slot * 0.26)
            const low = py(s.low),
              high = py(s.high)
            const violin = layer.kind === "violin"
            const interval = layer.kind === "interval"
            const path = violin
              ? layer.samples
                  .map(
                    ([v, w], j) =>
                      (j ? "L" : "M") + (x + (w ?? 0) * slot).toFixed(2) + "," + py(v).toFixed(2),
                  )
                  .join("") + "Z"
              : ""
            const chars = Math.max(7, Math.floor((slot - 10) / 7))
            const label = String(layer.group ?? layer.column)
            return (
              <g key={i} data-distribution={layer.kind} stroke={color} strokeWidth={1.4}>
                <title>
                  {layer.caption +
                    " · Mean " +
                    s.mean +
                    " · Median " +
                    s.median +
                    " · " +
                    (violin || interval || tracer ? "95% HPD" : "Interquartile range") +
                    " " +
                    s.low +
                    " – " +
                    s.high}
                </title>
                {violin || interval ? (
                  <>
                    {violin && (
                      <path
                        d={path}
                        fill={color}
                        fillOpacity={layer.paint?.alpha ?? figureStyle.violin_fill}
                      />
                    )}
                    <line x1={x} x2={x} y1={low} y2={high} strokeWidth={3} />
                  </>
                ) : (
                  <>
                    <path
                      d={"M" + x + " " + py(s.max) + "V" + high + "M" + x + " " + low + "V" + py(s.min)}
                      fill="none"
                    />
                    <rect
                      x={x - half}
                      width={2 * half}
                      y={high}
                      height={Math.max(0.5, low - high)}
                      fill={color}
                      fillOpacity={layer.paint?.alpha ?? figureStyle.box_fill}
                    />
                    <line x1={x - half} x2={x + half} y1={py(s.median)} y2={py(s.median)} strokeWidth={2.6} />
                  </>
                )}
                <circle cx={x} cy={py(s.mean)} r={3.3} fill={figureStyle.marker_fill} />
                <text className="ice-tick" stroke="none" x={x} y={bottom + 23} textAnchor="middle">
                  {label.length > chars ? "…" + label.slice(1 - chars) : label}
                </text>
                <text className="ice-tick" stroke="none" x={x} y={bottom + 40} textAnchor="middle">
                  {layer.chain ? "Chain " + layer.chain : "Combined"}
                </text>
              </g>
            )
          })}
        </svg>
      )}
    </div>
  )
}

function Correlation({ layer, names }: { layer: Layer; names: string[] }) {
  const labels = layer.x_labels.length ? layer.x_labels : names
  const values = useMemo(
    () => new Map(layer.samples.map(([id, value], i) => [id, { value, colors: layer.cells?.[i] }])),
    [layer],
  )
  const { ref, onScroll } = usePanelScroll("matrix", true)
  return (
    <div ref={ref} onScroll={onScroll} className="sp-scroller" tabIndex={0}>
      <table
        className="tracer-matrix"
        aria-label="Correlation matrix"
        data-compact={labels.length > 9}
        style={{ minWidth: 162 + labels.length * (labels.length > 9 ? 39 : 49), height: "100%" }}
      >
        <thead>
          <tr>
            <th scope="col">Statistic</th>
            {labels.map((name, i) => (
              <th title={name} key={i} scope="col">
                {labels.length <= 4 ? <TraceName name={name} /> : i + 1}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {labels.map((name, i) => (
            <tr key={i}>
              <th scope="row">
                <div className="sp-row">
                  {labels.length > 4 && i + 1}
                  <TraceName name={name} />
                </div>
              </th>
              {labels.map((second, j) => {
                const cell = values.get(i * labels.length + j)
                const r = cell?.value
                return (
                  <td
                    key={j}
                    title={name + " × " + second + " · " + exact(r)}
                    data-r={r ?? "NA"}
                    style={{
                      backgroundColor: cell?.colors?.[0],
                      color: cell?.colors?.[1],
                      borderColor: figureStyle.marker_fill,
                    }}
                  >
                    {r == null ? "NA" : r.toFixed(labels.length < 7 ? 4 : 2)}
                  </td>
                )
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

export function TracePanels({
  layers,
  omitted,
  names,
  dark,
  joint,
  fallback,
}: {
  layers: Layer[]
  omitted: number
  names: string[]
  dark: boolean
  joint: boolean
  fallback?: ReactNode
}) {
  const together = useApp((s) => s.w.tracerCombined !== false)
  const trace = useApp((s) => s.w.options.trace)
  const display = useApp((s) => s.w.distribution)
  const distribution = ["density", "histogram", "violin", "box"].includes(display) ? display : "density"
  const legend = useTracerUI((s) => s.labels)
  const separate = useTracerUI((s) => s.separateScales)
  const chart = useRef<ECharts | undefined>(undefined)
  const matrixLayer = useTracerUI((s) => s.jointLayer)
  const preferredGroup = useTracerUI((s) => s.distributionGroup)
  const tracer = useApp((s) => s.w.compat === "tracer")
  const groups = useMemo(() => {
    const combined = layers.filter((l) => l.chain === 0)
    return distributionGroups(
      !joint && together && combined.length ? combined : layers.filter((l) => l.chain !== 0),
    )
  }, [layers, together, joint])
  const group = groups.find((g) => g.id === preferredGroup) ?? groups[0]
  const visible = useMemo(() => alignedFrequencies(group?.layers ?? []), [group])
  const first = visible[0]
  const matrix = first?.kind === "correlation"
  const bubble = first?.kind === "bubble"
  const frequencies = first?.kind === "bar"
  const intervals = visible.some((l) => l.kind === "box" || l.kind === "violin" || l.kind === "interval")
  const canSplit = !joint && !intervals && !frequencies && visible.some((l) => l.column !== first.column)
  const split = canSplit && separate
  const current = visible[matrixLayer] ?? first
  const canvasLayers = useMemo(() => (bubble ? [current] : visible), [bubble, current, visible])
  useLayoutEffect(() => {
    if (!first) return
    const key = joint ? "joint" : "marginal"
    return registerFigure(key, () => {
      const lines = matrix ? [current] : canvasLayers
      const window = intervals || matrix ? undefined : chartWindows.get(key)
      const panes = lines.map((layer, i) => ({
        index: layer.plotIndex ?? i + 1,
        caption: layer.caption,
        pane: split ? layer.column : "",
      }))
      const numeric = !intervals && !matrix && !frequencies && !bubble
      const count = new Set(panes.map((l) => l.pane)).size
      const view = plottedLayers(
        panes,
        window?.selected,
        numeric ? visibleRanges(chart.current, count) : undefined,
        numeric ? visibleRanges(chart.current, count, "yAxis") : undefined,
      )
      if (!joint) view.options["plot-layout"] = split ? "parameter" : "overlay"
      if (matrix || intervals) view.options.legend = "none"
      return view
    })
  }, [joint, first, current, canvasLayers, matrix, intervals, split, frequencies, bubble])
  return (
    <article className="sp-card sp-chart tracer-panel" data-panel={first?.kind}>
      <div className="sp-row sp-between sp-chart-head">
        {joint ? (
          <h2>
            {matrix
              ? "Correlation matrix"
              : intervals
                ? "Conditional distributions"
                : bubble
                  ? "Joint frequencies"
                  : "Joint distribution"}
          </h2>
        ) : (
          <label>
            Display
            <select
              className="sp-field"
              aria-label="Display"
              value={distribution}
              onChange={(e) => change({ distribution: e.target.value })}
            >
              <option value="density">{frequencies ? "Frequencies" : "KDE"}</option>
              <option value="histogram">Histogram</option>
              <option value="violin">Violin</option>
              <option value="box">Box plot</option>
            </select>
          </label>
        )}
        <div className="sp-row">
          {groups.length > 1 && (
            <select
              className="sp-field tracer-distribution-group"
              aria-label="Distribution group"
              title={group.title}
              value={group.id}
              onChange={(e) => setTracerUI({ distributionGroup: e.target.value })}
            >
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.title}
                </option>
              ))}
            </select>
          )}
          {!joint && distribution === "histogram" && (
            <label>
              Bins
              <select
                className="sp-field"
                aria-label="Bins"
                value={trace?.bins ?? ""}
                onChange={(e) => setOption("bins", e.target.value)}
              >
                <option value="">Auto</option>
                {[10, 20, 30, 50, 100, 150, 200].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </label>
          )}
          {canSplit && (
            <label title="Plot each parameter on its own axes while comparing chains on the same scale.">
              <input
                type="checkbox"
                checked={separate}
                onChange={(e) => setTracerUI({ separateScales: e.target.checked })}
              />
              Separate scales
            </label>
          )}
          {!joint && !intervals && !frequencies && (
            <label>
              <input
                type="checkbox"
                checked={trace?.relative === "true"}
                onChange={(e) => setOption("relative", e.target.checked ? "true" : "")}
              />
              Relative
            </label>
          )}
          {!matrix && !intervals && (
            <label>
              <input
                type="checkbox"
                checked={legend}
                onChange={(e) => setTracerUI({ labels: e.target.checked })}
              />
              Legend
            </label>
          )}
          {first && !matrix && !intervals && (
            <button
              className="sp-neutral-btn"
              aria-label="Reset zoom"
              title="Reset zoom"
              onClick={() => chart.current?.dispatchAction({ type: "dataZoom", start: 0, end: 100 })}
            >
              <RotateCcw className="sp-icon" />
            </button>
          )}
          {(matrix || bubble) && visible.length > 1 && (
            <select
              className="sp-field"
              value={visible.indexOf(current)}
              aria-label={matrix ? "Correlation chain" : "Frequency chain"}
              onChange={(e) => setTracerUI({ jointLayer: +e.target.value })}
            >
              {visible.map((l, i) => (
                <option key={i} value={i}>
                  Chain {l.chain}
                </option>
              ))}
            </select>
          )}
        </div>
      </div>
      {!first ? (
        (fallback ?? <p className="ice-empty sp-muted">No preview layers available.</p>)
      ) : matrix ? (
        <Correlation layer={current} names={names} />
      ) : intervals ? (
        <DistributionPlot layers={visible} tracer={tracer} />
      ) : (
        <CanvasPlot
          chart={chart}
          split={split}
          layers={canvasLayers}
          names={names}
          dark={dark}
          legend={legend}
        />
      )}
      {first && (
        <p className="sp-hint">
          {groups.length > 1 && "Use Distribution group to switch between different scales. "}
          {joint &&
            first.group != null &&
            first.column + " by " + names.find((n) => n !== first.column) + " · "}
          {matrix
            ? (current.unit || "Correlation") + " · −1 to +1 · NA when undefined"
            : intervals
              ? first.kind === "box"
                ? (tracer ? "Box shows 95% HPD" : "Box shows quartiles") +
                  " · Line shows median · Dot shows mean"
                : "Line shows 95% HPD · Dot shows mean"
              : joint
                ? bubble
                  ? "Bubble area shows joint probability"
                  : "Each point represents a pair of retained values"
                : frequencies
                  ? "Discrete probabilities · Scroll to zoom"
                  : split
                    ? "Scroll through plots · Ctrl + scroll or drag the slider to zoom"
                    : "Scroll to zoom · Select legend entries to isolate layers"}
          {omitted > 0 && (
            <span className="sp-warning"> · {omitted} layers omitted from preview. Select fewer chains.</span>
          )}
        </p>
      )}
    </article>
  )
}
