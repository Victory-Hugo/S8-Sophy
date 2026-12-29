import {
  memo,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react"
import { chainColor, chainDash, extent, stateAxis, valueAxis, type Tick } from "./traceAxis"
import { chainTitle, exact, essLabel, type Chain, type Snapshot } from "./traceModel"

export function useBox() {
  const element = useRef<HTMLDivElement>(null)
  const [box, setBox] = useState({ width: 0, height: 0, dpr: 1 })
  useLayoutEffect(() => {
    const node = element.current
    if (!node) return
    let frame = 0
    function measure() {
      if (frame) return
      frame = requestAnimationFrame(() => {
        frame = 0
        const width = node!.clientWidth,
          height = node!.clientHeight,
          dpr = window.devicePixelRatio || 1
        if (width && height)
          setBox((v) =>
            v.width === width && v.height === height && v.dpr === dpr ? v : { width, height, dpr },
          )
      })
    }
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    window.addEventListener("resize", measure)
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
      cancelAnimationFrame(frame)
      stopRatioCheck()
      observer.disconnect()
      resolution?.removeEventListener("change", watchDisplay)
      window.removeEventListener("resize", measure)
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
  text: string
  color: string
  slot?: number
}

// Never interpolate over a missing interval. Show coordinates of actual
// points retained by the engine for the current display resolution.
function useProbe(points: Dot[]) {
  const [cursor, setCursor] = useState<number>()
  const active = cursor == null ? undefined : points[cursor]
  useEffect(() => setCursor(undefined), [points])
  function onPointerMove(e: PointerEvent<SVGSVGElement>) {
    const rect = e.currentTarget.getBoundingClientRect()
    const x = e.clientX - rect.left,
      y = e.clientY - rect.top
    let best = Infinity,
      index: number | undefined
    for (let i = 0; i < points.length; i++) {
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
    setCursor(index)
  }
  function onKeyDown(e: KeyboardEvent<SVGSVGElement>) {
    if (!points.length) return
    const next =
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? points.length - 1
          : e.key === "ArrowLeft"
            ? (cursor ?? points.length) - 1
            : e.key === "ArrowRight"
              ? (cursor ?? -1) + 1
              : undefined
    if (next === undefined) return
    e.preventDefault()
    setCursor(Math.min(points.length - 1, Math.max(0, next)))
  }
  const clear = () => setCursor(undefined)
  return {
    active,
    events: {
      onPointerMove,
      onPointerLeave: clear,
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
      {point.text}
    </output>
  )
}

function path(points: Dot[]) {
  return points.map(({ x, y }, i) => (i ? "L" : "M") + x.toFixed(2) + "," + y.toFixed(2)).join("")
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

function chainScale(snapshot: Snapshot) {
  const bounds = extent()
  for (const { workspace } of snapshot.chains) {
    for (const group of [workspace.burnin_segments, workspace.segments]) {
      for (const segment of group) for (const [, value] of segment) bounds.include(value)
    }
  }
  const range = bounds.domain()
  if (!range) return
  const y = valueAxis(range, 2)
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

const TraceRow = memo(function TraceRow({
  chain,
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
  const id = useId().replace(/[^a-z0-9]/gi, "")
  const base = height - 9
  const mapping = useMemo(() => {
    const px = (s: string) => left + x.position(s) * span
    const py = (v: number) => base - (y?.position(v) ?? 0.5) * (height - 18)
    const segments: { d: string; burn: boolean; from: number; to: number; single?: Dot }[] = []
    const points: Dot[] = []
    for (const burn of [true, false]) {
      for (const data of burn ? view.burnin_segments : view.segments) {
        if (!data.length) continue
        const dots = data.map(([state, value]) => ({
          x: px(state),
          y: py(value),
          color,
          text: (burn ? "Burn-in · " : "") + "State " + state + " · " + (labels[value] ?? String(value)),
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
    return { segments, points, px }
  }, [left, x, span, base, y, height, color, view, labels])
  const { active, events } = useProbe(mapping.points)
  const boundary =
    chain.removed > 0 && view.first_retained_state !== null
      ? mapping.px(view.first_retained_state)
      : undefined
  const start = mapping.px(view.raw_first_state)
  const end = boundary ?? mapping.px(view.raw_last_state)
  const marks = useMemo(
    () => (
      <>
        <defs>
          <linearGradient id={id} x1="0" x2="0" y1="0" y2="1">
            <stop offset="0%" stopColor={color} stopOpacity=".14" />
            <stop offset="100%" stopColor={color} stopOpacity=".01" />
          </linearGradient>
        </defs>
        {chain.removed > 0 && !view.restarts && (
          <rect className="ice-burn" x={start} width={Math.max(0, end - start)} y={0} height={height} />
        )}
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
        {y?.ticks.map((t) => (
          <g key={t.exact} transform={"translate(0 " + (base - t.at * (height - 18)) + ")"}>
            <line className="ice-grid" x1={left} x2={left + span} y1={0} y2={0} />
            <text className="ice-tick" x={left - 7} y={4} textAnchor="end">
              <title>{t.exact}</title>
              {labels.length && t.label.length > 9 ? t.label.slice(0, 8) + "…" : t.label}
            </text>
          </g>
        ))}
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
        {mapping.segments.map(({ d, burn, single, from, to }, i) => (
          <g key={i} data-burn={burn}>
            {burn && !!view.restarts && (
              <rect className="ice-burn" x={from} y={0} width={Math.max(1, to - from)} height={height} />
            )}
            {single ? (
              <circle cx={single.x} cy={single.y} fill={color} r={2.4} />
            ) : (
              <>
                <path
                  d={d + "L" + to + "," + base + "L" + from + "," + base + "Z"}
                  fill={"url(#" + id + ")"}
                />
                <path
                  d={d}
                  stroke={color}
                  strokeDasharray={chainDash(slot)}
                  strokeWidth={1.18}
                  fill="none"
                  strokeLinejoin="round"
                />
              </>
            )}
          </g>
        ))}
      </>
    ),
    [
      id,
      color,
      chain.removed,
      view,
      x,
      y,
      left,
      span,
      height,
      base,
      labels,
      boundary,
      mapping,
      start,
      end,
      slot,
    ],
  )
  return (
    <div className="ice-trace-row" data-slot-id={slot} style={{ height, top: row * height }}>
      <svg
        {...events}
        width={width}
        height={height}
        role="img"
        aria-label={chainTitle(chain) + ". Use the left and right arrows to inspect plotted samples."}
      >
        {marks}
        {active && (
          <circle
            cx={active.x}
            cy={active.y}
            r={3.5}
            fill={color}
            stroke="var(--sp-paper)"
            strokeWidth={1.5}
          />
        )}
      </svg>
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
      {!view.segments.length && (
        <span className="ice-empty-line" style={{ left }}>
          {view.ess_reason || "No retained values"}
        </span>
      )}
      {active && <Probe point={active} width={width} />}
    </div>
  )
})

export function TracePlot({ snapshot, measure }: { snapshot: Snapshot; measure?: (w: number) => void }) {
  const { element, width, height, dpr } = useBox()
  const [scroll, setScroll] = useState(0)
  const { chains, stateMin, stateMax } = snapshot
  const y = useMemo(() => chainScale(snapshot), [snapshot])
  const tickChars = Math.max(
    1,
    ...(y?.ticks.map((t) => (snapshot.labels.length ? Math.min(t.label.length, 9) : t.label.length)) ?? []),
  )
  const compact = width < 380
  const left = (compact ? 62 : 84) + tickChars * 7 + 12
  const span = Math.max(1, width - left - 17)
  const x = useMemo(() => stateAxis(stateMin, stateMax, span), [stateMin, stateMax, span])
  // Four lanes fit even with the details open at the compact desktop height.
  const rowHeight = Math.max(chains.length <= 4 ? 66 : 84, height / chains.length)
  const first = Math.max(0, Math.min(chains.length - 1, Math.floor(scroll / rowHeight) - 1))
  const last = Math.min(chains.length, Math.ceil((scroll + height) / rowHeight) + 1)
  const budget = Math.max(4, Math.min(2048, Math.round(span * dpr)))
  useEffect(() => {
    if (!measure || width <= 0 || height <= 0) return
    const timer = setTimeout(() => measure(budget), 210)
    return () => clearTimeout(timer)
  }, [width > 0, height > 0, budget, measure])
  return (
    <>
      <div
        className="ice-trace-scroll"
        ref={element}
        onScroll={(e) => setScroll(e.currentTarget.scrollTop)}
        role="region"
        aria-label="Traces by chain"
        tabIndex={rowHeight * chains.length > height + 1 ? 0 : undefined}
      >
        <div style={{ height: rowHeight * chains.length, position: "relative" }}>
          {width > 0 &&
            height > 0 &&
            chains
              .slice(first, last)
              .map((chain, i) => (
                <TraceRow
                  key={chain.slot}
                  {...{ chain, width, left, span, x, y, compact }}
                  labels={snapshot.labels}
                  row={first + i}
                  height={rowHeight}
                />
              ))}
        </div>
      </div>
      <svg
        className="ice-axis"
        width={width}
        height={44}
        role="img"
        aria-label={x.caption + " · " + stateMin + " to " + stateMax}
      >
        {xLabels(x.ticks, left, span, width).map((t) => (
          <text key={t.exact} x={t.center} y={17} textAnchor="middle">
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
}

function densityMap(snapshot: Snapshot, width: number, height: number) {
  const xBounds = extent(),
    yBounds = extent()
  for (const { workspace } of snapshot.chains)
    for (const [x, y] of workspace.density) {
      xBounds.include(x)
      yBounds.include(y)
    }
  if (!xBounds.domain() || width < 1 || height < 1) return
  yBounds.include(0)
  const { mean, hpd95 } = snapshot.summary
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
      text: "Chain " + slot + " · " + a + " · Density " + b,
    }))
    points.push(...dots)
    return [
      {
        slot,
        color,
        d: path(dots),
        from: dots[0].x,
        to: dots[dots.length - 1].x,
        method: workspace.density_method,
      },
    ]
  })
  return { left, span, top, bottom, x, y, px, py, points, curves }
}

const noPoints: Dot[] = []
export function DensityPlot({ snapshot, highlight }: { snapshot: Snapshot; highlight?: number }) {
  const { element, width, height } = useBox()
  const { unit, summary, chains } = snapshot
  const map = useMemo(() => densityMap(snapshot, width, height), [snapshot, width, height])
  const { active, events } = useProbe(map?.points ?? noPoints)
  const focus = active?.slot ?? highlight
  const missing = chains.filter((c) => !c.workspace.density.length)
  const reason = missing
    .map((c) => "Chain " + c.slot + " · " + (c.workspace.density_reason || "Density unavailable"))
    .join("\n")
  const plot = useMemo(() => {
    if (!map) return null
    const { left, span, top, bottom, x, y, px, curves } = map
    const { mean, hpd95 } = summary
    const markers = hpd95?.map(px)
    return (
      <>
        {y.ticks.map((t) => {
          const row = bottom - t.at * (bottom - top)
          return (
            <g key={t.exact}>
              <line x1={left} x2={left + span} y1={row} y2={row} className="ice-grid" />
              <text x={left - 7} y={row + 4} className="ice-tick" textAnchor="end">
                <title>{t.exact}</title>
                {t.label}
              </text>
            </g>
          )
        })}
        {curves.map(({ d, color, from, to, slot, method }) => (
          <g key={slot} data-slot-id={slot} data-highlight={focus == null ? undefined : focus === slot}>
            <title>{"Chain " + slot + " · " + method}</title>
            <path
              d={d + "L" + to + "," + bottom + "L" + from + "," + bottom + "Z"}
              fill={color}
              fillOpacity={curves.length > 6 ? 0.025 : 0.082}
            />
            <path
              d={d}
              stroke={color}
              strokeDasharray={chainDash(slot)}
              strokeWidth={focus === slot ? 2.4 : 1.95}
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
        {xLabels(x.ticks, left, span, width).map((t) => (
          <text key={t.exact} x={t.center} y={height - 23} textAnchor="middle" className="ice-tick">
            <title>{t.exact}</title>
            {t.label}
          </text>
        ))}
        <text className="ice-tick" x={width / 2} y={height - 3} textAnchor="middle">
          {unit ? unit + " · Density" : "Parameter value · Density"}
        </text>
      </>
    )
  }, [map, summary, width, height, unit, focus])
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
}
