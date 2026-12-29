import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react"
import { ListFilter, RotateCcw, Search, X } from "lucide-react"
import { Stepper } from "@/components/Common"
import { ColumnStatus } from "@/components/ColumnStatus"
import { useColumns } from "@/lib/hooks"
import { useApp, change, get } from "@/lib/store"
import { amendOption } from "@/lib/workspace"
import { useEssIndex } from "./useEssIndex"
import { TraceDialog } from "./TraceDialog"
import { exact, parameterName, pretty, essLabel } from "./traceModel"

export function TraceParameters({ compact, toggle }: { compact: boolean; toggle: (open: boolean) => void }) {
  const [search, setSearch] = useState("")
  const [offset, setOffset] = useState(0)
  const [filter, setFilter] = useState(false)
  const [criterion, setCriterion] = useState("available")
  const [threshold, setThreshold] = useState("")
  const selected = useApp((s) => s.w.selected[0])
  const query = useColumns(search, offset)
  const { names, indexes, total, pageSize, status, token } = query
  const ess = useEssIndex(names)
  const list = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const selectedOffset = useRef(0)
  const queued = useRef<symbol>(null)
  const pageFocus = useRef<"first" | "last" | null>(null)

  const data = useMemo(() => {
    const byName = new Map(ess.rows.map((row) => [row.column, row]))
    return names.map((name, i) => {
      const row = byName.get(name)
      const score = typeof row?.ess === "number" ? row.ess : null
      const notes = [name, row?.ess_method, row?.ess_reason, score == null ? "" : "ESS " + exact(score)]
        .filter(Boolean)
        .join(" · ")
      const index = indexes?.[i] ?? offset + i
      return { name, index, score, notes }
    })
  }, [names, ess.rows, indexes, offset])
  const hasThreshold = threshold.trim() !== "" && Number.isFinite(+threshold) && +threshold >= 0
  const canFilter = filter && !ess.loading && !ess.error && (criterion !== "below" || hasThreshold)
  const visible = canFilter
    ? data.filter(({ score }) =>
        criterion === "missing"
          ? score == null
          : criterion === "below"
            ? score != null && score < Number(threshold)
            : score != null,
      )
    : data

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

  useEffect(() => {
    if (!selected) {
      selectedOffset.current = 0
      setOffset(0)
    }
  }, [selected])
  useEffect(() => {
    if (status === "ready" && offset > 0 && offset >= total) setOffset(0)
  }, [status, offset, total])
  useLayoutEffect(() => {
    const el = list.current
    if (!el || status !== "ready") return
    const current = el.querySelector<HTMLButtonElement>('[aria-pressed="true"]')
    if (current) {
      const item = data.find((p) => p.name === selected)
      if (item) selectedOffset.current = Math.floor(item.index / pageSize) * pageSize
      const top = current.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop
      if (top < el.scrollTop || top + current.offsetHeight > el.scrollTop + el.clientHeight)
        el.scrollTop = Math.max(0, top - (el.clientHeight - current.offsetHeight) / 2)
    } else el.scrollTop = 0
    if (pageFocus.current) {
      const row = pageFocus.current === "first" ? el.firstElementChild : el.lastElementChild
      if (row instanceof HTMLButtonElement) row.focus()
      pageFocus.current = null
    }
  }, [token, status, selected, compact, canFilter, criterion, threshold])

  function choose(p: (typeof data)[number]) {
    const { w } = get()
    selectedOffset.current = Math.floor(p.index / pageSize) * pageSize
    change({
      selected: [p.name],
      ...(w.options.trace?.tag ? { options: amendOption(w, "trace", "tag", "") } : {}),
    })
    if (compact) toggle(false)
  }
  useEffect(() => {
    if (!query.loading && queued.current) {
      if (queued.current === token && visible.length) choose(visible[0])
      queued.current = null
    }
  }, [query.loading, token])
  function searchFor(value: string) {
    setSearch(value)
    setOffset(value ? 0 : selectedOffset.current)
  }
  function keyboard(e: KeyboardEvent<HTMLDivElement>) {
    const typing = e.target === input.current
    if (e.key === "Escape" && search) {
      e.preventDefault()
      e.stopPropagation()
      searchFor("")
      input.current?.focus()
      return
    }
    if (typing && e.key === "Enter") {
      e.preventDefault()
      if (query.loading) queued.current = token
      else if (visible.length) choose(visible[0])
      return
    }
    const buttons = Array.from(list.current?.querySelectorAll<HTMLButtonElement>(".sp-param") ?? [])
    const i = buttons.indexOf(e.target as HTMLButtonElement)
    if (i < 0 && !typing) return
    if (!typing && (e.key === "Home" || e.key === "End")) {
      e.preventDefault()
      buttons[e.key === "Home" ? 0 : buttons.length - 1]?.focus()
      return
    }
    if (!["ArrowUp", "ArrowDown", "PageUp", "PageDown"].includes(e.key)) return
    e.preventDefault()
    const down = e.key.endsWith("Down")
    const next = down ? i + 1 : i < 0 ? buttons.length - 1 : i - 1
    if (e.key.startsWith("Arrow") && buttons[next]) buttons[next].focus()
    else if (down ? offset + pageSize < total : offset > 0) {
      pageFocus.current = down ? "first" : "last"
      setOffset(offset + (down ? 1 : -1) * pageSize)
    }
  }
  const focus = visible.some((p) => p.name === selected) ? selected : visible[0]?.name
  const content = (
    <div className="ice-params" onKeyDown={keyboard}>
      <div className="sp-row sp-between">
        <h2>{compact ? "Log columns" : "Parameters"}</h2>
        <button
          id="filter"
          className="sp-neutral-btn"
          aria-label="Filter by ESS"
          title="Filter this page by ESS"
          aria-pressed={filter}
          onClick={() => setFilter(!filter)}
        >
          <ListFilter className="sp-icon" />
        </button>
      </div>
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
      {filter && (
        <div className="ice-filter">
          <select
            className="sp-field"
            aria-label="Filter this page"
            value={criterion}
            onChange={(e) => setCriterion(e.target.value)}
          >
            <option value="available">ESS available</option>
            <option value="missing">ESS unavailable</option>
            <option value="below">ESS below…</option>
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
              onChange={(e) => setThreshold(e.target.value)}
            />
          )}
        </div>
      )}
      <div className="sp-row sp-between sp-muted sp-param-head">
        <span>Name</span>
        <span title="Sum of per-chain classic ESS">ESS</span>
      </div>
      <div
        className="sp-param-list"
        data-empty={!visible.length}
        data-testid="parameters"
        id="parameterList"
        aria-busy={query.loading}
        ref={list}
      >
        {visible.map(({ name, score, notes, index }) => (
          <button
            key={name}
            className="sp-param"
            aria-label={name}
            aria-pressed={selected === name}
            data-column={name}
            tabIndex={name === focus ? 0 : -1}
            title={notes}
            onClick={() => choose({ name, score, notes, index })}
          >
            <span className="sp-ellipsis">{parameterName(name)}</span>
            <span className="sp-param-value" data-ess={score == null ? undefined : String(score)}>
              {ess.loading ? "…" : essLabel(score)}
            </span>
          </button>
        ))}
        <ColumnStatus query={query} />
        {status === "ready" && !visible.length && (
          <p className="sp-hint">{canFilter ? "No match on this page" : "No matching parameters"}</p>
        )}
        {status === "idle" && <p className="sp-hint">Select a log to list its parameters.</p>}
      </div>
      <Stepper
        jumpLabel="Parameter page"
        page={Math.floor(offset / pageSize)}
        pages={Math.ceil(total / pageSize)}
        setPage={(i) => setOffset(i * pageSize)}
      />
      <div id="count" className="sp-param-foot sp-muted sp-row sp-between">
        {ess.loading ? (
          <>
            <span>Reading ESS…</span>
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
        ) : canFilter ? (
          <span>
            {visible.length} of {names.length} on this page
          </span>
        ) : (
          <span>
            {pretty(total)} {total === 1 ? "parameter" : "parameters"}
            {query.delphy ? " · Delphy" : ""}
          </span>
        )}
      </div>
    </div>
  )
  return (
    <>
      <aside className="sp-card sp-params" id="params" aria-label="Parameters">
        {!compact && content}
      </aside>
      {compact && (
        <TraceDialog title="Parameters" small close={() => toggle(false)}>
          {content}
        </TraceDialog>
      )}
    </>
  )
}
