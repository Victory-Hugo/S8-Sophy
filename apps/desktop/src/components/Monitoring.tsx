import { useMemo, useState } from "react"
import { Button } from "./ui/button"
import { Chart, type Series } from "./Chart"
import { DataTable, Diagnostics, Metrics } from "./Table"
import { isRow, rows, type Row } from "@/lib/engine"
import { display } from "@/lib/format"
import { setOption, useApp } from "@/lib/store"

const modes = {
  trace: "Trace",
  ess: "ESS over time",
  rhat: "R̂ over time",
  ess_bulk: "Bulk ESS",
  ess_tail: "Tail ESS",
}
const chainFields = {
  chain: "Chain",
  status: "Status",
  segment: "Segment",
  latest: "Latest state",
  cutoff: "Analysed to",
  complete: "Complete",
  retained: "Retained",
  tree_count: "Trees",
  tree_latest: "Tree state",
  pairing: "Pairing",
  log_updated: "Log update (Unix)",
  tree_updated: "Tree update (Unix)",
  error: "Problem",
}

function lines(parameter: Row, mode: string): Series[] {
  const trace = rows(parameter.chains)
  if (mode === "trace")
    return trace.map((c, i) => ({
      name: "Chain " + c.chain,
      chainContrast: trace.length > 1,
      traceIndex: i,
      data: Array.isArray(c.preview) ? c.preview : [],
    }))
  const history = rows(parameter.history)
  if (!history.length) return []
  if (mode === "ess")
    return trace.map((c, i) => ({
      name: "Chain " + c.chain + " · ESS",
      chainContrast: trace.length > 1,
      traceIndex: i,
      data: history.map((point) => [point.state, Array.isArray(point.ess) ? point.ess[i] : null]),
    }))
  return [
    {
      name: mode === "rhat" ? "R̂" : mode === "ess_bulk" ? "Bulk ESS" : "Tail ESS",
      data: history.map((point) => [point.state, isRow(point.diagnostics) ? point.diagnostics[mode] : null]),
    },
  ]
}
interface Props {
  frame: Row
  dark: boolean
  id: string
  reset: number
}
export function Monitoring({ frame, dark, id, reset }: Props) {
  const [mode, setMode] = useState("trace")
  const [index, setIndex] = useState(0)
  const [table, setTable] = useState("chains")
  const paused = useApp((s) => s.paused)
  const curve = useApp((s) => s.w.options.monitor?.["curve-every"])
  const state = useApp((s) => s.job?.status)
  const fileChains = rows(frame.chains)
  const parameters = rows(frame.parameters)
  const parameter = parameters[index] ?? parameters[0]
  const series = useMemo(() => (parameter ? lines(parameter, mode) : []), [mode, parameter])
  const summaries = parameter
    ? rows(parameter.chains).map((c) => ({
        chain: c.chain,
        ...(isRow(c.summary) ? c.summary : {}),
        ess_per_hour: c.ess_per_hour,
        timing_source: c.timing_source,
        act_unit: c.act_unit,
      }))
    : []
  return (
    <>
      <Metrics labels={{ generation: "Generation", observed_seconds: "Observed (s)" }} record={frame}>
        <span className="accent">
          {paused ? "View paused" : state === "watching" ? "Following" : "Snapshot"}
        </span>
      </Metrics>
      {fileChains
        .filter((c) => c.error)
        .map((c) => (
          <div className="alert" key={String(c.chain)}>
            Chain {String(c.chain)} · {String(c.error)}
          </div>
        ))}
      {parameter && (
        <>
          <div className="subtools row">
            <select
              className="view"
              aria-label="Displayed parameter"
              value={String(parameters.indexOf(parameter))}
              onChange={(e) => setIndex(+e.target.value)}
            >
              {parameters.map((item, i) => (
                <option value={i} key={i}>
                  {display(item.column)}
                </option>
              ))}
            </select>
            <select
              className="view"
              aria-label="Monitor plot"
              value={mode}
              onChange={(e) => setMode(e.target.value)}
            >
              {Object.entries(modes).map(([key, name]) => (
                <option value={key} key={key}>
                  {name}
                </option>
              ))}
            </select>
            <div className="spacer" />
            <Button
              size="xs"
              variant="outline"
              onClick={() => setTable(table === "chains" ? "statistics" : "chains")}
            >
              {table === "chains" ? "Estimates" : "Chain status"}
            </Button>
          </div>
          {series.length ? (
            <Chart
              series={series}
              dataId={id + mode + String(parameter.column)}
              xLabel="MCMC state"
              dark={dark}
              reset={reset}
            />
          ) : (
            <div className="center hint">
              {curve ? (
                "Waiting for a complete diagnostic interval"
              ) : (
                <div className="stack">
                  Set a diagnostic interval to view convergence.
                  <Button variant="outline" size="sm" onClick={() => setOption("curve-every", "100")}>
                    Use 100 records
                  </Button>
                </div>
              )}
            </div>
          )}
          <Diagnostics value={parameter.diagnostics} />
        </>
      )}
      <div className={parameter ? "summary" : "summary full"}>
        {table === "chains" || !parameter ? (
          <DataTable key="chains" name="Chain status" data={fileChains} labels={chainFields} />
        ) : (
          <DataTable
            key="statistics"
            name="Monitor estimate"
            data={summaries}
            labels={{
              chain: "Chain",
              count: "Count",
              ess: "ESS",
              mean: "Mean",
              median: "Median",
              hpd95: "95% HPD",
              ess_per_hour: "ESS / h",
              timing_source: "Timing basis",
              sd: "SD",
              act: "ACT",
              act_unit: "ACT unit",
            }}
          />
        )}
      </div>
    </>
  )
}
