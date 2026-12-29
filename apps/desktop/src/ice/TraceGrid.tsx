import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react"
import { flushSync } from "react-dom"
import { ArrowDown, ArrowUp } from "lucide-react"
import { get, useApp } from "@/lib/store"
import { TraceSplitter, setTracerUI, tableFocus, usePanelScroll, useTracerUI } from "./TraceLayout"
import { type SortKey, type TraceIndex, typeCode } from "./traceIndex"
import { essLabel, exact, pretty } from "./traceModel"
import {
  beginSelection,
  centeredRow,
  edgeScroll,
  headerHeight,
  keyboardIndex,
  rowHeight,
  rowUnderPointer,
  visibleWindow,
  type Modifiers,
} from "./traceSelection"

const fields = [
  ["statistic", "Statistic", 86],
  ["mean", "Mean", 48],
  ["ess", "ESS", 38],
  ["kind", "Type", 34],
] as const

const TableHead = memo(function TableHead() {
  const sort = useTracerUI((s) => s.sort)
  const multi = useApp((s) => s.w.logs).filter((log) => log.enabled).length > 1
  const descending = useTracerUI((s) => s.descending)
  function order(field: SortKey) {
    setTracerUI({
      sort: field === sort && descending ? undefined : field,
      descending: field === sort && !descending,
    })
  }
  return (
    <div className="tracer-grid-header" style={{ height: headerHeight }}>
      {fields.map(([key, label, min]) => (
        <div key={key} id={"tracer-field-" + key}>
          <button
            type="button"
            aria-label={"Sort by " + label}
            title={[
              multi && key === "mean"
                ? "Mean across enabled files"
                : multi && key === "ess"
                  ? "Sum of per-file ESS"
                  : "",
              sort === key ? (descending ? "Restore file order" : "Sort descending") : "Sort ascending",
            ]
              .filter(Boolean)
              .join(" · ")}
            data-order={sort === key ? (descending ? "descending" : "ascending") : undefined}
            onClick={() => order(key)}
          >
            {label}
            {sort === key ? descending ? <ArrowDown /> : <ArrowUp /> : null}
          </button>
          <TraceSplitter
            name={key}
            target={"tracer-field-" + key}
            min={min}
            max={key === "statistic" ? 1280 : 320}
            label={label + " column width"}
          />
        </div>
      ))}
    </div>
  )
})

export const TraceName = memo(function TraceName({ name }: { name: string }) {
  const suffix = /([._]?\d+|\[\d+\])$/.exec(name)?.[0]
  return (
    <span className="tracer-name" title={name}>
      <span className="sp-ellipsis">{suffix ? name.slice(0, -suffix.length) : name}</span>
      {suffix && <span>{suffix}</span>}
    </span>
  )
})

function meanLabel(value: number | null | undefined) {
  const label = pretty(value)
  if (value == null || label.length <= 9) return label
  return value.toExponential(3).replace("e+", "e")
}

const ParameterRow = memo(function ParameterRow({
  name,
  index,
  total,
  row,
  selected,
  loading,
}: {
  name: string
  index: number
  total: number
  row?: TraceIndex
  selected: boolean
  loading: boolean
}) {
  const ess = row?.ess ?? null
  const title = [row?.ess_method, row?.ess_reason, ess == null ? "" : "ESS " + exact(ess)]
    .filter(Boolean)
    .join(" · ")
  return (
    <button
      type="button"
      role="option"
      id={"tracer-row-" + index}
      className="sp-param"
      data-column={name}
      data-index={index}
      aria-label={name}
      aria-selected={selected}
      aria-pressed={selected}
      aria-setsize={total}
      aria-posinset={index + 1}
      tabIndex={-1}
      style={{ height: rowHeight }}
    >
      <TraceName name={name} />
      <span className="sp-ellipsis" data-mean={row?.mean ?? undefined} title={exact(row?.mean)}>
        {loading ? "…" : meanLabel(row?.mean)}
      </span>
      <span
        className="sp-param-value sp-ellipsis"
        data-ess={ess ?? undefined}
        data-level={ess == null ? undefined : ess < 100 ? "critical" : ess < 200 ? "low" : undefined}
        title={title}
      >
        {loading ? "…" : essLabel(ess)}
      </span>
      <span title={row?.kind}>{typeCode(row?.kind)}</span>
    </button>
  )
})

interface Drag {
  id: number
  node: HTMLDivElement
  capture: HTMLElement
  painted: boolean
  rows: NodeListOf<HTMLElement>
  selection: ReturnType<typeof beginSelection>
  names: string[]
  baseline: Set<string>
  startY: number
  y: number
  top: number
  height: number
  scroll: number
  end: number
  frame: number
  previous: number
  moved: boolean
}

// Write only to mounted row highlights during pointer capture. The table body
// can virtualize as it scrolls while the analysis and toolbar remain untouched.
function paint(d: Drag, revert = false, previous?: number) {
  const rows = d.rows
  if (!rows.length) return
  const first = Number(rows[0].dataset.index)
  const last = first + rows.length - 1
  // A fixed anchor means a pointer move can only affect rows between
  // the old and new lead, even after the pointer reverses direction.
  const lo = previous == null ? first : Math.max(first, Math.min(previous, d.end))
  const hi = previous == null ? last : Math.min(last, Math.max(previous, d.end))
  for (let index = lo; index <= hi; index++) {
    const item = rows[index - first]
    const selected = String(revert ? d.baseline.has(d.names[index]) : d.selection.includes(index, d.end))
    if (item.getAttribute("aria-selected") === selected) continue
    item.setAttribute("aria-selected", selected)
    item.setAttribute("aria-pressed", selected)
  }
}

export function TraceGrid({
  names: available,
  index,
  selected,
  loading,
  ready,
  choose,
  children,
}: {
  names: string[]
  index: Map<string, TraceIndex>
  selected: string[]
  loading: boolean
  ready: boolean
  choose: (names: string[]) => void
  children: ReactNode
}) {
  // A late ESS index can reorder the table between pointerdown and
  // pointerup. Freeze display order until the gesture has finished.
  const drag = useRef<Drag | undefined>(undefined)
  const queued = useRef<{ finish: () => void; cancel: () => void } | undefined>(undefined)
  const [, syncOrder] = useState(0)
  const names = drag.current?.names ?? available
  const { ref, onScroll, top, height, moveTo } = usePanelScroll("parameters", ready, names.length > 100)
  const [first, last] = visibleWindow(names.length, top, height)
  const narrowed = useTracerUI((s) => (s.query ? 1 : 0) | (s.filter ? 2 : 0))
  const before = useRef(narrowed)
  const anchor = useRef(tableFocus.parameter ?? selected[0])
  const [lead, setLead] = useState(tableFocus.lead ?? selected[0])
  const selectedSet = useMemo(() => new Set(selected), [selected])
  const current = useMemo(() => {
    const indexOfLead = selectedSet.has(lead) ? names.indexOf(lead) : -1
    return indexOfLead >= 0 ? indexOfLead : names.findIndex((n) => selectedSet.has(n))
  }, [lead, selectedSet, names])
  useLayoutEffect(() => {
    if (selected.length === 1 && !drag.current) anchor.current = selected[0]
    // The selected row may be thousands of positions away from the single
    // result shown by a search. Restore that row on clearing, without
    // overriding the user's ordinary scrolling when switching tabs/tools.
    if (before.current & ~narrowed && current >= 0 && ref.current) {
      moveTo(centeredRow(current, ref.current.clientHeight))
    }
    before.current = narrowed
    tableFocus.parameter = anchor.current
    tableFocus.lead = lead
  }, [selected, current, narrowed, moveTo, ref, lead])

  function stop(commit: boolean) {
    const d = drag.current
    if (!d) return
    drag.current = undefined
    cancelAnimationFrame(d.frame)
    delete d.node.dataset.selecting
    if (d.capture.hasPointerCapture(d.id)) d.capture.releasePointerCapture(d.id)
    if (d.names !== available && d.node.isConnected) syncOrder((n) => n + 1)
    if (commit) {
      const apply = () => {
        anchor.current = d.names[d.selection.start]
        setLead(d.names[d.end])
        choose(d.selection.commit(d.end))
      }
      if (d.painted || d.moved) {
        apply()
        return
      }
      // A fast tap may arrive entirely between paints. Let the local row
      // highlight reach the display before replacing the chart. A subsequent
      // input must still see the committed anchor, selection and export task.
      const before = get().w
      let timer = 0
      const frame = requestAnimationFrame(() => {
        timer = window.setTimeout(finish, 0)
      })
      const fallback = window.setTimeout(finish, 75)
      function cancel() {
        cancelAnimationFrame(frame)
        window.clearTimeout(timer)
        window.clearTimeout(fallback)
        queued.current = undefined
      }
      function finish() {
        if (queued.current?.finish !== finish) return
        cancel()
        const active = get().w
        if (
          active.screen === before.screen &&
          active.logs === before.logs &&
          active.selected === before.selected
        ) {
          apply()
        }
      }
      queued.current = { finish, cancel }
    } else paint(d, true)
  }
  useEffect(() => {
    const abort = () => stop(false)
    const flush = () => {
      const pending = queued.current
      if (pending) flushSync(pending.finish)
    }
    window.addEventListener("pointerdown", flush, true)
    window.addEventListener("keydown", flush, true)
    window.addEventListener("blur", abort)
    return () => {
      window.removeEventListener("pointerdown", flush, true)
      window.removeEventListener("keydown", flush, true)
      window.removeEventListener("blur", abort)
      queued.current?.cancel()
      abort()
    }
  }, [])
  useLayoutEffect(() => {
    const d = drag.current
    if (!d) return
    d.rows = d.node.querySelectorAll<HTMLElement>(".sp-param")
    paint(d)
  }, [first, last, names, selectedSet])

  function refresh(d: Drag) {
    const end = rowUnderPointer(d.y, d.scroll, d.height, names.length)
    if (end === d.end) return
    const previous = d.end
    d.end = end
    paint(d, false, previous)
  }
  function tick(d: Drag, time: number) {
    d.frame = 0
    if (drag.current !== d) return
    const speed = edgeScroll(d.y, d.height)
    if (!speed) return
    const ms = Math.min(48, Math.max(8, time - d.previous))
    d.previous = time
    d.node.scrollTop += Math.sign(speed) * Math.max(1, Math.round((Math.abs(speed) * ms) / 1000))
    const scroll = d.node.scrollTop
    if (scroll === d.scroll) return
    d.scroll = scroll
    refresh(d)
    d.frame = requestAnimationFrame((t) => tick(d, t))
  }
  function down(e: PointerEvent<HTMLDivElement>) {
    if (e.button !== 0 || e.isPrimary === false || drag.current) return
    const row = (e.target as Element).closest<HTMLElement>(".sp-param")
    if (!row) return
    e.preventDefault()
    const node = e.currentTarget
    const i = Number(row.dataset.index)
    const top = node.getBoundingClientRect().top
    const selection = beginSelection(names, i, anchor.current, selectedSet, e)
    const gesture: Drag = {
      id: e.pointerId,
      node,
      capture: row,
      painted: false,
      rows: node.querySelectorAll<HTMLElement>(".sp-param"),
      selection,
      names,
      baseline: selectedSet,
      startY: e.clientY,
      y: e.clientY - top,
      top,
      scroll: node.scrollTop,
      height: node.clientHeight,
      end: i,
      frame: 0,
      previous: 0,
      moved: false,
    }
    drag.current = gesture
    node.focus({ preventScroll: true })
    // WebKitGTK invalidates the entire work surface if the list takes
    // capture immediately. A real drag transfers capture to the stable list
    // before autoscroll can recycle the row that received the press.
    row.setPointerCapture(e.pointerId)
    node.dataset.selecting = "true"
    paint(gesture)
    requestAnimationFrame(() => {
      gesture.painted = true
    })
  }
  function move(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current
    if (!d || d.id !== e.pointerId) return
    if (!d.moved && Math.abs(e.clientY - d.startY) < 2) return
    if (!d.moved && e.type === "pointermove") {
      d.node.setPointerCapture(d.id)
      d.capture = d.node
    }
    d.moved = true
    d.y = e.clientY - d.top
    refresh(d)
    if (!d.frame && edgeScroll(d.y, d.height)) {
      d.previous = performance.now()
      d.frame = requestAnimationFrame((t) => tick(d, t))
    }
  }

  function select(index: number, keys: Modifiers) {
    const selection = beginSelection(names, index, anchor.current, selectedSet, keys)
    anchor.current = names[selection.start]
    setLead(names[index])
    choose(selection.commit(index))
  }

  function key(e: KeyboardEvent<HTMLDivElement>) {
    const node = e.currentTarget
    if (e.target !== node && !(e.target as Element).closest(".sp-param")) return
    if (drag.current) {
      if (e.key === "Escape") {
        e.preventDefault()
        e.stopPropagation()
        stop(false)
      }
      return
    }
    if (!names.length) return
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      e.preventDefault()
      anchor.current = names[0]
      if (current < 0) setLead(names[0])
      choose(names)
      return
    }
    const page = Math.floor((node.clientHeight - headerHeight) / rowHeight)
    const next =
      e.key === " " || e.key === "Enter"
        ? Math.max(0, current)
        : keyboardIndex(e.key, current, names.length, page)
    if (next == null) return
    e.preventDefault()
    const bottom = (next + 1) * rowHeight + headerHeight
    if (next * rowHeight < node.scrollTop) moveTo(next * rowHeight)
    else if (bottom > node.scrollTop + node.clientHeight) moveTo(bottom - node.clientHeight)
    select(next, e)
  }
  return (
    <div
      className="sp-param-list"
      id="parameterList"
      ref={ref}
      data-testid="parameters"
      tabIndex={0}
      role="listbox"
      aria-multiselectable="true"
      aria-label="Traces"
      aria-busy={!ready && loading}
      aria-activedescendant={current >= first && current < last ? "tracer-row-" + current : undefined}
      onKeyDown={key}
      onScroll={(e) => {
        onScroll(e)
        if (drag.current) {
          drag.current.scroll = e.currentTarget.scrollTop
          refresh(drag.current)
        }
      }}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={(e) => {
        if (drag.current?.id !== e.pointerId) return
        move(e)
        stop(true)
      }}
      onPointerCancel={() => stop(false)}
      onLostPointerCapture={(e) => {
        if (e.target !== e.currentTarget && e.currentTarget.hasPointerCapture(e.pointerId)) return
        if (drag.current?.id === e.pointerId) stop(false)
      }}
      onClick={(e) => {
        // Keyboard and assistive activation have no pointer sequence.
        if (e.detail || drag.current) return
        const row = (e.target as Element).closest<HTMLElement>(".sp-param")
        if (row) select(Number(row.dataset.index), e)
      }}
    >
      <div className="tracer-grid-body">
        <TableHead />
        {first > 0 && <div aria-hidden="true" style={{ height: first * rowHeight }} />}
        {names.slice(first, last).map((name, offset) => (
          <ParameterRow
            key={name}
            name={name}
            index={first + offset}
            total={names.length}
            row={index.get(name)}
            selected={selectedSet.has(name)}
            loading={loading}
          />
        ))}
        {last < names.length && (
          <div aria-hidden="true" style={{ height: (names.length - last) * rowHeight }} />
        )}
      </div>
      {children}
    </div>
  )
}
