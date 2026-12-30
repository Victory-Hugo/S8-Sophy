import { useEffect, useMemo, useState } from "react"
import { Check, X } from "lucide-react"
import {
  categoryValues,
  conditionProblem,
  newCondition,
  readConditions,
  writeCondition,
  type Condition,
} from "@/lib/conditions"
import { rows, type Row } from "@/lib/engine"
import { useColumns } from "@/lib/hooks"
import { setOption, useApp } from "@/lib/store"
import { fileName } from "@/lib/workspace"
import { ColumnStatus } from "./ColumnStatus"
import { Stepper } from "./Common"
import { Button } from "./ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog"
import { Input } from "./ui/input"
import "./conditional.css"

function TraceNames({
  current,
  conditions,
  choose,
}: {
  current: string
  conditions: Condition[]
  choose: (column: string) => void
}) {
  const [search, find] = useState("")
  const [offset, go] = useState(0)
  const query = useColumns(search, offset, false)
  const { status, total, pageSize, names } = query
  useEffect(() => {
    if (status === "ready" && offset && offset >= total) go(0)
  }, [status, total, offset])
  const checked = new Set(conditions.map((rule) => rule.column))
  return (
    <div className="condition-traces">
      <Input
        type="search"
        aria-label="Find a trace"
        placeholder="Find a trace"
        value={search}
        onChange={(e) => {
          find(e.target.value)
          go(0)
        }}
      />
      <div className="row hint">
        <span className="spacer">Trace name · {total}</span>Filter
      </div>
      <div className="param-list" key={search + ":" + offset}>
        <ColumnStatus query={query} />
        {status === "ready" && !names.length && <p className="hint">No matching traces</p>}
        {names.map((name) => (
          <button
            type="button"
            key={name}
            data-condition-column={name}
            aria-pressed={name === current}
            onClick={() => choose(name)}
          >
            <span>{name}</span>
            {checked.has(name) && <Check size={15} className="accent" aria-label="Filtered" />}
          </button>
        ))}
      </div>
      <Stepper
        page={Math.floor(offset / pageSize)}
        pages={Math.ceil(total / pageSize)}
        jumpLabel="Trace page"
        setPage={(page) => go(page * pageSize)}
      />
    </div>
  )
}

function Categories({
  result,
  rule,
  edit,
}: {
  result: Row[]
  rule: Condition
  edit: (patch: Partial<Condition>) => void
}) {
  const [search, find] = useState("")
  // Only offer exact labels already returned by Rust. Numeric frequency
  // tables can discard leading zeros, so never use them for lexical matches.
  const labels = useMemo(() => {
    const choices = new Set<string>()
    for (const row of result)
      if (row.kind === "categorical" || row.kind === "boolean")
        for (const { label } of rows(row.frequencies))
          if (typeof label === "string" && !/[;|\r\n]/.test(label) && !label.includes(".."))
            choices.add(label)
    return [...choices]
  }, [result])
  const shown = labels.filter((name) => name.toLowerCase().includes(search.toLowerCase()))
  const chosen = new Set(categoryValues(rule.values))
  return (
    <>
      {labels.length > 0 && (
        <div className="stack">
          <span className="hint">Observed in the current preview · {labels.length}</span>
          {labels.length > 32 && (
            <Input
              type="search"
              aria-label="Find category"
              placeholder="Find category"
              value={search}
              onChange={(e) => find(e.target.value)}
            />
          )}
          <div className="condition-labels">
            {shown.slice(0, 32).map((label) => (
              <label key={label} className="row">
                <input
                  type="checkbox"
                  checked={chosen.has(label)}
                  onChange={(e) => {
                    if (e.target.checked) chosen.add(label)
                    else chosen.delete(label)
                    edit({ values: [...chosen].join("\n") })
                  }}
                />
                {label}
              </label>
            ))}
            {shown.length > 32 && <p className="hint">Showing 32 matches. Refine your search.</p>}
            {!shown.length && <p className="hint">No matching categories</p>}
          </div>
        </div>
      )}
      <label className="stack">
        Category values
        <textarea
          aria-label="Category values"
          rows={3}
          spellCheck={false}
          value={rule.values}
          placeholder="One value per line"
          onChange={(e) => edit({ values: e.target.value })}
        />
      </label>
      <p className="hint">
        Match any exact value. Separate values with a new line or |.
        {!labels.length &&
          " Select a categorical trace in Tracer before opening this dialog to see its values."}
      </p>
    </>
  )
}

function parseDraft(expression: string) {
  try {
    return { conditions: readConditions(expression), error: "" }
  } catch (e) {
    return { conditions: [], error: String(e) }
  }
}

export function ConditionalDialog({ close }: { close: () => void }) {
  const stored = useApp((s) => s.w.options.trace?.filter ?? "")
  const activeLogs = useApp((s) => s.w.logs).filter((s) => s.enabled)
  const trace = useApp((s) => s.w.selected[0])
  const data = useApp((s) => (s.pending || s.error || s.mode !== "preview" ? undefined : s.result?.data))
  const [initial] = useState(() => parseDraft(stored))
  const [draft, setDraft] = useState<Condition[] | string>(initial.error ? stored : initial.conditions)
  const [mode, setMode] = useState<Condition["mode"]>()
  const [selection, select] = useState({
    column: initial.conditions[0]?.column ?? trace ?? "",
    index: initial.conditions.length ? 0 : -1,
  })
  const raw = typeof draft === "string"
  const { conditions, error } = raw ? parseDraft(draft) : { conditions: draft, error: "" }
  const expression = raw ? draft : conditions.map(writeCondition).join(";")
  const invalid = conditions.find((rule) => conditionProblem(rule))
  const problem = error || (invalid && invalid.column + " · " + conditionProblem(invalid))
  const { column, index } = selection
  const result = useMemo(
    () => rows(data).filter((row) => (row.source_column ?? row.column) === column),
    [data, column],
  )
  const rule =
    conditions[index] ??
    newCondition(
      column,
      mode ? mode === "set" : result.some((row) => row.kind === "categorical" || row.kind === "boolean"),
    )
  function choose(name: string, position = conditions.findIndex((item) => item.column === name)) {
    setMode(undefined)
    select({ column: name, index: position })
  }
  function edit(patch: Partial<Condition>) {
    if (patch.mode && index < 0) {
      // Browsing categories or ranges must never create an implicit filter.
      setMode(patch.mode)
      return
    }
    const updated = [...conditions]
    const i = index < 0 ? updated.length : index
    updated[i] = { ...rule, ...patch }
    const next = updated[i]
    const empty = next.mode === "set" ? !next.values : !next.lower && !next.upper
    if (empty && index >= 0 && !patch.mode) {
      remove(index)
      setMode(next.mode)
      return
    }
    setDraft(updated)
    choose(column, i)
  }
  function remove(i: number) {
    const updated = conditions.filter((_, k) => k !== i)
    setDraft(updated)
    choose(
      column,
      index === i ? updated.findIndex((item) => item.column === column) : index > i ? index - 1 : index,
    )
  }
  function commit(value: string) {
    if (stored !== value) setOption("filter", value)
    close()
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent className="wide-modal condition-dialog">
        <DialogHeader>
          <DialogTitle>Conditional Posterior Distributions</DialogTitle>
          <DialogDescription>
            {activeLogs.length > 1
              ? "Applies to all " + activeLogs.length + " enabled chains."
              : activeLogs.length
                ? fileName(activeLogs[0].path)
                : "Enable a log to filter traces."}{" "}
            Retain samples that match every filter.
          </DialogDescription>
        </DialogHeader>
        {raw ? (
          <label className="stack">
            Filter expression
            <textarea rows={4} spellCheck={false} value={draft} onChange={(e) => setDraft(e.target.value)} />
            <span className="hint">Example · x=1..3;group=red|green</span>
          </label>
        ) : (
          <div className="condition-panels">
            <TraceNames current={column} conditions={conditions} choose={choose} />
            <div className="condition-details">
              <div className="section-title">
                <span>{column || "Select a trace"}</span>
                {column && (
                  <div className="row">
                    <Button
                      size="xs"
                      variant="outline"
                      aria-pressed={rule.mode === "range"}
                      onClick={() => edit({ mode: "range" })}
                    >
                      Range
                    </Button>
                    <Button
                      size="xs"
                      variant="outline"
                      aria-pressed={rule.mode === "set"}
                      onClick={() => edit({ mode: "set" })}
                    >
                      Categories
                    </Button>
                  </div>
                )}
              </div>
              {column &&
                (rule.mode === "range" ? (
                  <>
                    <div className="row">
                      {(["lower", "upper"] as const).map((bound) => {
                        const name = bound === "lower" ? "Lower bound" : "Upper bound"
                        return (
                          <label key={bound} className="stack">
                            {name}
                            <Input
                              aria-label={name}
                              placeholder="Unbounded"
                              value={rule[bound]}
                              onChange={(e) => edit({ [bound]: e.target.value })}
                            />
                          </label>
                        )
                      })}
                    </div>
                    <p className="hint">Both bounds are inclusive. Leave a side blank for no limit.</p>
                    {index >= 0 && !rule.lower && !rule.upper && (
                      <p className="hint">With both bounds empty this filter retains all finite values.</p>
                    )}
                    {result.length > 3 && (
                      <p className="hint">Observed ranges · first 3 chains in the preview</p>
                    )}
                    {result.slice(0, 3).map(
                      (row, i) =>
                        typeof row.min === "number" &&
                        typeof row.max === "number" && (
                          <div className="hint" key={i}>
                            {row.file ? String(row.file) : "Preview"} · {row.min} – {row.max}
                          </div>
                        ),
                    )}
                  </>
                ) : (
                  <Categories key={column} result={result} rule={rule} edit={edit} />
                ))}
              <div className="condition-list">
                <h3 className="section-title">Filters · {conditions.length}</h3>
                {!conditions.length && (
                  <p className="hint">Enter a bound or choose categories to add a filter.</p>
                )}
                {conditions.map((item, i) => (
                  <div key={i} className="row">
                    <button
                      className="spacer"
                      aria-pressed={index === i}
                      onClick={() => choose(item.column, i)}
                    >
                      {writeCondition(item)}
                    </button>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      aria-label={"Remove filter for " + item.column}
                      onClick={() => remove(i)}
                    >
                      <X />
                    </Button>
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}
        {problem && (
          <div className="invalid" role="alert">
            {problem}
          </div>
        )}
        <DialogFooter>
          <Button
            variant="ghost"
            disabled={!!error}
            className="mr-auto"
            onClick={() => {
              if (raw) {
                setDraft(conditions)
                choose(conditions[0]?.column ?? trace ?? "", conditions.length ? 0 : -1)
              } else setDraft(expression)
            }}
          >
            {raw ? "Trace list" : "Expression"}
          </Button>
          <Button variant="outline" disabled={!stored && !expression} onClick={() => commit("")}>
            Remove All Filters
          </Button>
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button disabled={!!problem || !activeLogs.length} onClick={() => commit(expression)}>
            Apply Filter Changes
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
