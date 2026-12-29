import {useMemo, useState} from "react"
import {RotateCcw, Table2} from "lucide-react"
import {Figure, PlotMode, ViewSelect} from "./Views"
import {Chart, layers} from "./Chart"
import {IconButton, Pager} from "./Common"
import {display} from "@/lib/format"
import {useApp} from "@/lib/store"
import {isRow, rows, type Row} from "@/lib/engine"

const fields: Record<string, string> = {
  chain: "Chain", column: "Parameter", count: "Count", ess: "ESS", mean: "Mean", median: "Median",
  hpd95: "95% HPD", sd: "SD", mcse: "MCSE", act: "ACT", first_state: "From state",
  last_state: "To state", removed: "Burn-in", retained: "Retained", missing: "Missing",
}
export function DataTable({data, labels}: {data: Row[]; labels: Record<string, string>}) {
  return <div className="table-wrap" data-testid="results">
    <table>
      <thead><tr>{Object.entries(labels).map(([key, label]) => <th key={key}>{label}</th>)}</tr></thead>
      <tbody>{data.map((row, i) => <tr key={i}>{Object.keys(labels).map(key => <td key={key}
        data-field={key} title={display(row[key], false)}>{display(row[key])}</td>)}</tr>)}</tbody>
    </table>
  </div>
}
export function Results({dark}: {dark: boolean}) {
  const result = useApp(s => s.result)
  const job = useApp(s => s.job)
  const [raw, setRaw] = useState(false)
  const [reset, setReset] = useState(0)
  const data = useMemo(() => rows(result?.data), [result])
  const first = data[0]
  const series = useMemo(() => first ? layers(first) : [], [first])
  const d = first?.diagnostics
  const chart = !raw && series.length > 0
  const panel = first?.panel
  const origin = rows(first?.layers)[0]?.state_origin
  const stateLabel = origin && origin !== "0" ? "State offset from " + String(origin) : "MCMC state"
  const axis = panel === "trace" || panel === "diagnostics" ? stateLabel : panel === "acf" ? "Lag" : "Value"
  return <div className="analysis">
    <div className="tools">
      <ViewSelect/>
      <div className="spacer"/>
      <Pager/>
      <PlotMode/>
      {chart && <IconButton label="Reset chart zoom" onClick={() => setReset(reset + 1)}><RotateCcw/></IconButton>}
      <IconButton label="Inspect original result" aria-pressed={raw} onClick={() => setRaw(!raw)}><Table2/></IconButton>
    </div>
    {!result ? <div className="center hint">{job?.status === "failed" ? "Adjust settings and retry" : "Waiting for results"}</div>
      : !raw && typeof first?.svg === "string" ? <Figure svg={first.svg}/>
      : raw || result.text != null || !first || !("column" in first)
        ? <pre className="source-code">{result.text ?? JSON.stringify(result.data, null, 2)}</pre>
        : <>
          {chart && <Chart series={series} dark={dark} reset={reset} xLabel={axis} dataId={String(job?.id)}/>}
          {isRow(d) && <div className="metrics">
            {Object.entries({rhat: "R̂", ess_bulk: "Bulk ESS", ess_tail: "Tail ESS", mcse_mean: "Mean MCSE"}).map(([key, label]) =>
              <span key={key}>{label} <b data-field={key} title={display(d[key], false)}>{display(d[key])}</b></span>)}
            {!!d.reason && <span className="warning">{String(d.reason)}</span>}
          </div>}
          <div className={chart ? "summary" : "summary full"}>
            <DataTable data={data} labels={fields}/>
          </div>
          {data.some(row => Array.isArray(row.warnings) && row.warnings.length) &&
            <div className="warnings">{[...new Set(data.flatMap(row => Array.isArray(row.warnings) ? row.warnings : []))].join(" · ")}</div>}
        </>}
  </div>
}
