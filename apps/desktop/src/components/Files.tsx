import { useToolView } from "@/lib/store"
import { Download } from "lucide-react"
import { Button } from "./ui/button"
import { DataTable, Metrics, Warnings } from "./Table"
import { rows, type Row } from "@/lib/engine"
import { update } from "@/lib/store"

export function MergeReport({ report }: { report: Row }) {
  const chains = rows(report.chains)
  const [mappings, setMappings] = useToolView("Files.mappings", false)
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
