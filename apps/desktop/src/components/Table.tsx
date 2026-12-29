import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react"
import { ArrowDown, ArrowUp, ChevronRight, ExternalLink } from "lucide-react"
import { Button } from "./ui/button"
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog"
import { Stepper } from "./Common"
import { display, number } from "@/lib/format"
import { isRow, type Row } from "@/lib/engine"
import { change, useApp } from "@/lib/store"

export type Labels = Record<string, string>
interface Props {
  data: Row[]
  labels: Labels
  name?: string
  limit?: number
  onSelect?: (row: Row) => void
  rowControl?: (row: Row) => ReactNode
}
function compare(a: unknown, b: unknown) {
  if (a == null || b == null) return Number(a == null) - Number(b == null)
  if (typeof a === "number" && typeof b === "number") return a - b
  return display(a, false).localeCompare(display(b, false), "en", { numeric: true })
}
// Follow fixed column paths so a diagnostic history can expose fields for
// sorting without expanding or altering its underlying Rust record.
function value(row: Row, key: string): unknown {
  if (!key.includes(".")) return row[key]
  return key.split(".").reduce<unknown>((obj, name) => (isRow(obj) ? obj[name] : undefined), row)
}
function cell(value: unknown, compact: boolean, field: string) {
  if (["clade", "children"].includes(field) && Array.isArray(value) && value.length > 12) {
    return compact
      ? display(value.slice(0, 3), true, field) + " …"
      : number.format(value.length) + " entries · open this row for the full list"
  }
  return display(value, compact, field)
}
export function Inspect({ item, title, close }: { item: Row; title: string; close: () => void }) {
  const w = useApp((s) => s.w)
  const column = item.source_column ?? item.column
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v) close()
      }}
    >
      <DialogContent className="wide-modal">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>
            Exact fields from this result page. Null values are unavailable.
          </DialogDescription>
        </DialogHeader>
        <pre className="source-code detail">{JSON.stringify(item, null, 2)}</pre>
        {typeof column === "string" && w.screen !== "Traces" && (
          <Button
            variant="outline"
            onClick={() => {
              change({ screen: "Traces", selected: [column] })
              close()
            }}
          >
            <ExternalLink />
            Open {column} in Traces
          </Button>
        )}
      </DialogContent>
    </Dialog>
  )
}
export function DataTable({ data, labels, name = "Result", limit = 80, onSelect, rowControl }: Props) {
  const [sort, setSort] = useState({ key: "", reverse: false })
  const [offset, setOffset] = useState(0)
  const [inspect, setInspect] = useState<Row | null>(null)
  const resultPage = useApp((s) => s.page)
  const view = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    setOffset(0)
    if (view.current) view.current.scrollTop = 0
  }, [resultPage, name])
  const fields = Object.keys(labels)
  const sorted = useMemo(() => {
    if (!sort.key) return data
    return [...data].sort((a, b) => compare(value(a, sort.key), value(b, sort.key)) * (sort.reverse ? -1 : 1))
  }, [sort, data])
  const pages = Math.ceil(sorted.length / limit)
  const page = Math.min(offset, Math.max(0, pages - 1))
  const visible = sorted.slice(page * limit, (page + 1) * limit)
  function toggle(key: string) {
    setOffset(0)
    setSort((s) =>
      s.key !== key
        ? { key, reverse: false }
        : !s.reverse
          ? { key, reverse: true }
          : { key: "", reverse: false },
    )
  }
  return (
    <div className="table-area">
      <div className="table-wrap" data-testid="results" ref={view}>
        <table aria-label={name}>
          <thead>
            <tr>
              {rowControl && <th aria-label="Row controls" />}
              {Object.entries(labels).map(([key, label]) => (
                <th
                  key={key}
                  aria-sort={sort.key === key ? (sort.reverse ? "descending" : "ascending") : "none"}
                >
                  <button onClick={() => toggle(key)} title="Sort this result page">
                    {label}
                    {sort.key === key && (sort.reverse ? <ArrowDown /> : <ArrowUp />)}
                  </button>
                </th>
              ))}
              <th aria-label="Details" />
            </tr>
          </thead>
          <tbody>
            {visible.map((row, i) => (
              <tr key={i} className="clickable" onClick={() => (onSelect ?? setInspect)(row)}>
                {rowControl && (
                  <td className="row-control" onClick={(event) => event.stopPropagation()}>
                    {rowControl(row)}
                  </td>
                )}
                {fields.map((key) => {
                  const item = value(row, key)
                  return (
                    <td key={key} data-field={key} title={cell(item, false, key)}>
                      {cell(item, true, key)}
                    </td>
                  )
                })}
                <td>
                  <button aria-label={"Inspect " + name + " row " + (i + 1)}>
                    <ChevronRight size={14} />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {!visible.length && <div className="empty-table">No records in this selection</div>}
      </div>
      {pages > 1 && (
        <div className="row table-footer">
          <span>{number.format(data.length)} records on this result page</span>
          <div className="spacer" />
          <Stepper
            page={page}
            pages={pages}
            jumpLabel="Table page"
            setPage={(value) => {
              setOffset(value)
              if (view.current) view.current.scrollTop = 0
            }}
          />
        </div>
      )}
      {inspect && <Inspect item={inspect} title={name + " details"} close={() => setInspect(null)} />}
    </div>
  )
}
export function Metrics({
  record,
  labels,
  children,
}: {
  record: Row
  labels: Labels
  children?: React.ReactNode
}) {
  return (
    <div className="metrics">
      {Object.entries(labels).map(([key, label]) => (
        <span key={key}>
          {label}{" "}
          <b data-field={key} title={display(record[key], false, key)}>
            {display(record[key], true, key)}
          </b>
        </span>
      ))}
      {children}
    </div>
  )
}
export function Diagnostics({ value }: { value: unknown }) {
  const [open, setOpen] = useState(false)
  if (!isRow(value)) return null
  return (
    <>
      <Metrics
        record={value}
        labels={{ rhat: "R̂", ess_bulk: "Bulk ESS", ess_tail: "Tail ESS", mcse_mean: "Mean MCSE" }}
      >
        <button className="link" onClick={() => setOpen(true)}>
          Details
        </button>
        {!!value.reason && <span className="warning">{String(value.reason)}</span>}
      </Metrics>
      {open && <Inspect item={value} title="Multi-chain diagnostics" close={() => setOpen(false)} />}
    </>
  )
}
export function Warnings({ data }: { data: Row[] }) {
  const warnings = data.flatMap((row) => (Array.isArray(row.warnings) ? row.warnings.map(String) : []))
  if (!warnings.length) return null
  return <div className="warnings">{[...new Set(warnings)].join(" · ")}</div>
}
