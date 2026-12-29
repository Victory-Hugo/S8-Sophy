import { useToolView } from "@/lib/store"
import { useMemo } from "react"
import { Chart, type Series } from "./Chart"
import { useCladePins } from "./Clades"
import { DataTable, Metrics, Inspect } from "./Table"
import { isRow, rows, type Row } from "@/lib/engine"
import { display } from "@/lib/format"
import { distanceRows, lagRows } from "@/lib/topology"
import { useApp } from "@/lib/store"

interface Props {
  report: Row
  dark: boolean
  id: string
  reset: number
}

export function TreeTrace({ report, dark, id, reset }: Props) {
  const [tab, setTab] = useToolView("Topology.tab", "chains")
  const [chosen, setChosen] = useToolView("Topology.chosen", "")
  const [metric, setMetric] = useToolView("Topology.metric", "symmetric_rf")
  const [settings, setSettings] = useToolView("Topology.settings", false)
  const pins = useCladePins(true)
  const offset = useApp((s) => (s.result?.slices?.length ? s.result.offset : 0))
  const chains = useMemo(() => rows(report.chains), [report])
  const trace = tab === "chains" || tab === "distances"
  const lags = tab === "lags"
  const showPlot = trace || lags
  const selected = useMemo(
    () => chains.filter((c) => !chosen || String(c.chain) === chosen),
    [chains, chosen],
  )
  const vectors = useMemo(() => {
    if (!showPlot) return []
    return selected.map((chain) => ({
      chain,
      entries: lags ? lagRows(chain, offset) : distanceRows(chain),
    }))
  }, [showPlot, selected, lags, offset])
  const horizontal = lags
    ? "lag"
    : vectors.some((v) => v.entries.some((e) => typeof e.state !== "number"))
      ? "index"
      : "state"
  const axis = lags ? "Lag (retained trees)" : horizontal === "index" ? "Original tree index" : "MCMC state"
  const ordinate = lags ? "rho" : metric
  const unit = lags ? "Fréchet correlation" : metric === "symmetric_rf" ? "Symmetric RF" : "X one-sided RF"
  const series = useMemo<Series[]>(
    () =>
      vectors
        .map(({ chain, entries }) => {
          const i = chains.indexOf(chain)
          const cutoff = chain.cutoff
          return {
            name: "Chain " + chain.chain,
            chainContrast: chains.length > 1,
            traceIndex: i,
            colorGroup: i,
            unit,
            threshold:
              lags && typeof cutoff === "number" && cutoff >= offset && cutoff < offset + entries.length
                ? cutoff
                : undefined,
            data: entries
              .filter((entry) => entry[ordinate] != null)
              .map((entry) => [entry[horizontal], entry[ordinate]]),
          }
        })
        .filter((series) => series.data.length),
    [chains, vectors, unit, ordinate, horizontal, lags, offset],
  )
  return (
    <>
      <Metrics
        labels={{ pairs: "Pairs", distinct_rf_topologies: "Topologies", passes: "Passes" }}
        record={report}
      >
        {isRow(report.settings) && (
          <button className="link" onClick={() => setSettings(true)}>
            Tree settings
          </button>
        )}
        <div className="spacer" />
        <select
          className="view"
          aria-label="Topology detail"
          value={tab}
          onChange={(e) => setTab(e.target.value)}
        >
          <option value="chains">RF distance</option>
          <option value="distances">Distance table</option>
          <option value="lags">RF autocorrelation</option>
          <option value="between">Between chains</option>
          <option value="clades">Clade frequencies</option>
        </select>
      </Metrics>
      {settings && isRow(report.settings) && (
        <Inspect item={report.settings} title="Tree settings" close={() => setSettings(false)} />
      )}
      {showPlot && (
        <>
          <div className="subtools row">
            <select
              aria-label="Topology chain"
              className="view"
              value={chosen}
              onChange={(e) => setChosen(e.target.value)}
            >
              <option value="">All chains</option>
              {chains.map((row) => (
                <option value={String(row.chain)} key={String(row.chain)}>
                  Chain {display(row.chain)}
                </option>
              ))}
            </select>
            {trace ? (
              <select
                aria-label="RF metric"
                className="view"
                value={metric}
                onChange={(e) => setMetric(e.target.value)}
              >
                <option value="symmetric_rf">Symmetric RF</option>
                <option value="x_one_sided_rf">X one-sided RF</option>
              </select>
            ) : (
              <span className="hint">
                {series.some((s) => s.threshold != null)
                  ? "Dashed vertical lines mark the cutoff."
                  : "See the Cutoff column for each chain."}
              </span>
            )}
          </div>
          {series.length ? (
            <Chart
              series={series}
              dark={dark}
              reset={reset}
              dataId={id + tab + metric + chosen}
              xLabel={axis}
            />
          ) : (
            <div className="explainer">
              No {lags ? "correlations" : "distances"} on this page. Check chain status or change pages.
            </div>
          )}
          <div className={series.length ? "summary" : "summary full"}>
            {tab === "chains" ? (
              <DataTable
                name="Tree chain"
                data={selected}
                labels={{
                  chain: "Chain",
                  samples: "Trees",
                  pairs: "Pairs",
                  ess: "Tree ESS",
                  act: "ACT",
                  cutoff: "Cutoff",
                  variance: "Variance",
                  reason: "Status",
                  within_rf: "Within-chain RF",
                  first: "First tree",
                  last: "Last tree",
                  step_changes: "Step changes",
                }}
              />
            ) : lags ? (
              <DataTable
                name="Tree lag"
                data={vectors.flatMap((v) => v.entries)}
                labels={{
                  chain: "Chain",
                  lag: "Lag",
                  pairs: "Pairs",
                  lag_squares: "Sum RF²",
                  rho: "Correlation",
                  cutoff: "Cutoff",
                  reason: "Status",
                }}
              />
            ) : (
              <DataTable
                name="RF distance"
                data={vectors.flatMap((v) => v.entries)}
                labels={{
                  chain: "Chain",
                  index: "Tree index",
                  state: "State",
                  symmetric_rf: "Symmetric RF",
                  x_one_sided_rf: "X one-sided RF",
                }}
              />
            )}
          </div>
          <div className="explainer">
            Tree ESS uses {display(report.metric)} · Reference{" "}
            {isRow(report.reference)
              ? "chain " +
                display(report.reference.chain) +
                ", tree index " +
                display(report.reference.index) +
                ", state " +
                display(report.reference.state)
              : display(report.reference)}
          </div>
        </>
      )}
      {tab === "between" && (
        <DataTable
          name="Chain pair"
          data={rows(report.between)}
          labels={{ chain_a: "Chain A", chain_b: "Chain B", pairs: "Pairs", rf: "RF frequencies" }}
        />
      )}
      {tab === "clades" && (
        <>
          <div className="row subtools">
            <span className="hint">Select nodes from any clade page to compare differences.</span>
            <div className="spacer" />
            {pins.button}
          </div>
          {pins.active ? (
            pins.table
          ) : (
            <DataTable
              name="Clade"
              data={rows(report.clades)}
              rowControl={pins.control}
              labels={{
                id: "ID",
                clade: "Clade",
                count: "Counts",
                frequency: "Frequencies",
                max_difference: "Max difference",
                sampled_ancestor: "Ancestor",
              }}
            />
          )}
        </>
      )}
    </>
  )
}
