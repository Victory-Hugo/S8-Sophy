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
import { ArrowDown, ArrowUp } from "lucide-react"
import { TraceSplitter, setTracerUI, usePanelScroll, useTracerUI } from "./TraceLayout"
import { type SortKey, type TraceIndex, typeCode } from "./traceIndex"
import { essLabel, exact, pretty } from "./traceModel"
import {
  beginSelection,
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
            title={sort === key ? (descending ? "Restore file order" : "Sort descending") : "Sort ascending"}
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
  selection: ReturnType<typeof beginSelection>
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
function paint(d: Drag, revert = false) {
  for (const item of d.node.querySelectorAll<HTMLElement>(".sp-param")) {
    const selected = String(
      revert ? d.baseline.has(item.dataset.column!) : d.selection.includes(Number(item.dataset.index), d.end),
    )
    if (item.getAttribute("aria-selected") === selected) continue
    item.setAttribute("aria-selected", selected)
    item.setAttribute("aria-pressed", selected)
  }
}

export function TraceGrid({
  names,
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
  const { ref, onScroll, top, height } = usePanelScroll("parameters", ready, names.length > 100)
  const [first, last] = visibleWindow(names.length, top, height)
  const drag = useRef<Drag | undefined>(undefined)
  const anchor = useRef(selected[0])
  const [lead, setLead] = useState(selected[0])
  const selectedSet = useMemo(() => new Set(selected), [selected])
  const indexOfLead = selectedSet.has(lead) ? names.indexOf(lead) : -1
  const current = indexOfLead >= 0 ? indexOfLead : names.findIndex((n) => selectedSet.has(n))
  useLayoutEffect(() => {
    if (selected.length === 1 && !drag.current) anchor.current = selected[0]
  }, [selected])

  function stop(commit: boolean) {
    const d = drag.current
    if (!d) return
    drag.current = undefined
    cancelAnimationFrame(d.frame)
    delete d.node.dataset.selecting
    if (d.node.hasPointerCapture(d.id)) d.node.releasePointerCapture(d.id)
    if (commit) {
      anchor.current = names[d.selection.start]
      setLead(names[d.end])
      choose(d.selection.commit(d.end))
    } else paint(d, true)
  }
  useEffect(() => {
    const abort = () => stop(false)
    window.addEventListener("blur", abort)
    return () => {
      window.removeEventListener("blur", abort)
      abort()
    }
  }, [])
  useLayoutEffect(() => {
    if (drag.current) paint(drag.current)
  })

  function refresh(d: Drag) {
    const end = rowUnderPointer(d.y, d.scroll, d.height, names.length)
    if (end === d.end) return
    d.end = end
    paint(d)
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
    drag.current = {
      id: e.pointerId,
      node,
      selection,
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
    node.focus({ preventScroll: true })
    node.setPointerCapture(e.pointerId)
    node.dataset.selecting = "true"
    paint(drag.current)
  }
  function move(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current
    if (!d || d.id !== e.pointerId) return
    if (!d.moved && Math.abs(e.clientY - d.startY) < 2) return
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
    if (next * rowHeight < node.scrollTop) node.scrollTop = next * rowHeight
    else if (bottom > node.scrollTop + node.clientHeight) node.scrollTop = bottom - node.clientHeight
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
      onLostPointerCapture={() => stop(false)}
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
