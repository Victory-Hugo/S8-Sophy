import { figureStyle, palette } from "@/lib/palette"
import { useMemo } from "react"
import type { Source } from "@/lib/workspace"
import { chainColor, extent, valueAxis } from "./traceAxis"
import { TraceName } from "./TraceGrid"
import { usePanelScroll, useTracerUI, setTracerUI } from "./TraceLayout"
import type { Estimates, TraceIndex } from "./traceIndex"
import { exact, interval, pretty, type Snapshot } from "./traceModel"
import { visibleWindow } from "./traceSelection"

type Entry = { name: string; slot?: number; combined: boolean; values?: Estimates; samples?: number }

function comparison(
  names: string[],
  index: Map<string, TraceIndex>,
  logs: Source[],
  together: boolean,
  details: boolean,
  snapshot?: Snapshot,
) {
  const slots = logs.flatMap((s, i) => (s.enabled ? [s.slot ?? i + 1] : []))
  const pooled = together || slots.length <= 1
  const chains = slots.length > 1 && (!together || details)
  const count = Number(pooled) + (chains ? slots.length : 0)
  const length = count * names.length
  return {
    length,
    get(i: number): Entry {
      const name = names[Math.floor(i / count)]
      const row = index.get(name)
      const chain = (i % count) - Number(pooled)
      if (chain < 0) return { name, combined: chains, values: row, samples: row?.count }
      // The single-column snapshot is already exact and can arrive before
      // the full ESS index for the remaining parameters.
      const value = snapshot?.chains[chain] ?? row?.chains?.[chain]
      return { name, slot: slots[chain], combined: false, values: value, samples: value?.retained }
    },
  }
}
const stride = 31
function Axis({ axis }: { axis: ReturnType<typeof valueAxis> }) {
  return (
    <div className="tracer-interval-axis">
      {axis.ticks.map((tick) => (
        <span key={tick.exact} title={tick.exact} style={{ left: 100 * tick.at + "%" }}>
          {tick.label}
        </span>
      ))}
    </div>
  )
}
function Interval({
  value,
  axis,
  ess,
  color,
}: {
  value?: Estimates
  axis: ReturnType<typeof valueAxis>
  ess: boolean
  color: string
}) {
  const center = ess ? value?.ess : value?.mean
  const range = ess ? (center != null ? [0, center] : null) : value?.hpd95
  if (center == null && !range) return <span>—</span>
  const at = (x: number) => 100 * axis.position(x) + "%"
  return (
    <svg
      width="100%"
      height="22"
      role="img"
      aria-label={ess ? "ESS " + exact(center) : "95% HPD " + exact(range) + " · Mean " + exact(center)}
    >
      {range && (
        <line
          x1={at(range[0])}
          x2={at(range[1])}
          y1={11}
          y2={11}
          stroke={color}
          strokeWidth={ess ? 7 : 3}
          opacity={ess ? 0.35 : 1}
        />
      )}
      {center != null && (
        <circle
          cx={at(center)}
          cy={11}
          r={4}
          fill={figureStyle.marker_fill}
          strokeWidth={1.4}
          stroke={color}
        />
      )}
    </svg>
  )
}

export function TraceCompare({
  names,
  index,
  logs,
  together,
  detail,
  snapshot,
}: {
  names: string[]
  index: Map<string, TraceIndex>
  logs: Source[]
  together: boolean
  detail: boolean
  snapshot?: Snapshot
}) {
  const ess = useTracerUI((s) => s.compareEss)
  const table = useMemo(
    () => comparison(names, index, logs, together, detail, snapshot),
    [names, index, logs, together, detail, snapshot],
  )
  const series = useMemo(() => {
    const colors = palette(names.length)
    return new Map(names.map((n, i) => [n, colors[i]]))
  }, [names])
  const single = names.length === 1
  const separate = !single && table.length <= 10
  const inline = !single && !separate
  const axis = useMemo(() => {
    if (single) return
    const range = extent()
    if (ess) range.include(0)
    for (let i = 0; i < table.length; i++) {
      const value = table.get(i).values
      if (ess) range.include(value?.ess)
      else {
        range.include(value?.mean)
        range.include(value?.hpd95?.[0])
        range.include(value?.hpd95?.[1])
      }
    }
    const domain = range.domain()
    return domain ? valueAxis(domain, separate ? 5 : 2) : undefined
  }, [table, ess, separate, single])
  const { ref, onScroll, top, height } = usePanelScroll(
    single ? "independent" : "comparison",
    true,
    table.length > 100,
  )
  const [first, last] = visibleWindow(table.length, top, height, stride)
  const visible = Array.from({ length: last - first }, (_, i) => table.get(first + i))
  return (
    <article className="sp-card tracer-compare" data-separate={separate}>
      <div className="sp-row sp-between sp-chart-head">
        <h2>{single ? "Chain estimates" : "Compare estimates"}</h2>
        {!single && (
          <select
            className="sp-field"
            aria-label="Comparison plot"
            value={ess ? "ess" : "hpd"}
            onChange={(e) => setTracerUI({ compareEss: e.target.value === "ess" })}
          >
            <option value="hpd">Mean &amp; 95% HPD</option>
            <option value="ess">Effective sample size</option>
          </select>
        )}
      </div>
      <div
        className="sp-scroller"
        ref={ref}
        onScroll={onScroll}
        tabIndex={0}
        role="region"
        aria-label="Estimate comparison"
      >
        <table className="sp-table" id="estimateComparison" aria-rowcount={table.length + 1}>
          <thead>
            <tr>
              <th scope="col">{single ? "Chain" : "Statistic"}</th>
              {inline && (
                <th scope="col" className="tracer-forest">
                  {axis ? <Axis axis={axis} /> : "Unavailable"}
                </th>
              )}
              {["Mean", "Median", "SD", "MCSE", "95% HPD", "ESS", ...(detail ? ["Samples"] : [])].map((f) => (
                <th scope="col" key={f}>
                  {f}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {first > 0 && (
              <tr aria-hidden="true">
                <td style={{ height: first * stride }} colSpan={7 + Number(inline) + Number(detail)} />
              </tr>
            )}
            {visible.map(({ name, slot, combined, values: v, samples }, i) => (
              <tr
                key={first + i}
                aria-rowindex={first + i + 2}
                data-column={name}
                data-chain={slot}
                style={{ height: stride }}
              >
                <td>
                  {single && slot != null ? (
                    <span>
                      <span className="sp-dot" style={{ backgroundColor: chainColor(slot) }} />
                      Chain {slot}
                    </span>
                  ) : (
                    <div className="sp-row">
                      <TraceName name={name} />
                      {slot != null ? <span>· C{slot}</span> : combined ? <span>· Combined</span> : null}
                    </div>
                  )}
                </td>
                {inline && (
                  <td className="tracer-forest">
                    {axis && (
                      <Interval
                        axis={axis}
                        value={v}
                        ess={ess}
                        color={slot ? chainColor(slot) : series.get(name)!}
                      />
                    )}
                  </td>
                )}
                {(["mean", "median", "sd", "mcse", "hpd95", "ess"] as const).map((field) => {
                  const value = v?.[field]
                  return (
                    <td key={field} data-field={field} data-value={exact(value)} title={exact(value)}>
                      {Array.isArray(value) ? interval(value) : pretty(value)}
                    </td>
                  )
                })}
                {detail && <td>{pretty(samples)}</td>}
              </tr>
            ))}
            {last < table.length && (
              <tr aria-hidden="true">
                <td
                  style={{ height: (table.length - last) * stride }}
                  colSpan={7 + Number(inline) + Number(detail)}
                />
              </tr>
            )}
          </tbody>
        </table>
      </div>
      {separate && axis && (
        <div
          className="tracer-forest-chart"
          role="group"
          aria-label={ess ? "ESS comparison" : "Mean and 95% HPD comparison"}
        >
          {visible.map(({ name, slot, combined, values }, i) => (
            <div className="tracer-forest-line" key={i}>
              <div className="sp-row">
                <TraceName name={name} />
                {slot != null ? <span>· C{slot}</span> : combined ? <span>· Combined</span> : null}
              </div>
              <div className="tracer-forest-values">
                {axis.ticks.map((tick) => (
                  <i key={tick.exact} style={{ left: 100 * tick.at + "%" }} />
                ))}
                <Interval
                  value={values}
                  axis={axis}
                  ess={ess}
                  color={slot ? chainColor(slot) : series.get(name)!}
                />
              </div>
              <span>{pretty(ess ? values?.ess : values?.mean)}</span>
            </div>
          ))}
          <div className="tracer-forest-line tracer-forest-scale">
            <span>{ess ? "ESS" : "Mean · 95% HPD"}</span>
            <Axis axis={axis} />
          </div>
        </div>
      )}
      <p className="sp-hint">
        {ess ? "ESS on a shared scale" : "Mean and 95% HPD in original parameter units"} ·{" "}
        {pretty(table.length)} estimates
      </p>
    </article>
  )
}
