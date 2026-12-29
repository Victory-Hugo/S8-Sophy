import { useMemo, useState } from "react"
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
  const chainContrast = new Set(data.map((h) => h.chain)).size > 1
  for (const [i, h] of data.entries()) {
    const points = rows(h.points)
    const curve = (field: string) => points.map((point) => [point.time, point[field]])
    series.push({ name: label(h), data: curve(center), colorGroup: i, chainContrast, traceIndex: i })
    if (intervals) {
      for (const field of ["lower", "upper"])
        series.push({
          name: label(h) + " " + field,
          data: curve(field),
          colorGroup: i,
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
  const [intervals, setIntervals] = useState(true)
  const [table, setTable] = useState(-1)
  const center = useApp((s) => s.w.options.demography?.center || "median")
  const selected = data[table]
  const first = data[0]
  const calendar = isRow(first?.grid) && first.grid.calendar
  const series = useMemo(() => curves(data, center, intervals), [data, center, intervals])
  return (
    <>
      <Metrics record={first} labels={{ unit: "Unit" }}>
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
      <Chart
        series={series}
        dark={dark}
        reset={reset}
        dataId={id}
        xLabel={calendar ? "Calendar time" : "Time before present"}
      />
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
