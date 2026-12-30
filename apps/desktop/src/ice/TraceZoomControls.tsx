import { useRef, useState, type PointerEvent } from "react"
import { ChevronDown, RotateCcw } from "lucide-react"
import { change, setOption, useApp } from "@/lib/store"
import { setTracerUI, useTracerUI } from "./TraceLayout"
import { brushRange, validRange, type StateRange } from "./traceZoom"
import type { Snapshot } from "./traceModel"

function RangeForm({ snapshot, close }: { snapshot: Snapshot; close: () => void }) {
  const range = useApp((s) => s.w.tracerRange)
  const [from, start] = useState(range?.[0] ?? snapshot.stateMin)
  const [to, end] = useState(range?.[1] ?? snapshot.stateMax)
  const valid = validRange([from, to], snapshot.stateMin, snapshot.stateMax)
  return (
    <form
      className="tracer-range"
      onSubmit={(e) => {
        e.preventDefault()
        if (valid) {
          close()
          change({ tracerRange: [from, to] })
        }
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation()
          close()
        }
      }}
    >
      <label>
        From{" "}
        <input
          type="text"
          inputMode="numeric"
          className="sp-field"
          aria-label="First state"
          value={from}
          onChange={(e) => start(e.target.value.trim())}
        />
      </label>
      <label>
        To{" "}
        <input
          type="text"
          inputMode="numeric"
          className="sp-field"
          aria-label="Last state"
          value={to}
          onChange={(e) => end(e.target.value.trim())}
        />
      </label>
      <button className="ice-text-button" disabled={!valid}>
        Zoom
      </button>
      <span className={valid ? "sp-muted" : "sp-warning"}>
        {snapshot.stateMin} – {snapshot.stateMax}
      </span>
    </form>
  )
}

export function TraceTools({ snapshot }: { snapshot?: Snapshot }) {
  const overlay = useTracerUI((s) => s.overlay)
  const showBurn = useApp((s) => s.w.options.trace?.["hide-burnin"] !== "true")
  const range = useApp((s) => s.w.tracerRange)
  const [edit, setEdit] = useState(false)
  return (
    <>
      <div className="tracer-trace-controls">
        <label>
          <select
            aria-label="Chain layout"
            className="sp-field"
            value={overlay ? "overlay" : "rows"}
            onChange={(e) => setTracerUI({ overlay: e.target.value === "overlay" })}
          >
            <option value="rows">Rows</option>
            <option value="overlay">Overlay</option>
          </select>
        </label>
        <label>
          <input
            type="checkbox"
            checked={showBurn}
            onChange={(e) => setOption(e.target.checked ? "display-burnin" : "hide-burnin", "true")}
          />{" "}
          Show Burn-in
        </label>
        <button
          className="ice-text-button"
          disabled={!snapshot}
          aria-expanded={edit}
          onClick={() => setEdit(!edit)}
          title={range ? range.join(" – ") : "Type integer states or drag across a trace to zoom"}
        >
          <span className="sp-ellipsis">{range ? range[0] + " – " + range[1] : "State range"}</span>{" "}
          <ChevronDown className="sp-icon" />
        </button>
        {range ? (
          <button
            className="sp-neutral-btn"
            aria-label="Reset zoom"
            title="Reset zoom"
            onClick={() => {
              setEdit(false)
              change({ tracerRange: undefined })
            }}
          >
            <RotateCcw className="sp-icon" />
          </button>
        ) : (
          <span className="sp-hint">Drag to zoom</span>
        )}
      </div>
      {snapshot && edit && (
        <RangeForm key={range?.join(",")} snapshot={snapshot} close={() => setEdit(false)} />
      )}
    </>
  )
}

interface Brush {
  id: number
  origin: number
  start: number
  span: number
  left: number
  node: HTMLDivElement
}
export function useTraceBrush(range: StateRange, left: number, span: number) {
  const drag = useRef<Brush | undefined>(undefined)
  const overlay = useRef<HTMLDivElement>(null)
  function cancel() {
    const d = drag.current
    drag.current = undefined
    if (overlay.current) overlay.current.hidden = true
    if (d?.node.hasPointerCapture(d.id)) d.node.releasePointerCapture(d.id)
  }
  function move(e: PointerEvent<HTMLDivElement>) {
    const d = drag.current
    if (!d || e.pointerId !== d.id || !overlay.current) return
    const end = Math.max(0, Math.min(d.span, e.clientX - d.origin))
    const width = Math.abs(end - d.start)
    const bar = overlay.current
    bar.hidden = width < 4
    bar.style.left = d.left + Math.min(d.start, end) + "px"
    bar.style.width = width + "px"
    return end
  }
  return {
    overlay,
    events: {
      onPointerDown(e: PointerEvent<HTMLDivElement>) {
        if (e.button !== 0 || e.isPrimary === false || drag.current || !(e.target as Element).closest("svg"))
          return
        const node = e.currentTarget
        const origin = node.getBoundingClientRect().left + left
        const start = e.clientX - origin
        if (start < 0 || start > span) return
        drag.current = { id: e.pointerId, origin, start, span, left, node }
        node.setPointerCapture(e.pointerId)
      },
      onPointerMove: move,
      onPointerUp(e: PointerEvent<HTMLDivElement>) {
        const d = drag.current
        const end = move(e)
        if (!d || end == null) return
        cancel()
        const next = brushRange(range[0], range[1], d.start, end, d.span)
        if (next) change({ tracerRange: next })
      },
      onPointerCancel: cancel,
      onLostPointerCapture: cancel,
      onDoubleClick() {
        cancel()
        change({ tracerRange: undefined })
      },
    },
  }
}
