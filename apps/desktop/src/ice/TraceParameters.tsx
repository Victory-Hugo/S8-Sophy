import { useEffect, useMemo, useRef, type CSSProperties } from "react"
import { ListFilter, RotateCcw, Search, X } from "lucide-react"
import { ColumnStatus } from "@/components/ColumnStatus"
import { useTraceColumns } from "@/lib/hooks"
import { change, get, useApp } from "@/lib/store"
import { amendOption } from "@/lib/workspace"
import { TraceDialog } from "./TraceDialog"
import { TraceFiles } from "./TraceFiles"
import { TraceGrid } from "./TraceGrid"
import { clearScroll, setTracerUI, TraceSplitter, useTracerUI } from "./TraceLayout"
import { indexByColumn, tableNames } from "./traceIndex"
import { pretty } from "./traceModel"
import { useEssIndex } from "./useEssIndex"

export function useTraceTable() {
  const query = useTraceColumns()
  const ess = useEssIndex(query.names)
  const index = useMemo(() => indexByColumn(ess.rows), [ess.rows])
  return { query, ess, index }
}

function choose(names: string[]) {
  const { w } = get()
  if (w.selected.length === names.length && names.every((v, i) => v === w.selected[i])) return
  change({
    selected: names,
    tracerCleared: !names.length,
    tracerOffset: 0,
    ...(w.options.trace?.tag ? { options: amendOption(w, "trace", "tag", "") } : {}),
  })
}

export function TraceParameters({
  table,
  compact,
  toggle,
}: {
  table: ReturnType<typeof useTraceTable>
  compact: boolean
  toggle: (open: boolean) => void
}) {
  const { query, ess, index } = table
  const search = useTracerUI((s) => s.query)
  const filter = useTracerUI((s) => s.filter)
  const criterion = useTracerUI((s) => s.criterion)
  const threshold = useTracerUI((s) => s.threshold)
  const sort = useTracerUI((s) => s.sort)
  const descending = useTracerUI((s) => s.descending)
  const selected = useApp((s) => s.w.selected)
  const fileCount = useApp((s) => s.w.logs.length)
  const initialFileHeight = Math.min(266, 60 + 25 * (fileCount > 1 ? fileCount + 1 : fileCount))
  const input = useRef<HTMLInputElement>(null)
  const queued = useRef<symbol | null>(null)
  const hasThreshold = threshold.trim() !== "" && Number.isFinite(+threshold) && +threshold >= 0
  const canFilter = filter && !ess.loading && !ess.error && (criterion !== "below" || hasThreshold)
  const visible = useMemo(
    () =>
      tableNames(query.names, index, search, sort, descending, canFilter ? criterion : undefined, +threshold),
    [query.names, index, search, sort, descending, canFilter, criterion, threshold],
  )
  const chains = index.values().next().value?.chains
  function searchFor(value: string) {
    clearScroll("parameters")
    document.getElementById("parameterList")?.scrollTo(0, 0)
    setTracerUI({ query: value })
  }
  useEffect(() => {
    if (!query.loading && queued.current) {
      if (queued.current === query.token && visible.length) {
        choose([visible[0]])
        if (compact) toggle(false)
      }
      queued.current = null
    }
  }, [query.loading, query.token, visible, compact, toggle])

  useEffect(() => {
    const matcher = window.matchMedia("(min-width: 1040px)")
    const resize = () => {
      if (matcher.matches) toggle(false)
    }
    function shortcut(e: globalThis.KeyboardEvent) {
      if (!((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") || get().modal) return
      if (document.querySelector("dialog[open], [role=dialog]") && !compact) return
      e.preventDefault()
      if (!matcher.matches && !compact) toggle(true)
      else {
        input.current?.focus()
        input.current?.select()
      }
    }
    matcher.addEventListener("change", resize)
    window.addEventListener("keydown", shortcut)
    return () => {
      matcher.removeEventListener("change", resize)
      window.removeEventListener("keydown", shortcut)
    }
  }, [compact, toggle])

  const content = (
    <div
      className="ice-params"
      style={{ "--tracer-initial-files": initialFileHeight + "px" } as CSSProperties}
    >
      <TraceFiles chains={chains} />
      <TraceSplitter name="files" target="tracer-files" min={92} max={0.57} label="Trace Files height" />
      <section className="tracer-parameters">
        <div className="sp-row sp-between">
          <h2>Traces</h2>
          <div className="sp-search">
            <Search className="sp-icon" />
            <input
              ref={input}
              type="search"
              aria-label="Find parameter"
              placeholder="Find parameter"
              id="find"
              className="sp-field"
              value={search}
              onChange={(e) => searchFor(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && search) {
                  e.preventDefault()
                  e.stopPropagation()
                  searchFor("")
                  return
                }
                if (e.key === "Enter") {
                  e.preventDefault()
                  if (query.loading) queued.current = query.token
                  else if (visible.length) {
                    choose([visible[0]])
                    if (compact) toggle(false)
                  }
                }
                if (visible.length && ["ArrowDown", "ArrowUp"].includes(e.key)) {
                  e.preventDefault()
                  const node = document.getElementById("parameterList")
                  node?.focus({ preventScroll: true })
                  if (node) node.scrollTop = e.key === "ArrowDown" ? 0 : node.scrollHeight
                  choose([visible[e.key === "ArrowDown" ? 0 : visible.length - 1]])
                }
              }}
            />
            {!!search && (
              <button
                className="sp-neutral-btn"
                aria-label="Clear search"
                title="Clear search"
                onClick={() => {
                  searchFor("")
                  input.current?.focus()
                }}
              >
                <X className="sp-icon" />
              </button>
            )}
          </div>
          <button
            id="filter"
            className="sp-neutral-btn"
            aria-label="Filter by ESS"
            title="Filter by ESS"
            aria-pressed={filter}
            onClick={() => setTracerUI({ filter: !filter })}
          >
            <ListFilter className="sp-icon" />
          </button>
        </div>
        {filter && (
          <div className="ice-filter">
            <select
              className="sp-field"
              aria-label="ESS filter"
              value={criterion}
              onChange={(e) => setTracerUI({ criterion: e.target.value as typeof criterion })}
            >
              <option value="below">ESS below…</option>
              <option value="available">ESS available</option>
              <option value="missing">ESS unavailable</option>
            </select>
            {criterion === "below" && (
              <input
                type="number"
                min={0}
                className="sp-field"
                placeholder="ESS threshold"
                aria-label="ESS threshold"
                aria-invalid={!!threshold && !hasThreshold}
                value={threshold}
                onChange={(e) => setTracerUI({ threshold: e.target.value })}
              />
            )}
          </div>
        )}
        <TraceGrid
          names={visible}
          index={index}
          selected={selected}
          ready={query.status === "ready"}
          loading={ess.loading}
          choose={choose}
        >
          <ColumnStatus query={query} />
          {query.status === "ready" && !visible.length && <p className="sp-hint">No matching parameters</p>}
          {query.status === "idle" && <p className="sp-hint">Select a log to list its parameters.</p>}
        </TraceGrid>
        <div id="count" className="sp-param-foot sp-muted sp-row sp-between">
          {ess.loading ? (
            <>
              <span>Reading estimates…</span>
              <button
                className="sp-neutral-btn"
                aria-label="Cancel ESS index"
                title="Cancel ESS index"
                onClick={ess.cancel}
              >
                <X className="sp-icon" />
              </button>
            </>
          ) : ess.error ? (
            <>
              <span className="sp-warning ice-index-error" title={ess.error}>
                {ess.error}
              </span>
              <button
                className="sp-neutral-btn"
                aria-label="Retry ESS index"
                title="Retry ESS index"
                onClick={ess.retry}
              >
                <RotateCcw className="sp-icon" />
              </button>
            </>
          ) : (
            <>
              <span>
                {visible.length !== query.total ? pretty(visible.length) + " of " : ""}
                {pretty(query.total)} {query.total === 1 ? "parameter" : "parameters"}
                {query.delphy ? " · Delphy" : ""}
              </span>
              <span title="Drag to select a range. Shift extends, Ctrl or Command toggles.">
                {selected.length} selected
              </span>
            </>
          )}
        </div>
      </section>
    </div>
  )
  return (
    <>
      <aside className="sp-card sp-params" id="params" aria-label="Trace Files and Traces">
        {!compact && content}
      </aside>
      {compact && (
        <TraceDialog title="Trace Files and Traces" small close={() => toggle(false)}>
          {content}
        </TraceDialog>
      )}
    </>
  )
}
