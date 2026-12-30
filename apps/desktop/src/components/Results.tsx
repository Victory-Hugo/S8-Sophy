import { useToolView } from "@/lib/store"
import { useMemo, useState } from "react"
import { RotateCcw, Table2 } from "lucide-react"
import { Chart, layers } from "./Chart"
import { IconButton, Pager } from "./Common"
import { DataTable, Diagnostics, Warnings, type Labels } from "./Table"
import { MergeReport, Services } from "./Files"
import { TreeSummary } from "./Clades"
import { TreeTrace } from "./Topology"
import { Monitoring } from "./Monitoring"
import { History } from "./History"
import { Figure, PlotMode, ViewSelect } from "./Views"
import { display, number } from "@/lib/format"
import { setOption, useApp } from "@/lib/store"
import { needsInterval } from "@/lib/workspace"
import { Input } from "./ui/input"
import { Button } from "./ui/button"
import { isRow, rows, type Row } from "@/lib/engine"

const fields: Labels = {
  chain: "Chain",
  column: "Parameter",
  count: "Count",
  ess: "ESS",
  mean: "Mean",
  median: "Median",
  hpd95: "95% HPD",
  sd: "SD",
  mcse: "MCSE",
  act: "ACT",
  first_state: "From state",
  last_state: "To state",
  removed: "Burn-in",
  retained: "Retained",
  missing: "Missing",
}
const diagnosticFields: Labels = {
  chain: "Chain",
  column: "Parameter",
  ess: "ESS",
  ess_sum: "ESS sum",
  act: "ACT",
  act_unit: "Unit",
  mcse: "MCSE",
  cutoff: "Cutoff",
  last_lag: "Last lag",
  ess_per_hour: "ESS / h",
  runtime_source: "Timing basis",
  retained: "Retained",
}
const fullFields: Labels = {
  ...fields,
  min: "Minimum",
  max: "Maximum",
  q1: "Q1",
  q3: "Q3",
  hpd50: "50% HPD",
  cpd95: "95% CPD",
  variance: "Variance",
  geometric_mean: "Geometric mean",
  kind: "Type",
  mode: "Mode",
  mode_probability: "Mode probability",
  unique: "Unique",
  step_states: "Step",
  file: "Source",
}
interface Props {
  data: Row[]
  dark: boolean
  id: string
  reset: number
}
function Estimates({ data, dark, id, reset }: Props) {
  const screen = useApp((s) => s.w.screen)
  const [detail, setDetail] = useToolView("Results.detail", "summary")
  const [index, setIndex] = useToolView("Results.index", 0)
  const first = data[0]
  const selected = data[index] ?? first
  const group = useApp((s) => s.w.options[s.w.screen === "Estimates" ? "analyse" : "trace"]?.["group-by"])
  const mark = useApp((s) => s.w.options.trace?.style)
  const series = useMemo(() => layers(data, group, mark), [data, group, mark])
  const [stack, setStack] = useToolView("Results.stack", false)
  const names = [...new Set(series.map((layer) => layer.parameter))]
  const multiple = first.panel === "trace" && names.length > 1 && names.length <= 8
  const chart = series.length > 0
  const panel = first.panel
  const origin = rows(first.layers)[0]?.state_origin
  const state = origin && origin !== "0" ? "State offset from " + String(origin) : "MCMC state"
  const axis = panel === "trace" || panel === "diagnostics" ? state : panel === "acf" ? "Lag" : "Value"
  const labels = screen === "Estimates" ? fullFields : screen === "Diagnostics" ? diagnosticFields : fields
  const options: Record<string, [string, Labels]> = {
    acf: ["Lag pairs", { lag: "Lag", pairs: "Pairs", covariance: "Covariance", correlation: "Correlation" }],
    diagnostic_series: [
      "Diagnostic history",
      {
        state: "State",
        cutoff: "Cutoffs",
        ess: "ESS",
        "diagnostics.rhat": "R̂",
        "diagnostics.ess_bulk": "Bulk ESS",
        "diagnostics.ess_tail": "Tail ESS",
        "diagnostics.mcse_mean": "Mean MCSE",
        "diagnostics.reason": "Status",
      },
    ],
    frequencies: [
      "Category counts",
      { label: "Category", frequency: "Frequency", probability: "Probability" },
    ],
  }
  const available = Object.entries(options).filter(([key]) => Array.isArray(selected[key]))
  const show = available.some(([key]) => key === detail)
  return (
    <>
      {multiple && stack ? (
        <div className="small-multiples">
          {names.map((name, i) => (
            <Chart
              compact
              key={i}
              series={series.filter((s) => s.parameter === name)}
              dark={dark}
              reset={reset}
              xLabel={axis}
              dataId={id + "-" + i}
            />
          ))}
        </div>
      ) : (
        chart && <Chart series={series} dark={dark} reset={reset} xLabel={axis} dataId={id} />
      )}
      {!!first.preview_omitted_layers && (
        <div className="warnings">
          {display(first.preview_omitted_layers)} layers omitted from the interactive preview. Export the
          complete figure to see all layers.
        </div>
      )}
      {(multiple || available.length > 0 || (data.length > 1 && data.some((r) => isRow(r.diagnostics)))) && (
        <div className="row detail-selector">
          {multiple && (
            <label className="row">
              <input type="checkbox" checked={stack} onChange={(e) => setStack(e.target.checked)} />
              Separate axes
            </label>
          )}
          {data.length > 1 && (
            <select
              className="view"
              aria-label="Detail parameter and chain"
              value={data.indexOf(selected)}
              onChange={(e) => setIndex(+e.target.value)}
            >
              {data.map((r, i) => (
                <option key={i} value={i}>
                  {display(r.chain)} · {display(r.column)}
                </option>
              ))}
            </select>
          )}
          {available.length > 0 && (
            <select
              className="view"
              aria-label="Detail table"
              value={show ? detail : "summary"}
              onChange={(e) => setDetail(e.target.value)}
            >
              <option value="summary">Summary</option>
              {available.map(([name, [label]]) => (
                <option key={name} value={name}>
                  {label}
                </option>
              ))}
            </select>
          )}
        </div>
      )}
      <Diagnostics
        value={selected.diagnostics ?? data.find((r) => r.column === selected.column)?.diagnostics}
      />
      <div className={chart ? "summary" : "summary full"}>
        {show ? (
          <DataTable
            key={detail}
            name={options[detail][0]}
            data={rows(selected[detail])}
            labels={options[detail][1]}
          />
        ) : (
          <DataTable name="Estimate" data={data} labels={labels} />
        )}
      </div>
      <Warnings data={data} />
    </>
  )
}
function IntervalPrompt() {
  const [step, setStep] = useState("")
  const valid = /^\d+$/.test(step) && /[1-9]/.test(step)
  return (
    <div className="center">
      <form
        className="interval-form stack"
        onSubmit={(event) => {
          event.preventDefault()
          if (valid) setOption("diagnostic-step", step)
        }}
      >
        <h3>Convergence over time</h3>
        <p className="hint">
          Select the interval between diagnostics in original MCMC states. Smaller intervals require more
          computation.
        </p>
        <label className="stack">
          Diagnostic interval in states
          <Input
            value={step}
            onChange={(e) => setStep(e.target.value)}
            inputMode="numeric"
            placeholder="Positive integer"
          />
        </label>
        <Button disabled={!valid} type="submit">
          Plot convergence
        </Button>
      </form>
    </div>
  )
}
export function Results({ dark }: { dark: boolean }) {
  const result = useApp((s) => s.result)
  const w = useApp((s) => s.w)
  const job = useApp((s) => s.job)
  const page = useApp((s) => s.page)
  const [raw, setRaw] = useToolView("Results.raw", false)
  const [reset, setReset] = useState(0)
  const data = useMemo(() => rows(result?.data), [result])
  const first = data[0]
  const received = useApp((s) => s.received)
  const args = { dark, id: String(received) + "/" + page, reset }
  const original = (
    <pre className="source-code">{result?.text ?? (raw ? JSON.stringify(result?.data, null, 2) : "")}</pre>
  )
  function view() {
    if (needsInterval(w)) return <IntervalPrompt />
    if (!result)
      return (
        <div className="center hint">
          {job?.status === "failed" ? "Adjust settings and retry" : "Waiting for results"}
        </div>
      )
    if (raw) return original
    if (result.text != null)
      return (
        <>
          <div className="explainer">
            Large record · byte offset {number.format(result.offset)}. Use the page arrows to inspect the
            stream, or export the full result.
          </div>
          {original}
        </>
      )
    if (typeof first?.svg === "string") return <Figure svg={first.svg} />
    if (Array.isArray(result.data) && Array.isArray(result.data[0]))
      return <Services services={result.data} />
    if (!first) return <div className="center hint">No records returned</div>
    switch (w.screen) {
      case "Monitor":
        return <Monitoring frame={first} {...args} />
      case "Combine":
        return <MergeReport report={first} />
      case "Demography":
      case "Temporal":
        return <History data={data} {...args} />
      case "Trees":
        return w.treeAction === "treetrace" ? (
          <TreeTrace report={first} {...args} />
        ) : (
          <TreeSummary data={data} {...args} />
        )
      default:
        return <Estimates data={data} {...args} />
    }
  }
  const chart =
    !raw &&
    !first?.svg &&
    (Array.isArray(first?.preview) ||
      w.screen === "Monitor" ||
      w.screen === "Demography" ||
      w.screen === "Temporal" ||
      first?.distance_trace ||
      first?.metric)
  return (
    <div className="analysis">
      <div className="tools">
        <ViewSelect />
        <div className="spacer" />
        <Pager />
        <PlotMode />
        {!!chart && (
          <IconButton label="Reset chart zoom" onClick={() => setReset(reset + 1)}>
            <RotateCcw />
          </IconButton>
        )}
        <IconButton label="Inspect original result" aria-pressed={raw} onClick={() => setRaw(!raw)}>
          <Table2 />
        </IconButton>
      </div>
      {!!result?.slices?.length && (
        <details className="slice">
          <summary>
            Partial arrays · offset {number.format(result.offset)} · use page arrows to move through records
          </summary>
          {result.slices.map((s, i) => (
            <span key={i}>
              {s.name} · {number.format(s.offset)} / {number.format(s.total)}
            </span>
          ))}
        </details>
      )}
      {view()}
    </div>
  )
}
