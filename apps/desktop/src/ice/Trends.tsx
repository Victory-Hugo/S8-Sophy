import { memo, useId, useMemo, useState } from "react"
import { ChevronDown } from "lucide-react"
import { isRow, rows, type Row } from "@/lib/engine"
import { chainColor, extent, stateAxis, valueAxis } from "./traceAxis"
import { exact, parameterName, pretty } from "./traceModel"
import { useBox } from "./TracePlots"

export function Pick({
  label,
  id,
  items,
  value,
  choose,
}: {
  label: string
  id?: string
  items: [string, string][]
  value: string
  choose: (s: string) => void
}) {
  return (
    <label className="sp-pick">
      <span className="truncate">{items.find(([v]) => v === value)?.[1] ?? label}</span>
      <ChevronDown className="sp-icon sp-caret" aria-hidden />
      <select id={id} aria-label={label} value={value} onChange={(e) => choose(e.target.value)}>
        {items.map(([v, t]) => (
          <option value={v} key={v}>
            {t}
          </option>
        ))}
      </select>
    </label>
  )
}

function finite(value: unknown) {
  return typeof value === "number" && Number.isFinite(value) ? value : null
}
type Point = { state: string; value: number | null }
const Curve = memo(function Curve({
  points,
  title,
  guide,
  tint,
  reason,
}: {
  points: Point[]
  title: string
  guide: number
  tint: string
  reason: string
}) {
  const { element, width, height } = useBox()
  const id = "history" + useId().replace(/[^a-z0-9]/gi, "")
  const [hover, setHover] = useState<number>()
  const geometry = useMemo(() => {
    if (!points.length || width < 92 || height < 80) return
    const range = extent()
    for (const p of points) range.include(p.value)
    if (!range.domain()) return
    range.include(guide)
    if (guide === 200) range.include(0)
    const y = valueAxis(range.domain()!, Math.min(5, Math.max(2, Math.floor(height / 52))))
    const left = Math.max(30, ...y.ticks.map((t) => t.label.length * 7.5 + 14))
    const w = Math.max(1, width - left - 16),
      h = height - 55
    const x = stateAxis(points[0].state, points[points.length - 1].state, w)
    const X = (s: string) => left + x.position(s) * w
    const Y = (v: number) => 10 + (1 - y.position(v)) * h
    const dots = points.map((p) => ({ x: X(p.state), y: p.value == null ? null : Y(p.value) }))
    const paths: string[] = []
    let line: string[] = []
    const areas: string[] = []
    let first = 0,
      end = 0
    function flush() {
      if (!line.length) return
      paths.push(line.join(" "))
      areas.push(line.join(" ") + " L" + end + "," + (h + 10) + " L" + first + "," + (h + 10) + "Z")
      line = []
    }
    for (const p of dots) {
      if (p.y == null) {
        flush()
        continue
      }
      if (!line.length) first = p.x
      end = p.x
      line.push((line.length ? "L" : "M") + p.x + "," + p.y)
    }
    flush()
    return { x, y, left, w, h, Y, paths, areas, dots }
  }, [points, width, height, guide])
  const i = hover !== undefined && hover < points.length ? hover : points.length - 1
  const dot = geometry?.dots[i]
  const point = points[i]
  const label = point
    ? "State " + point.state + " · " + (point.value == null ? "Unavailable" : String(point.value))
    : reason
  return (
    <div ref={element} className="sp-plot live-plot">
      {geometry ? (
        <>
          <svg
            width={width}
            height={height}
            role="img"
            tabIndex={0}
            aria-label={title + ". " + label}
            onKeyDown={(ev) => {
              if (!["ArrowLeft", "ArrowRight", "Home", "End", "Escape"].includes(ev.key)) return
              ev.preventDefault()
              setHover(
                ev.key === "Escape"
                  ? undefined
                  : ev.key === "Home"
                    ? 0
                    : ev.key === "End"
                      ? points.length - 1
                      : Math.max(0, Math.min(points.length - 1, i + (ev.key === "ArrowLeft" ? -1 : 1))),
              )
            }}
            onBlur={() => setHover(undefined)}
            onPointerLeave={() => setHover(undefined)}
            onPointerMove={(ev) => {
              const pos = ev.clientX - ev.currentTarget.getBoundingClientRect().left
              let best = 0
              geometry.dots.forEach((v, j) => {
                if (Math.abs(pos - v.x) < Math.abs(pos - geometry.dots[best].x)) best = j
              })
              setHover(best)
            }}
          >
            <title>{title + ". " + label}</title>
            <defs>
              <linearGradient id={id} x2="0%" y2="100%">
                <stop stopColor={tint} stopOpacity=".21" />
                <stop offset="1" stopColor={tint} stopOpacity="0" />
              </linearGradient>
            </defs>
            <g fill="var(--sp-muted)" fontSize="11.5">
              {geometry.y.ticks.map((t) => {
                const y = 10 + (1 - t.at) * geometry.h
                return (
                  <g key={t.exact}>
                    <path
                      d={"M" + geometry.left + " " + y + "h" + geometry.w}
                      stroke="var(--sp-line)"
                      strokeDasharray="3 5"
                    />
                    <text textAnchor="end" x={geometry.left - 8} y={y + 4}>
                      {t.label}
                    </text>
                  </g>
                )
              })}
              {geometry.x.ticks.map((t, idx) => {
                const pos = geometry.left + t.at * geometry.w
                const anchor =
                  pos + t.label.length * 3.8 > width - 2
                    ? "end"
                    : pos < t.label.length * 3.8
                      ? "start"
                      : "middle"
                return (
                  <text x={pos} y={height - 24} key={idx} textAnchor={anchor}>
                    {t.label}
                  </text>
                )
              })}
              <text x={width / 2} textAnchor="middle" y={height - 5}>
                {geometry.x.caption}
              </text>
            </g>
            <path
              d={"M" + geometry.left + " " + geometry.Y(guide) + "h" + geometry.w}
              stroke="var(--sp-chain-4)"
              strokeDasharray="6 4"
              fill="none"
            />
            {guide === 200 && <path d={geometry.areas.join(" ")} fill={"url(#" + id + ")"} />}
            <path
              d={geometry.paths.join(" ")}
              stroke={tint}
              strokeWidth={2.3}
              fill="none"
              strokeLinejoin="round"
              strokeLinecap="round"
            />
            {geometry.dots.map((p, k) =>
              p.y == null || geometry.dots[k - 1]?.y != null || geometry.dots[k + 1]?.y != null ? null : (
                <circle key={k} cx={p.x} cy={p.y} r={2.5} fill={tint} />
              ),
            )}
            {dot?.y != null && (
              <>
                <circle cx={dot.x} cy={dot.y} r="9" fill={tint} opacity=".14" />
                <circle cx={dot.x} cy={dot.y} r="4.5" stroke="var(--sp-paper)" strokeWidth="2" fill={tint} />
              </>
            )}
          </svg>
          {hover !== undefined && <output className="live-hint">{label}</output>}
        </>
      ) : (
        <div className="sp-status sp-muted">{reason}</div>
      )}
    </div>
  )
})

export const Trend = memo(function Trend({
  parameter,
  rhat = false,
  slots,
}: {
  parameter?: Row
  rhat?: boolean
  slots: number[]
}) {
  const [choice, select] = useState("")
  const title = rhat ? "Split R-hat" : "Effective sample size"
  const diag = isRow(parameter?.diagnostics) ? parameter.diagnostics : {}
  const history = useMemo(() => rows(parameter?.history), [parameter])
  const chains = rows(parameter?.chains)
  const options: [string, string][] = [
    ...(chains.length > 1
      ? ([
          ["ess_bulk", "Bulk ESS"],
          ["ess_tail", "Tail ESS"],
        ] as [string, string][])
      : []),
    ...chains.map(
      (c) => [String(c.chain), "Chain " + (slots[Number(c.chain) - 1] ?? c.chain)] as [string, string],
    ),
  ]
  const metric = rhat ? "rhat" : (options.find(([v]) => v === choice)?.[0] ?? options[0]?.[0] ?? "")
  const chain = chains.findIndex((c) => String(c.chain) === metric)
  const summary = chains[chain]?.summary
  const last = finite(chain >= 0 && isRow(summary) ? summary.ess : diag[metric])
  const points = useMemo(
    () =>
      history.flatMap((p) => {
        const state = String(p.state)
        if (!/^-?\d+$/.test(state)) return []
        const value =
          chain >= 0 && Array.isArray(p.ess)
            ? p.ess[chain]
            : isRow(p.diagnostics)
              ? p.diagnostics[metric]
              : null
        return [{ state, value: finite(value) }]
      }),
    [history, metric, chain],
  )
  const tint = rhat
    ? chainColor(2)
    : chain >= 0
      ? chainColor(slots[Number(chains[chain]?.chain) - 1] ?? Number(chains[chain]?.chain))
      : chainColor(1)
  const reason = !parameter
    ? "No parameter data in this frame"
    : !chains.length
      ? "Waiting for retained samples"
      : chain < 0 && diag.reason
        ? String(diag.reason)
        : !history.length
          ? "Waiting for a complete diagnostic interval"
          : "Not enough variation or samples"
  const scope = points.length ? "States " + points[0].state + " – " + points[points.length - 1].state : ""
  return (
    <article className="sp-card sp-history" data-metric={metric}>
      <div className="sp-row sp-between">
        <h2>{title}</h2>
        {!rhat && options.length > 0 ? (
          <Pick label="ESS metric" items={options} value={metric} choose={select} />
        ) : (
          <span className="sp-hint truncate" title={String(parameter?.column ?? "")}>
            {parameterName(String(parameter?.column ?? ""))}
          </span>
        )}
      </div>
      <div className="sp-row live-value">
        <strong className="sp-large" data-value={exact(last)} title={last == null ? reason : exact(last)}>
          {pretty(last)}
        </strong>
        <span className="sp-hint">
          <i />
          Guide {rhat ? "1.010" : "200"}
        </span>
      </div>
      <Curve points={points} title={title} guide={rhat ? 1.01 : 200} tint={tint} reason={reason} />
      {scope && (
        <div className="sp-hint truncate" title={scope}>
          {scope}
        </div>
      )}
    </article>
  )
})
