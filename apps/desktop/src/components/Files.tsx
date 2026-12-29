import { useMemo, useState } from "react"
import { Download } from "lucide-react"
import { Button } from "./ui/button"
import { DataTable, Metrics, Warnings } from "./Table"
import { Chart, type Series } from "./Chart"
import { isRow, rows, type Row } from "@/lib/engine"
import { display } from "@/lib/format"
import { useApp, update } from "@/lib/store"

export function MergeReport({ report }: { report: Row }) {
  const chains = rows(report.chains)
  const [mappings, setMappings] = useState(false)
  const tree = report.kind === "tree"
  return (
    <>
      <Metrics
        labels={{ total: tree ? "Retained trees" : "Retained samples", kind: "Input", compat: "Method" }}
        record={report}
      >
        <div className="spacer" />
        <Button size="xs" variant="outline" onClick={() => setMappings(!mappings)}>
          {mappings ? "Counts" : "Mappings"}
        </Button>
      </Metrics>
      {mappings ? (
        <DataTable
          key="order"
          name="Mapping"
          data={chains}
          labels={{
            chain: "Chain",
            source_width: "Input width",
            width: "Output width",
            order: "Source indexes",
            delphy_columns: "Delphy columns",
          }}
        />
      ) : (
        <DataTable
          name="Selection"
          data={chains}
          labels={{
            chain: "Chain",
            input: "Read",
            burned: "Burn-in",
            thinned: "Thinned",
            retained: "Kept",
            first_state: "First state",
            last_state: "Last state",
            first_output: "First output",
            last_output: "Last output",
            segments: "Segments",
            interval_changes: "Interval changes",
            step: "Step",
            origin: "Origin",
            burnin: "Rule",
          }}
        />
      )}
      <Warnings data={chains} />
      <div className="explainer row">
        <span>
          {mappings
            ? "Indexes are zero-based. Open a row for all source labels and indexes."
            : "Selection preview only. Use Export to write merged samples and a provenance table."}
        </span>
        <div className="spacer" />
        <Button size="sm" onClick={() => update({ modal: "export" })}>
          <Download />
          Write merged files
        </Button>
      </div>
    </>
  )
}
export function TreeSummary({ data }: { data: Row[] }) {
  const [filter, setFilter] = useState("")
  const [target, setTarget] = useState(false)
  const selected = useMemo(() => {
    const search = filter.trim().toLowerCase()
    return data.filter(
      (item) =>
        (!target || item.on_target === true) &&
        (!search ||
          [item.clade, item.taxon, item.children, item.id].some(
            (v) => v != null && String(v).toLowerCase().includes(search),
          )),
    )
  }, [data, target, filter])
  const compact = data.some((v) => v.taxon != null || v.children != null)
  const fixed = useApp((s) => s.w.options.annotate?.["fixed-topology"] === "true")
  const external = useApp((s) => s.w.options.annotate?.external === "true")
  return (
    <>
      <Metrics record={data[0]} labels={{ total: "Retained trees" }}>
        <span>
          {fixed ? "Fixed topology verified" : external ? "External target counts" : "Observed clades"}
        </span>
        <div className="spacer" />
        <label className="row">
          <input type="checkbox" checked={target} onChange={(e) => setTarget(e.target.checked)} />
          Target only
        </label>
      </Metrics>
      <div className="row subtools">
        <input
          type="search"
          data-slot="input"
          value={filter}
          placeholder="Find a taxon or node ID on this page"
          aria-label="Filter clades"
          onChange={(e) => setFilter(e.target.value)}
        />
      </div>
      <DataTable
        name="Clade"
        data={selected}
        labels={{
          id: "ID",
          ...(compact ? { taxon: "Taxon", children: "Children" } : { clade: "Clade" }),
          support: "Support",
          count: "Count",
          on_target: "Target",
          height: "Height",
          length: "Length",
          mean: "Mean",
          ca: "CA mean",
          sampled_ancestor: "Ancestor",
          on_mcc: "On MCC",
        }}
      />
      <Warnings data={data} />
      <div className="explainer">
        Open a row for node attributes, edge attributes and credible intervals. Use the tree summary export
        for retained ranges and resource counters.
      </div>
    </>
  )
}
export function Services({ services }: { services: unknown[] }) {
  const data = services
    .filter(Array.isArray)
    .map(([kind, name, implementation]) => ({ kind, name, implementation }))
  return (
    <DataTable
      name="Service"
      data={data}
      labels={{ kind: "Service", name: "Method", implementation: "Provider" }}
    />
  )
}
interface ResultProps {
  report: Row
  dark: boolean
  id: string
  reset: number
}
export function TreeTrace({ report, dark, id, reset }: ResultProps) {
  const [tab, setTab] = useState("chains")
  const chains = useMemo(() => rows(report.chains), [report])
  const series = useMemo<Series[]>(
    () =>
      chains.map((row, i) => ({
        name: "Chain " + row.chain,
        chainContrast: chains.length > 1,
        traceIndex: i,
        data: rows(row.distance_trace).map((point) => [
          isRow(point.source) ? point.source.state : null,
          point.symmetric_rf,
        ]),
      })),
    [chains],
  )
  return (
    <>
      <Metrics
        labels={{ pairs: "Pairs", distinct_rf_topologies: "Topologies", passes: "Passes" }}
        record={report}
      >
        <div className="spacer" />
        <select
          className="view"
          aria-label="Topology detail"
          value={tab}
          onChange={(e) => setTab(e.target.value)}
        >
          <option value="chains">RF distance</option>
          <option value="between">Between chains</option>
          <option value="clades">Clade frequencies</option>
        </select>
      </Metrics>
      {tab === "chains" && (
        <>
          <Chart series={series} dark={dark} reset={reset} dataId={id} xLabel="MCMC state" />
          <div className="summary">
            <DataTable
              name="Tree chain"
              data={chains}
              labels={{
                chain: "Chain",
                samples: "Trees",
                pairs: "Pairs",
                ess: "Tree ESS",
                act: "ACT",
                cutoff: "Cutoff",
                variance: "Variance",
                reason: "Status",
              }}
            />
          </div>
          <div className="explainer">
            {display(report.metric)} · Reference {display(report.reference)}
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
        <DataTable
          name="Clade"
          data={rows(report.clades)}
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
  )
}
