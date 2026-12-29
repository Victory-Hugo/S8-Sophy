import {
  Activity,
  ChartScatter,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChartSpline,
  Sigma,
} from "lucide-react"
import { change, get, update, useApp } from "@/lib/store"
import type { Workspace } from "@/lib/workspace"
import type { pageColumns } from "./traceLayers"

const tabs = [
  ["estimates", "Estimates", Sigma],
  ["marginal", "Marginal Density", ChartSpline],
  ["joint", "Joint-Marginal", ChartScatter],
  ["trace", "Trace", Activity],
] as const

export type TraceTab = NonNullable<Workspace["tracerTab"]>
function select(tab: TraceTab) {
  const w = get().w
  const step = tab === "joint" ? 16 : 8
  change({ tracerTab: tab, tracerOffset: Math.floor((w.tracerOffset ?? 0) / step) * step })
}
export function TraceTabs({ tab }: { tab: TraceTab }) {
  return (
    <div className="tracer-tabs">
      <div role="tablist" aria-label="Tracer views">
        {tabs.map(([id, name, Icon], i) => (
          <button
            type="button"
            role="tab"
            aria-controls="tracer-panel"
            aria-selected={tab === id}
            key={id}
            id={"tracer-tab-" + id}
            tabIndex={tab === id ? 0 : -1}
            data-tracer-tab={id}
            onClick={() => select(id)}
            onKeyDown={(e) => {
              const idx =
                e.key === "ArrowRight"
                  ? (i + 1) % tabs.length
                  : e.key === "ArrowLeft"
                    ? (i + tabs.length - 1) % tabs.length
                    : e.key === "Home"
                      ? 0
                      : e.key === "End"
                        ? tabs.length - 1
                        : -1
              if (idx < 0) return
              e.preventDefault()
              const next = tabs[idx][0]
              select(next)
              document.getElementById("tracer-tab-" + next)?.focus()
            }}
          >
            <Icon className="sp-icon" />
            {name}
          </button>
        ))}
      </div>
      <label className="tracer-advanced">
        Advanced <ChevronDown className="sp-icon" />
        <select
          value=""
          aria-label="Advanced analysis"
          onChange={(e) => {
            if (e.target.value === "options") update({ modal: "options" })
            else if (e.target.value === "Distributions" || e.target.value === "Diagnostics")
              change({ screen: e.target.value })
          }}
        >
          <option value="" disabled>
            Advanced
          </option>
          <option value="Diagnostics">Diagnostics</option>
          <option value="Distributions">Distributions</option>
          <option value="options">All options…</option>
        </select>
      </label>
    </div>
  )
}

export function TracePager({ page }: { page: ReturnType<typeof pageColumns> }) {
  const total = useApp((s) => s.w.selected.length)
  const offset = useApp((s) => s.w.tracerOffset ?? 0)
  if (page.step >= total) return null
  return (
    <div className="sp-row sp-between tracer-pager">
      <span>
        Showing {page.start + 1}–{page.start + page.names.length} of {total} parameters
      </span>
      <div className="sp-row">
        <button
          className="sp-neutral-btn"
          disabled={!offset}
          aria-label="Previous parameter group"
          onClick={() => change({ tracerOffset: Math.max(0, offset - page.step) })}
        >
          <ChevronLeft className="sp-icon" />
        </button>
        <select
          className="sp-field"
          value={Math.floor(offset / page.step)}
          aria-label="Parameter group"
          onChange={(e) => change({ tracerOffset: +e.target.value * page.step })}
        >
          {Array.from({ length: Math.ceil(total / page.step) }, (_, i) => (
            <option key={i} value={i}>
              Group {i + 1}
            </option>
          ))}
        </select>
        <button
          className="sp-neutral-btn"
          disabled={page.start + page.names.length >= total}
          aria-label="Next parameter group"
          onClick={() => change({ tracerOffset: offset + page.step })}
        >
          <ChevronRight className="sp-icon" />
        </button>
      </div>
    </div>
  )
}
