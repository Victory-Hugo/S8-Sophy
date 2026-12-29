import { useToolView } from "@/lib/store"
import { useMemo, useState } from "react"
import { Pin, PinOff, RotateCcw } from "lucide-react"
import { Button } from "./ui/button"
import { DataTable, Inspect, Metrics, Warnings } from "./Table"
import { Chart, type Series } from "./Chart"
import { IconButton } from "./Common"
import { isRow, rows, type Row } from "@/lib/engine"
import { get, readPage, useApp } from "@/lib/store"

function shortLabel(row: Row) {
  if (row.taxon != null) return String(row.taxon).slice(0, 128)
  const labels = Array.isArray(row.clade) ? row.clade : []
  if (!labels.length) return null
  return (
    labels
      .slice(0, 3)
      .map((label) => String(label).slice(0, 42))
      .join(", ") + (labels.length > 3 ? " …" : "")
  )
}

// Keep scalar summaries of the user's chosen records, never full clades,
// annotations or result pages. Opening a pin fetches just its original page.
export function useCladePins(topology: boolean) {
  const [pins, setPins] = useState(new Map<string, Row>())
  const [compare, setCompare] = useState(false)
  const [details, setDetails] = useState<Row>()
  const page = useApp((s) => s.page)
  const active = compare && !!pins.size
  function toggle(row: Row) {
    const next = new Map(pins)
    const key = String(row.id)
    if (next.has(key)) next.delete(key)
    else {
      const { id, support, mean, height, ca, max_difference, on_target } = row
      next.set(key, {
        id,
        label: shortLabel(row),
        page: page + 1,
        support,
        mean,
        height,
        ca,
        max_difference,
        on_target,
      })
    }
    setPins(next)
    if (!next.size) setCompare(false)
  }
  function control(row: Row) {
    if (row.id == null) return null
    const checked = pins.has(String(row.id))
    const label = (checked ? "Unpin" : "Pin") + " node " + row.id
    return (
      <button
        className="pin-node"
        aria-label={label}
        title={label}
        aria-pressed={checked}
        onClick={() => toggle(row)}
      >
        {checked ? <PinOff size={13} /> : <Pin size={13} />}
      </button>
    )
  }
  async function inspect(record: Row) {
    const sourcePage = Number(record.page) - 1
    const id = get().job?.id
    if (sourcePage !== page) await readPage(sourcePage, id)
    const app = get()
    if (app.job?.id !== id || app.page !== sourcePage) return
    const value = app.result?.data
    const all = topology && isRow(value) ? rows(value.clades) : rows(value)
    const node = all.find((item) => item.id === record.id)
    if (node) setDetails(node)
  }
  const button = (
    <Button
      size="xs"
      variant="outline"
      aria-pressed={active}
      disabled={!pins.size}
      onClick={() => setCompare(!active)}
    >
      {active ? "All nodes" : "Compare pinned (" + pins.size + ")"}
    </Button>
  )
  const table = (
    <>
      <DataTable
        name="Pinned node"
        data={[...pins.values()]}
        rowControl={control}
        onSelect={inspect}
        labels={{
          id: "ID",
          page: "Page",
          label: "Label",
          ...(topology
            ? { max_difference: "Max difference" }
            : { support: "Support", on_target: "Target", mean: "Mean", height: "Height", ca: "CA mean" }),
        }}
      />
      <div className="explainer row">
        Select a pinned node to load its original page and inspect the full record.
        <div className="spacer" />
        <button
          className="link"
          onClick={() => {
            setPins(new Map())
            setCompare(false)
          }}
        >
          Clear pins
        </button>
      </div>
      {details && <Inspect item={details} title="Clade details" close={() => setDetails(undefined)} />}
    </>
  )
  return { active, button, control, table }
}

interface Props {
  data: Row[]
  dark: boolean
  id: string
}

export function TreeSummary({ data, dark, id }: Props) {
  const [filter, setFilter] = useToolView("Clades.filter", "")
  const [target, setTarget] = useToolView("Clades.target", false)
  const [plot, setPlot] = useToolView("Clades.plot", false)
  const [reset, setReset] = useState(0)
  const pins = useCladePins(false)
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
  const series = useMemo<Series[]>(() => {
    if (!plot || pins.active) return []
    return [true, false]
      .map((onTarget, i) => ({
        name: onTarget ? "Target" : "Other clades",
        kind: "scatter" as const,
        data: selected
          .filter(
            (item) =>
              item.on_target === onTarget &&
              typeof item.mean === "number" &&
              typeof item.support === "number",
          )
          .map((item) => ({ name: "Node " + item.id, value: [item.mean, item.support] })),
        traceIndex: i,
        colorGroup: i,
        chainContrast: true,
        unit: "Posterior support",
      }))
      .filter((s) => s.data.length)
  }, [selected, plot, pins.active])
  const compact = data.some((v) => v.taxon != null || v.children != null)
  const fixed = useApp((s) => s.w.options.annotate?.["fixed-topology"] === "true")
  const external = useApp((s) => s.w.options.annotate?.external === "true")
  const table = (
    <DataTable
      name="Clade"
      data={selected}
      rowControl={pins.control}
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
  )
  return (
    <>
      <Metrics record={data[0]} labels={{ total: "Retained trees" }}>
        <span>
          {fixed ? "Fixed topology verified" : external ? "External target counts" : "Observed clades"}
        </span>
        <div className="spacer" />
        {!pins.active && (
          <label className="row">
            <input type="checkbox" checked={target} onChange={(e) => setTarget(e.target.checked)} />
            Target only
          </label>
        )}
        {pins.button}
      </Metrics>
      {pins.active ? (
        pins.table
      ) : (
        <>
          <div className="row subtools">
            <input
              type="search"
              data-slot="input"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Find a taxon or node ID on this page"
              aria-label="Filter clades"
            />
            <Button size="xs" variant="outline" aria-pressed={plot} onClick={() => setPlot(!plot)}>
              Plot support
            </Button>
            {plot && (
              <IconButton label="Reset support zoom" size="icon-xs" onClick={() => setReset(reset + 1)}>
                <RotateCcw />
              </IconButton>
            )}
          </div>
          {plot &&
            (series.length ? (
              <Chart series={series} dark={dark} reset={reset} dataId={id} xLabel="Conditional mean height" />
            ) : (
              <p className="explainer">No mean heights with support values on this page.</p>
            ))}
          {plot && series.length ? <div className="summary">{table}</div> : table}
          <Warnings data={data} />
          <div className="explainer">
            Pin nodes to compare across pages. Open a row for node and edge attributes or credible intervals.
          </div>
        </>
      )}
    </>
  )
}
