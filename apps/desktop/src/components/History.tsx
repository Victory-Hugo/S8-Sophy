import type { Paint } from "@/lib/palette"
import { useToolView } from "@/lib/store"
import { useMemo } from "react"
import { Chart, type Series } from "./Chart"
import { DataTable, Metrics, Warnings } from "./Table"
import { Button } from "./ui/button"
import { isRow, rows, type Row } from "@/lib/engine"
import { useApp } from "@/lib/store"

function label(row: Row) {
  return row.chain + " · " + row.model
}
function curves(data: Row[], center: string, intervals: boolean) {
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
    series.push({
      name: label(h),
      paint,
      data: curve(center),
      colorGroup: i,
      chainContrast,
      traceIndex: i,
      unit,
    })
    if (intervals) {
      for (const field of ["lower", "upper"])
        if (points.some((p) => p[field] != null))
          series.push({
            name: label(h) + " " + field,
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
  const [intervals, setIntervals] = useToolView("History.intervals", true)
  const [table, setTable] = useToolView("History.table", -1)
  const center = useApp((s) => s.w.options.demography?.center || "median")
  const selected = data[table]
  const first = data[0]
  const calendar = isRow(first?.grid) && first.grid.calendar
  const series = useMemo(() => curves(data, center, intervals), [data, center, intervals])
  const units = [...new Set(series.map((s) => s.unit))]
  const axis = calendar ? "Calendar time" : "Time before present"
  return (
    <>
      <Metrics record={first} labels={units.length === 1 ? { unit: "Unit" } : {}}>
        <span>{center === "mean" ? "Mean" : "Median"}</span>
        <Button variant="outline" size="xs" aria-pressed={intervals} onClick={() => setIntervals(!intervals)}>
          Interval bounds
        </Button>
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
