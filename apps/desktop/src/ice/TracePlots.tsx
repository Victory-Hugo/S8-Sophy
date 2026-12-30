import { figureStyle } from "@/lib/palette"
import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react"
import { useApp } from "@/lib/store"
import { jumpPanelEdge, lanePositions, usePanelScroll, useTracerUI } from "./TraceLayout"
import { useTraceBrush } from "./TraceZoomControls"
import { drawingBudget } from "./traceZoom"
import { chainColor, chainDash, extent, stateAxis, valueAxis, type Tick } from "./traceAxis"
import { chainTitle, exact, essLabel, type Chain, type Snapshot } from "./traceModel"

export function useBox() {
  const element = useRef<HTMLDivElement>(null)
  const [box, setBox] = useState({ width: 0, height: 0, dpr: 1 })
  useLayoutEffect(() => {
    const node = element.current
    if (!node) return
    function measure(width = node!.clientWidth, height = node!.clientHeight) {
      const dpr = window.devicePixelRatio || 1
      if (width && height)
        setBox((v) =>
          v.width === width && v.height === height && v.dpr === dpr ? v : { width, height, dpr },
        )
    }
    const observer = new ResizeObserver(([entry]) =>
      measure(Math.round(entry.contentRect.width), Math.round(entry.contentRect.height)),
    )
    observer.observe(node)
    // Moving between monitors can change the pixel ratio without changing
    // the CSS content box. Re-arm the query at the new display density.
    let resolution: MediaQueryList | undefined
    function watchDisplay() {
      resolution?.removeEventListener("change", watchDisplay)
      resolution = window.matchMedia("(resolution: " + (window.devicePixelRatio || 1) + "dppx)")
      resolution.addEventListener("change", watchDisplay)
      measure()
    }
    watchDisplay()
    const stopRatioCheck = observeRatio(watchDisplay)
    return () => {
      stopRatioCheck()
      observer.disconnect()
      resolution?.removeEventListener("change", watchDisplay)
    }
  }, [])
  return { element, ...box }
}

// Some embedded Chromium versions update devicePixelRatio without firing a
// resolution media-query or resize event. Keep one lightweight fallback per
// mounted workspace, without reading layout until the ratio actually changes.
const displays = new Set<() => void>()
let displayCheck: ReturnType<typeof setInterval> | undefined
function observeRatio(measure: () => void) {
  displays.add(measure)
  if (displays.size === 1) {
    let current = window.devicePixelRatio
    displayCheck = setInterval(() => {
      if (document.hidden || window.devicePixelRatio === current) return
      current = window.devicePixelRatio
      for (const remeasure of displays) remeasure()
    }, 750)
  }
  return () => {
    displays.delete(measure)
    if (!displays.size) clearInterval(displayCheck)
  }
}

interface Dot {
  x: number
  y: number
  coordinate: number | string
  value: number | string
  burn?: boolean
  color: string
  slot?: number
}

// Never interpolate over a missing interval. Show coordinates of actual
// points retained by the engine for the current display resolution.
function useProbe(points: Dot[], { file, column }: Pick<Chain, "file" | "column">) {
  const [cursor, setCursor] = useState<{
    index: number
    point: Dot
    file: string
    column: string
    keyboard: boolean
  }>()
  // A delayed width-specific preview can replace all Dot objects between
  // Home and the next paint. Preserve a keyboard readout only when the new
  // preview actually contains that sample. End tracks the last position.
  const at = cursor?.index === -1 ? points.length - 1 : cursor?.index
  const candidate = at == null ? undefined : points[at]
  const active =
    cursor &&
    candidate &&
    cursor.file === file &&
    cursor.column === column &&
    (candidate === cursor.point ||
      (cursor.keyboard &&
        candidate.coordinate === cursor.point.coordinate &&
        candidate.value === cursor.point.value &&
        candidate.slot === cursor.point.slot &&
        candidate.burn === cursor.point.burn))
      ? candidate
      : undefined
  const bins = useMemo(() => new Map<number, number[]>(), [points])
  const clear = () => setCursor(undefined)
  function inspect(index: number | undefined, keyboard: boolean) {
    if (index == null) return clear()
    const point = points.at(index)
    if (!point) return clear()
    if (cursor?.point === point && cursor.keyboard === keyboard && index === cursor.index) return
    setCursor({ index, point, column, file, keyboard })
  }
  function onPointerMove(e: PointerEvent<SVGSVGElement>) {
    const rect = e.currentTarget.getBoundingClientRect()
    const x = e.clientX - rect.left,
      y = e.clientY - rect.top
    let best = Infinity,
      index: number | undefined
    // Index by horizontal pixel band only on first hover. Work per move
    // then depends on the hit area, not on every point in every chain.
    if (!bins.size) {
      for (let i = 0; i < points.length; i++) {
        const key = Math.floor(points[i].x / 18)
        const group = bins.get(key)
        if (group) group.push(i)
        else bins.set(key, [i])
      }
    }
    const hit = Math.floor(x / 18)
    for (let group = hit - 1; group <= hit + 1; group++) {
      for (const i of bins.get(group) ?? []) {
        const p = points[i],
          dx = x - p.x,
          dy = y - p.y
        if (Math.abs(dx) > 18) continue
        const distance = dx * dx + dy * dy * 0.06
        if (distance < best) {
          best = distance
          index = i
        }
      }
    }
    inspect(index, false)
  }
  function onKeyDown(e: KeyboardEvent<SVGSVGElement>) {
    if (!points.length) return
    const index = active ? at : undefined
    const next =
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? points.length - 1
          : e.key === "ArrowLeft"
            ? (index ?? points.length) - 1
            : e.key === "ArrowRight"
              ? (index ?? -1) + 1
              : undefined
    if (next === undefined) return
    e.preventDefault()
    inspect(e.key === "End" ? -1 : Math.min(points.length - 1, Math.max(0, next)), true)
  }
  return {
    active,
    events: {
      onPointerMove,
      onPointerLeave: cursor?.keyboard ? undefined : clear,
      onBlur: clear,
      onKeyDown,
      tabIndex: points.length ? 0 : undefined,
    },
  }
}

function Probe({ point, width }: { point: Dot; width: number }) {
  return (
    <output className="ice-point" hidden={!point} style={point.x > width / 2 ? { left: 3 } : { right: 3 }}>
      <span className="sp-dot" style={{ backgroundColor: point.color }} />
      {point.slot == null ? "" : "Chain " + point.slot + " · "}
      {typeof point.coordinate === "string"
        ? (point.burn ? "Burn-in · " : "") + "State " + point.coordinate + " · " + point.value
        : point.coordinate + " · Density " + point.value}
    </output>
  )
}

function path(points: Dot[]) {
  // Preserve the renderer's 0.01 px resolution without allocating a second
  // array of strings. Numeric readouts keep the original Rust point values.
  let data = ""
  for (let i = 0; i < points.length; i++) {
    const { x, y } = points[i]
    data += (i ? "L" : "M") + Math.round(x * 100) / 100 + "," + Math.round(y * 100) / 100
  }
  return data
}

function xLabels(ticks: Tick[], left: number, width: number, container: number) {
  let previous = -Infinity
  return ticks.flatMap((t) => {
    const half = t.label.length * 3.95 + 1
    const x = left + width * t.at
    const center = Math.min(container - half - 2, Math.max(half + 2, x))
    if (center - half < previous + 7 || center < half || Math.abs(center - x) > half + 1) return []
    previous = center + half
    return [{ ...t, center, x }]
  })
}

function chainScale(snapshot: Snapshot, showBurn: boolean, overlay: boolean) {
  const bounds = extent()
  for (const { workspace } of snapshot.chains) {
    for (const group of showBurn ? [workspace.burnin_segments, workspace.segments] : [workspace.segments]) {
      for (const segment of group) for (const [, value] of segment) bounds.include(value)
    }
  }
  const range = bounds.domain()
  if (!range) return
  const y = valueAxis(range, overlay ? 5 : 2)
  if (snapshot.labels.length) {
    y.ticks = [...new Set(range)].map((v) => ({
      at: y.position(v),
      label: snapshot.labels[v] ?? String(v),
      exact: String(v),
    }))
  }
  return y
}

interface RowProps {
  chain: Chain
  overlay?: Chain[]
  showBurn: boolean
  left: number
  span: number
  width: number
  height: number
  row: number
  x: ReturnType<typeof stateAxis>
  y: ReturnType<typeof chainScale>
  labels: string[]
  compact: boolean
}

function mapLines(
  snapshot: Chain[],
  x: RowProps["x"],
  y: RowProps["y"],
  left: number,
  span: number,
  height: number,
  labels: string[],
  showBurn: boolean,
) {
  const px = (state: string) => left + x.position(state) * span
  const py = (v: number) => height - 9 - (y?.position(v) ?? 0.5) * (height - 18)
  const limit = (v: number) => Math.max(left, Math.min(left + span, v))
  const points: Dot[] = []
  const layers = snapshot.map((chain) => {
    const { slot, workspace: view } = chain
    const color = chainColor(slot)
    const segments: { d: string; burn: boolean; from: number; to: number; single?: Dot }[] = []
    for (const burn of [true, false]) {
      if (burn && !showBurn) continue
      for (const data of burn ? view.burnin_segments : view.segments) {
        if (!data.length) continue
        const dots = data.map(([state, value]) => ({
          x: px(state),
          y: py(value),
          color,
          slot: snapshot.length > 1 ? slot : undefined,
          coordinate: state,
          value: labels[value] ?? value,
          burn,
        }))
        points.push(...dots)
        segments.push({
          d: path(dots),
          burn,
          from: dots[0].x,
          to: dots[dots.length - 1].x,
          single: dots.length === 1 ? dots[0] : undefined,
        })
      }
    }
    const threshold =
      showBurn && chain.removed > 0 && view.first_retained_state !== null
        ? px(view.first_retained_state)
        : undefined
    const boundary =
      threshold != null && threshold >= left && threshold <= left + span ? threshold : undefined
    const start = limit(px(view.raw_first_state))
    const end = limit(threshold ?? px(view.raw_last_state))
    return { slot, color, segments, start, end, boundary, view, removed: chain.removed }
  })
  return { layers, points }
}

const TraceRow = memo(function TraceRow({
  chain,
  overlay,
  showBurn,
  left,
  span,
  width,
  height,
  row,
  x,
  y,
  labels,
  compact,
}: RowProps) {
  const { slot, workspace: view } = chain
  const color = chainColor(slot)
  const base = height - 9
  const mapping = useMemo(
    () => mapLines(overlay ?? [chain], x, y, left, span, height, labels, showBurn),
    [overlay, chain, x, y, left, span, height, labels, showBurn],
  )
  const { active, events } = useProbe(mapping.points, chain)
  const marks = useMemo(
    () => (
      <>
        {x.ticks.map((t) => (
          <line
            className="ice-grid"
            key={t.exact}
            x1={left + t.at * span}
            x2={left + t.at * span}
            y1={0}
            y2={height}
          />
        ))}
        {y?.ticks.map((t, i) => (
          <g key={i} transform={"translate(0 " + (base - t.at * (height - 18)) + ")"}>
            <line className="ice-grid" x1={left} x2={left + span} y1={0} y2={0} />
            <text className="ice-tick" x={left - 7} y={4} textAnchor="end">
              <title>{t.exact}</title>
              {labels.length && t.label.length > 9 ? t.label.slice(0, 8) + "…" : t.label}
            </text>
          </g>
        ))}
        {mapping.layers.map(({ slot, color, segments, start, end, boundary, view, removed }) => (
          <g key={slot} data-trace-chain={slot}>
            {showBurn && removed > 0 && !view.restarts && end > start && (
              <rect
                className="ice-burn"
                x={start}
                width={end - start}
                y={0}
                height={height}
                style={{ fill: color, opacity: figureStyle.burn_area / mapping.layers.length }}
              />
            )}
            {boundary != null && (
              <line
                data-state={view.first_retained_state}
                x1={boundary}
                x2={boundary}
                y1={0}
                y2={height}
                className="ice-boundary"
              />
            )}
            {segments.map(({ d, burn, single, from, to }, i) => (
              <g key={i} data-burn={burn} style={{ opacity: burn ? figureStyle.burn_alpha : 1 }}>
                {burn && !!view.restarts && (
                  <rect
                    className="ice-burn"
                    style={{ fill: color, opacity: figureStyle.burn_area / mapping.layers.length }}
                    x={from}
                    y={0}
                    width={Math.max(1, to - from)}
                    height={height}
                  />
                )}
                {single ? (
                  <circle cx={single.x} cy={single.y} fill={color} r={2.4} />
                ) : (
                  <path
                    d={d}
                    stroke={color}
                    strokeDasharray={burn ? "3 3" : chainDash(slot)}
                    strokeWidth={figureStyle.stroke}
                    fill="none"
                    strokeLinejoin="round"
                  />
                )}
              </g>
            ))}
          </g>
        ))}
      </>
    ),
    [x, y, left, span, height, base, labels, mapping, showBurn],
  )
  return (
    <div
      className="ice-trace-row"
      data-slot-id={overlay ? undefined : slot}
      data-overlay={!!overlay}
      style={{ height, top: row * height }}
    >
      <svg
        {...events}
        width={width}
        height={height}
        role="img"
        aria-label={
          (overlay ? "Overlaid chains" : chainTitle(chain)) +
          ". Use the left and right arrows to inspect plotted samples."
        }
      >
        {marks}
        {active && (
          <circle
            cx={active.x}
            cy={active.y}
            r={3.5}
            fill={active.color}
            stroke="var(--sp-paper)"
            strokeWidth={1.5}
          />
        )}
      </svg>
      {!overlay && (
        <div className="ice-chain" title={chainTitle(chain)} data-compact={compact}>
          <strong>
            <span className="sp-dot" style={{ backgroundColor: color }} />
            {compact ? "C" : "Chain "}
            {slot}
          </strong>
          <span
            className="sp-muted"
            title={chain.workspace.ess_reason || chain.workspace.ess_method + " · " + exact(chain.ess)}
          >
            ESS {essLabel(chain.ess)}
          </span>
          {(view.restarts > 0 || view.gaps > 0 || chain.warnings?.length > 0) && (
            <span className="sp-warning">! Check</span>
          )}
        </div>
      )}
      {!mapping.points.length && (
        <span className="ice-empty-line" style={{ left }}>
          {view.ess_reason || "No values in this state range"}
        </span>
      )}
      {active && <Probe point={active} width={width} />}
    </div>
  )
})

export const ChainLegend = memo(function ChainLegend({ chains, group }: { chains: Chain[]; group?: number }) {
  const overlay = group != null
  const { ref, onScroll } = usePanelScroll(overlay ? "overlay-legend-" + group : "density-legend", true)
  return (
    <div
      ref={ref}
      onScroll={onScroll}
      className={overlay ? "tracer-legend tracer-overlay-legend" : "tracer-legend"}
    >
      {chains.map((c) => (
        <span key={c.slot} data-slot-id={c.slot} title={chainTitle(c)} tabIndex={0}>
          <svg aria-hidden width={20} height={8}>
            <line
              x1={0}
              y1={4}
              x2={20}
              y2={4}
              stroke={chainColor(c.slot)}
              strokeWidth={2.5}
              strokeDasharray={chainDash(c.slot)}
            />
          </svg>
          Chain {c.slot}
        </span>
      ))}
    </div>
  )
})

export const TracePlot = memo(function TracePlot({
  snapshot,
  measure,
  group = 0,
}: {
  snapshot: Snapshot
  measure?: (width: number) => void
  group?: number
}) {
  const { element, width, height, dpr } = useBox()
  const { chains } = snapshot
  const overlay = useTracerUI((s) => s.overlay) && chains.length > 1
  const showBurn = useApp((s) => s.w.options.trace?.["hide-burnin"] !== "true")
  const range = useApp((s) => s.w.tracerRange)
  const [stateMin, stateMax] = range ?? [snapshot.stateMin, snapshot.stateMax]
  const scrollKey = "lanes-" + group
  const [scroll, setScroll] = useState(() => lanePositions.get(scrollKey) ?? 0)
  const y = useMemo(() => chainScale(snapshot, showBurn, overlay), [snapshot, showBurn, overlay])
  // Most labels share the same gutter. Keeping it stable across parameters
  // lets the common state axis and its vertical grid survive a selection.
  const tickChars = Math.max(
    6,
    ...(y?.ticks.map((t) => (snapshot.labels.length ? Math.min(t.label.length, 9) : t.label.length)) ?? []),
  )
  const compact = width < 380
  const left = (overlay ? 0 : compact ? 62 : 84) + tickChars * 7 + 12
  const span = Math.max(1, width - left - 17)
  const x = useMemo(() => {
    const axis = stateAxis(stateMin, stateMax, span)
    // Chains often share integer state labels. Convert each exact BigInt
    // coordinate once, with a fixed cap for non-overlapping grids.
    const positions = new Map<string, number>()
    return {
      ...axis,
      position: (state: string) => {
        const known = positions.get(state)
        if (known != null) return known
        const at = axis.position(state)
        if (positions.size < 4096) positions.set(state, at)
        return at
      },
    }
  }, [stateMin, stateMax, span])
  const brush = useTraceBrush([stateMin, stateMax], left, span)
  const count = overlay ? 1 : chains.length
  // The compact 768px workspace has 261 CSS pixels for four lanes after
  // opening Detail. Divide its measured height exactly, including fractions.
  const rowHeight = Math.max(count <= 4 ? 58 : 78, height / count)
  const first = Math.max(0, Math.min(count - 1, Math.floor(scroll / rowHeight) - 1))
  const last = Math.min(count, Math.ceil((scroll + height) / rowHeight) + 1)
  const budget = drawingBudget(width, dpr)
  function rememberPosition(value: number) {
    if (!overlay) lanePositions.set(scrollKey, value)
    setScroll(value)
  }
  useLayoutEffect(() => {
    const node = element.current
    if (!node || !width || !height) return
    const y = overlay ? 0 : (lanePositions.get(scrollKey) ?? 0)
    if (y) node.scrollTop = y
    setScroll(node.scrollTop)
  }, [!!width, !!height, overlay, scrollKey, element])
  useEffect(() => {
    if (!measure || width <= 0 || height <= 0) return
    // A width-only refresh replaces the pinned Rust job. Starting it
    // between pointerdown and click would disable the button mid-press.
    // Opening Export removes the callback and cancels this timer. A drag
    // off the button instead resumes normal measurement after release.
    const resize = () => {
      if (document.querySelector("[data-export-launcher]:active")) timer = setTimeout(resize, 35)
      else measure(budget)
    }
    let timer = setTimeout(resize, 35)
    return () => clearTimeout(timer)
  }, [width > 0, height > 0, budget, measure])
  return (
    <>
      <div
        className="ice-trace-scroll"
        ref={element}
        data-overlay={overlay}
        {...brush.events}
        onKeyDown={(e) => {
          // Commit the virtual rows in the same key event. A delayed scroll
          // after End then Home can otherwise unmount a newly focused plot.
          const top = jumpPanelEdge(e)
          if (top !== undefined) rememberPosition(top)
        }}
        onScroll={(e) => rememberPosition(e.currentTarget.scrollTop)}
        role="region"
        aria-label={overlay ? "Overlaid chains" : "Traces by chain"}
        tabIndex={rowHeight * count > height + 1 ? 0 : undefined}
      >
        <div style={{ height: rowHeight * count, position: "relative" }}>
          {width > 0 &&
            height > 0 &&
            chains
              .slice(first, last)
              .map((chain, i) => (
                <TraceRow
                  key={chain.slot}
                  {...{ chain, width, left, span, x, y, compact, showBurn }}
                  overlay={overlay ? chains : undefined}
                  labels={snapshot.labels}
                  row={first + i}
                  height={rowHeight}
                />
              ))}
          <div ref={brush.overlay} className="tracer-brush" hidden />
        </div>
      </div>
      {overlay && <ChainLegend chains={chains} group={group} />}
      <svg
        className="ice-axis"
        width={width}
        height={44}
        role="img"
        aria-label={x.caption + " · " + stateMin + " to " + stateMax}
      >
        {xLabels(x.ticks, left, span, width).map((t, i) => (
          <text key={i} x={t.center} y={17} textAnchor="middle">
            <title>{t.exact}</title>
            {t.label}
          </text>
        ))}
        <text
          x={Math.max(width / 2, Math.min(width - x.caption.length * 3.6, left + span / 2))}
          y={40}
          textAnchor="middle"
          fontSize={x.caption.length * 7 > width ? 10.5 : 12}
        >
          {x.caption}
        </text>
      </svg>
    </>
  )
})

function densityMap(snapshot: Snapshot, width: number, height: number, showSummary: boolean) {
  const xBounds = extent(),
    yBounds = extent()
  for (const { workspace } of snapshot.chains)
    for (const [x, y] of workspace.density) {
      xBounds.include(x)
      yBounds.include(y)
    }
  if (!xBounds.domain() || width < 1 || height < 1) return
  yBounds.include(0)
  const { mean, hpd95 } = showSummary ? snapshot.summary : { mean: null, hpd95: null }
  xBounds.include(mean)
  if (hpd95) for (const v of hpd95) xBounds.include(v)
  const y = valueAxis(yBounds.domain()!, Math.max(2, Math.floor((height - 70) / 60)))
  const top = 10,
    bottom = Math.max(top + 10, height - (hpd95 ? 64 : 44))
  const left = 10 + Math.max(...y.ticks.map((t) => t.label.length)) * 7
  const span = Math.max(1, width - left - 12)
  const x = valueAxis(xBounds.domain()!, Math.max(2, Math.floor(span / 48)))
  const px = (v: number) => left + span * x.position(v)
  const py = (v: number) => bottom - (bottom - top) * y.position(v)
  const points: Dot[] = []
  const curves = snapshot.chains.flatMap(({ slot, workspace }) => {
    if (!workspace.density.length) return []
    const color = chainColor(slot)
    const dots = workspace.density.map(([a, b]) => ({
      x: px(a),
      y: py(b),
      color,
      slot,
      coordinate: a,
      value: b,
    }))
    points.push(...dots)
    const d = path(dots)
    return [
      {
        slot,
        color,
        d,
        fill: d + "L" + dots[dots.length - 1].x + "," + bottom + "L" + dots[0].x + "," + bottom + "Z",
        method: workspace.density_method,
      },
    ]
  })
  return { left, span, top, bottom, x, y, px, py, points, curves }
}

const noPoints: Dot[] = []
export const DensityPlot = memo(function DensityPlot({
  snapshot,
  showSummary = true,
}: {
  snapshot: Snapshot
  showSummary?: boolean
}) {
  const highlight = useTracerUI((s) => s.highlight)
  const { element, width, height } = useBox()
  const { unit, summary, chains } = snapshot
  const map = useMemo(
    () => densityMap(snapshot, width, height, showSummary),
    [snapshot, width, height, showSummary],
  )
  const { active, events } = useProbe(map?.points ?? noPoints, chains[0])
  const focus = active?.slot ?? highlight
  const missing = chains.filter((c) => !c.workspace.density.length)
  const reason = missing
    .map((c) => "Chain " + c.slot + " · " + (c.workspace.density_reason || "Density unavailable"))
    .join("\n")
  const plot = useMemo(() => {
    if (!map) return null
    const { left, span, top, bottom, x, y, px, curves } = map
    const { mean, hpd95 } = showSummary ? summary : { mean: null, hpd95: null }
    const markers = hpd95?.map(px)
    return (
      <>
        {y.ticks.map((t, i) => {
          const row = bottom - t.at * (bottom - top)
          return (
            <g key={i}>
              <line x1={left} x2={left + span} y1={row} y2={row} className="ice-grid" />
              <text x={left - 7} y={row + 4} className="ice-tick" textAnchor="end">
                <title>{t.exact}</title>
                {t.label}
              </text>
            </g>
          )
        })}
        {curves.map(({ d, color, fill, slot, method }) => (
          <g key={slot} data-slot-id={slot} data-highlight={focus == null ? undefined : focus === slot}>
            <title>{"Chain " + slot + " · " + method}</title>
            {fill && <path d={fill} fill={color} fillOpacity={figureStyle.density_fill} />}
            <path
              d={d}
              stroke={color}
              strokeDasharray={chainDash(slot)}
              strokeWidth={focus === slot ? 2.4 : figureStyle.stroke}
              fill="none"
              strokeLinejoin="round"
            />
          </g>
        ))}
        {mean != null && (
          <line
            x1={px(mean)}
            x2={px(mean)}
            y1={top}
            y2={bottom}
            className="ice-boundary"
            data-mean={String(mean)}
          >
            <title>Mean · {exact(mean)}</title>
          </line>
        )}
        {markers && (
          <g data-hpd={exact(hpd95)} fill="var(--sp-accent)">
            <title>95% HPD · {exact(hpd95)}</title>
            <line
              x1={markers[0]}
              x2={markers[1]}
              y1={bottom + 8}
              y2={bottom + 8}
              stroke="currentColor"
              strokeWidth={2.5}
              color="var(--sp-accent)"
            />
            {markers.map((v, i) => (
              <circle key={i} cx={v} cy={bottom + 8} r={2.7} />
            ))}
            <text
              className="ice-hpd-label"
              x={Math.max(29, Math.min(width - 29, (markers[0] + markers[1]) / 2))}
              textAnchor="middle"
              y={bottom + 22}
            >
              95% HPD
            </text>
          </g>
        )}
        {xLabels(x.ticks, left, span, width).map((t, i) => (
          <text key={i} x={t.center} y={height - 23} textAnchor="middle" className="ice-tick">
            <title>{t.exact}</title>
            {t.label}
          </text>
        ))}
        <text className="ice-tick" x={width / 2} y={height - 3} textAnchor="middle">
          {unit ? unit + " · Density" : "Parameter value · Density"}
        </text>
      </>
    )
  }, [map, summary, width, height, unit, focus, showSummary])
  return (
    <div className="ice-density-plot" ref={element}>
      {map ? (
        <>
          <svg
            {...events}
            role="img"
            aria-label={
              "Posterior density · " +
              map.curves[0].method +
              ". Use the left and right arrows to inspect plotted values."
            }
            width={width}
            height={height}
          >
            {plot}
            {active && (
              <circle
                cx={active.x}
                cy={active.y}
                r={3.5}
                fill={active.color}
                stroke="var(--sp-paper)"
                strokeWidth={1.5}
              />
            )}
          </svg>
          {active && <Probe point={active} width={width} />}
          {!!missing.length && (
            <span className="ice-density-missing sp-warning" title={reason} tabIndex={0}>
              ! {missing.length} unavailable
            </span>
          )}
        </>
      ) : (
        !!reason && <p className="ice-empty sp-muted">{reason}</p>
      )}
    </div>
  )
})
