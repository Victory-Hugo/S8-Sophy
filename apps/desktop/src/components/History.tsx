import type { Paint } from "@/lib/palette"
import { setOption, useApp, useToolView } from "@/lib/store"
import type { BandPoint, HistoryAxis } from "@/lib/series"
import { useMemo } from "react"
import { Chart, type Series } from "./Chart"
import { DataTable, Metrics, Warnings } from "./Table"
import { isRow, rows, type Row } from "@/lib/engine"

function label(row: Row) {
  return row.chain + " · " + row.model
}
function tracerGrid(h: Row) {
  return h.model === "skygrid" && h.compat === "tracer"
}
// Never bridge a missing posterior interval or fill from the baseline.
export function intervalSegments(points: Row[]) {
  const segments: BandPoint[][] = []
  let segment: BandPoint[] | undefined
  for (const { time, lower, upper } of points) {
    if (typeof time !== "number" || typeof lower !== "number" || typeof upper !== "number") {
      segment = undefined
      continue
    }
    if (!segment) segments.push((segment = []))
    segment.push([time, lower, upper])
  }
  return segments
}
function curves(data: Row[], center: string, intervals: boolean, solid: boolean) {
  const series: Series[] = []
  const preview = rows(data[0]?.preview)
  const chainContrast = new Set(data.map((h) => h.chain)).size > 1
  for (const [i, h] of data.entries()) {
    const paint = preview[i]?.paint as Paint | undefined
    const points = rows(h.points)
    // Time-density bins carry their ordinate in mean. Match Rust's choice
    // of the plotted field for rows without a median.
    const curve = (field: string) =>
      points.map((point) => [point.time, point[field] ?? (field === "median" ? point.mean : null)])
    const unit = String(h.unit)
    const show = intervals && points.some((p) => p.lower != null && p.upper != null)
    series.push({
      name: label(h),
      paint,
      data: show
        ? points.map((p) => [p.time, p[center] ?? (center === "median" ? p.mean : null), p.lower, p.upper])
        : curve(center),
      center: center === "mean" || h.model === "time-density" ? "Mean" : "Median",
      // The engine bounds preview metadata to 64 layers, with the same
      // scale for every series of a unit. Keep later histories on that scale.
      history: (preview[i]?.axis ?? preview[data.findIndex((row) => row.unit === h.unit)]?.axis) as
        HistoryAxis | undefined,
      guides: preview[i]?.root_lines as [number, string][] | undefined,
      band: show && solid ? intervalSegments(points) : undefined,
      showInterval: show,
      hpd: tracerGrid(h),
      colorGroup: i,
      chainContrast,
      traceIndex: i,
      unit,
    })
    if (show && !solid) {
      for (const field of ["lower", "upper"])
        if (points.some((p) => p[field] != null))
          series.push({
            name: label(h),
            unit,
            data: curve(field),
            colorGroup: i,
            paint: paint ? { ...paint, dash: "5 3", alpha: 0.52 } : undefined,
            dashed: true,
          })
    }
  }
  return series
}
interface Props {
  data: Row[]
  id: string
  dark: boolean
  reset: number
}
export function History({ data, id, dark, reset }: Props) {
  const [table, setTable] = useToolView("History.table", -1)
  const options = useApp((s) => s.w.options.demography)
  const center = options?.center || "median"
  const intervals = options?.["hide-interval"] !== "true"
  const solid = options?.["solid-interval"] === "true"
  const selected = data[table]
  const first = data[0]
  const calendar = isRow(first?.grid) && first.grid.calendar
  const series = useMemo(() => curves(data, center, intervals, solid), [data, center, intervals, solid])
  const units = [...new Set(series.map((s) => s.unit))]
  const population = series.find((s) => s.unit === "population")?.history
  const showSummary = data.some((row) => row.model !== "time-density")
  const skygrid = first.model === "skygrid" && data.every((row) => row.model === "skygrid")
  const hpd = data.every(tracerGrid)
  const axis = calendar ? "Calendar time" : "Time before present"
  return (
    <>
      <Metrics record={first} labels={units.length === 1 && !skygrid ? { unit: "Unit" } : {}}>
        {skygrid && data.length === 1 && (
          <span
            title={
              hpd
                ? "Summarised on the log scale at the SkyGrid knots"
                : "Summarised on the population scale at equal time intervals"
            }
          >
            <b>SkyGrid</b> · {rows(first.points).length} {first.compat === "tracer" ? "grid points" : "bins"}
          </span>
        )}
        {showSummary && (
          <label className="row">
            Show
            <select
              className="view"
              aria-label="Show summary"
              value={center}
              onChange={(e) => setOption("center", e.target.value)}
            >
              <option value="median">Median</option>
              <option value="mean">Mean</option>
            </select>
          </label>
        )}
        {population && (
          <label className="row">
            Y axis
            <select
              className="view"
              aria-label="Population scale"
              value={population.log ? "log" : "linear"}
              onChange={(e) => setOption("population-scale", e.target.value)}
            >
              <option value="log" disabled={!population.positive}>
                Log₁₀
              </option>
              <option value="linear">Linear</option>
            </select>
          </label>
        )}
        {population && !population.positive && <span>Log scale requires positive values.</span>}
        {showSummary && (
          <>
            <label className="row">
              <input
                type="checkbox"
                checked={intervals}
                onChange={(e) => setOption("hide-interval", e.target.checked ? "" : "true")}
              />
              {hpd ? "95% HPD" : "95% interval"}
            </label>
            <label className="row">
              <input
                type="checkbox"
                checked={solid}
                disabled={!intervals}
                onChange={(e) => setOption("solid-interval", e.target.checked ? "true" : "")}
              />
              Solid interval
            </label>
          </>
        )}
        <div className="spacer" />
        <select
          className="view"
          aria-label="History table"
          value={selected ? table : -1}
          onChange={(e) => setTable(+e.target.value)}
        >
          <option value={-1}>Model details</option>
          {data.map((row, i) => (
            <option value={i} key={i}>
              {label(row)} · grid
            </option>
          ))}
        </select>
      </Metrics>
      {units.length > 2 ? (
        <div className="small-multiples">
          {units.map((unit) => (
            <Chart
              key={unit}
              series={series.filter((s) => s.unit === unit)}
              dark={dark}
              reset={reset}
              dataId={id + unit}
              xLabel={axis}
            />
          ))}
        </div>
      ) : (
        <Chart series={series} dark={dark} reset={reset} dataId={id} xLabel={axis} />
      )}
      <div className="summary">
        {selected ? (
          <DataTable
            key="grid"
            name="Grid"
            data={rows(selected.points)}
            labels={{
              time: "Time",
              height: "Height",
              count: "Samples",
              mean: "Mean",
              median: "Median",
              lower: "Lower",
              upper: "Upper",
            }}
          />
        ) : (
          <DataTable
            key="model"
            name="History"
            data={data}
            labels={{
              chain: "Chain",
              model: "Model",
              unit: "Unit",
              retained: "Retained",
              first_state: "From state",
              last_state: "To state",
              removed: "Burn-in",
              pairing: "Pairing",
              mapping: "Mapping",
              root: "Root",
            }}
          />
        )}
      </div>
      <Warnings data={data} />
    </>
  )
}
