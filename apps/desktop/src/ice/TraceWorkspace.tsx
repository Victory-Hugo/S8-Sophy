import { useEffect, useMemo, useRef, useState } from "react"
import { ChevronDown, FolderOpen, List, ListFilter, Maximize, Ungroup } from "lucide-react"
import { chooseFiles } from "@/lib/hooks"
import { change, get, retry, update, useApp } from "@/lib/store"
import { fileName } from "@/lib/workspace"
import { TraceDetails, TraceSummary } from "./TraceDetails"
import { TraceDialog } from "./TraceDialog"
import { TraceParameters, useTraceTable } from "./TraceParameters"
import { DensityPlot, TracePlot } from "./TracePlots"
import { burnSummary, parameterName, snapshot } from "./traceModel"
import { TraceSplitter, useTraceSizes } from "./TraceLayout"
import "./trace.css"
import "./traceTable.css"

const splits = {
  params: ["Parameter list width", "params"],
  side: ["Summary column width", "side"],
  density: ["Posterior density height", "chart-density"],
} as const
function Grip({ pane }: { pane: keyof typeof splits }) {
  const [label, control] = splits[pane]
  return (
    <div
      className="sp-grip"
      role="separator"
      tabIndex={0}
      data-split={pane}
      aria-label={label}
      aria-controls={control}
      aria-orientation={pane === "density" ? "horizontal" : "vertical"}
      title="Drag or use arrow keys. Double-click or Enter to reset."
    />
  )
}

type Plot = "traces" | "density"
function Expand({ plot, show }: { plot: Plot; show: (plot: Plot) => void }) {
  return (
    <button
      type="button"
      className="sp-zoom"
      data-zoom-target={plot}
      aria-label={"Expand " + plot}
      title="Expand chart"
      aria-haspopup="dialog"
      onClick={() => show(plot)}
    >
      <Maximize className="sp-icon" />
    </button>
  )
}

function measure(width: number) {
  // A timer dispatched just before React removes the measurement callback
  // must not start a replacement Rust job either.
  const state = get()
  if (state.modal !== "export" && state.plotWidth !== width) update({ plotWidth: width })
}

function Header({
  parameter,
  alias,
  unit,
  burn,
  compact,
}: {
  parameter: string
  alias?: string
  unit: string
  burn: string
  compact: () => void
}) {
  const w = useApp((s) => s.w)
  const detail = !!w.detail
  const control = useRef<HTMLButtonElement>(null)
  const all = w.logs.map((source, index) => ({ ...source, slot: source.slot ?? index + 1 }))
  const enabled = all.filter((s) => s.enabled)
  const selected =
    enabled.length === all.length ? "all" : enabled.length === 1 ? "c" + enabled[0].slot : "custom"
  const chain =
    selected === "all"
      ? "All chains"
      : selected === "custom"
        ? enabled.length + " chains"
        : "Chain " + enabled[0].slot
  const presets = [0, 5, 10, 20, 25, 50]
  const activeBurn = presets.find((p) => burn === "Burn-in " + p + "%")

  function selectChain(v: string) {
    if (v === "choose") return update({ inspector: true })
    change({ logs: all.map((s) => ({ ...s, enabled: v === "all" || v === "c" + s.slot })) })
  }
  function selectBurn(v: string) {
    if (v === "choose") return update({ inspector: true })
    // Selecting a common percentage explicitly replaces active overrides.
    // Disabled chains keep their independent settings.
    change({
      burnin: { percent: Number(v) },
      logs: w.logs.map((s) => (s.enabled ? { ...s, burnin: undefined } : s)),
    })
  }
  return (
    <header className="sp-page-head">
      <h1 id="traceHeading" title={parameter} data-column={parameter}>
        <span id="paramTitle" className="sp-ellipsis">
          {alias || (parameter ? parameterName(parameter) : "Trace analysis")}
        </span>
        {unit && (
          <span className="sp-unit" id="unit">
            {unit}
          </span>
        )}
      </h1>
      <div className="sp-actions">
        <button
          className="sp-btn sp-compact-param"
          id="compact"
          aria-label="Parameter"
          title="Choose parameter"
          aria-haspopup="dialog"
          onClick={compact}
        >
          <ListFilter className="sp-icon" />
          <span className="sp-ellipsis">{parameter ? parameterName(parameter) : "Parameters"}</span>
          <ChevronDown className="sp-icon sp-caret" />
        </button>
        <label className="sp-pick" title={chain}>
          <Ungroup className="sp-icon" />
          <span id="chain-value" aria-hidden="true">
            {chain}
          </span>
          <ChevronDown className="sp-icon sp-caret" />
          <select
            id="chain"
            aria-label="Chain selection"
            value={selected}
            onChange={(e) => selectChain(e.target.value)}
          >
            <option value="all">All chains</option>
            {selected === "custom" && (
              <option value="custom" disabled>
                {chain}
              </option>
            )}
            {all.map((s) => (
              <option key={s.slot} value={"c" + s.slot}>
                Chain {s.slot} · {fileName(s.path)}
              </option>
            ))}
            <option value="choose">Select multiple…</option>
          </select>
        </label>
        <label className="sp-pick" title={burn}>
          <span id="burn-value" aria-hidden="true">
            {burn}
          </span>
          <ChevronDown className="sp-icon sp-caret" />
          <select
            id="burn"
            aria-label="Burn-in percentage"
            value={activeBurn ?? "custom"}
            onChange={(e) => selectBurn(e.target.value)}
          >
            {activeBurn == null && (
              <option value="custom" disabled>
                {burn}
              </option>
            )}
            {presets.map((p) => (
              <option key={p} value={p}>
                Burn-in {p}%
              </option>
            ))}
            <option value="choose">Custom or per chain…</option>
          </select>
        </label>
        <button
          className="sp-btn"
          id="detail"
          ref={control}
          aria-expanded={detail}
          aria-controls="more"
          onClick={() => {
            if (detail) control.current?.focus({ preventScroll: true })
            change({ detail: !detail })
          }}
        >
          <List className="sp-icon" />
          Detail
          <ChevronDown className="sp-icon sp-caret" />
        </button>
      </div>
    </header>
  )
}

export function TraceWorkspace({ dark }: { dark: boolean }) {
  const w = useApp((s) => s.w)
  useTraceSizes()
  const table = useTraceTable()
  const data = useApp((s) => s.result?.data)
  const busy = useApp((s) => s.pending || s.reading)
  const error = useApp((s) => s.error)
  const plotWidth = useApp((s) => s.plotWidth)
  const exporting = useApp((s) => s.modal === "export")
  const parameter = w.selected[0] ?? ""
  const [expanded, setExpanded] = useState<Plot>()
  const [compact, setCompact] = useState(false)
  const [highlight, setHighlight] = useState<number>()
  const view = useMemo(() => snapshot(data, parameter, w.logs), [data, parameter, w.logs])
  useEffect(() => setHighlight(undefined), [view])
  function linkChain(target: EventTarget) {
    const row =
      target instanceof Element ? target.closest<HTMLElement>(".ice-trace-row, tr[data-chain]") : null
    setHighlight(row ? Number(row.dataset.slotId ?? row.dataset.chain) : undefined)
  }
  const enabled = w.logs.filter((s) => s.enabled)
  const burn = burnSummary(
    view
      ? view.chains.map((c) => c.burnin)
      : enabled.length
        ? enabled.map((s) => s.burnin ?? w.burnin)
        : [w.burnin],
  )
  const short = !!view && view.width < plotWidth
  const empty = (
    <div className="ice-empty sp-muted">
      {!enabled.length ? (
        w.logs.length ? (
          <button className="sp-btn" onClick={() => update({ inspector: true })}>
            Enable a chain
          </button>
        ) : (
          <button className="sp-btn" onClick={() => void chooseFiles("logs")}>
            <FolderOpen className="sp-icon" />
            Open log files
          </button>
        )
      ) : !parameter ? (
        "Select a parameter to inspect its posterior."
      ) : busy ? (
        "Reading posterior…"
      ) : (
        <>
          <span>{error || "No trace snapshot"}</span>
          <button className="ice-text-button" onClick={retry}>
            Retry
          </button>
        </>
      )}
    </div>
  )
  const hint = busy
    ? "Updating…"
    : !enabled.length
      ? "No active chains"
      : !parameter
        ? "No parameter selected"
        : "No results"
  const blank = <p className="ice-empty sp-muted">{hint}</p>
  // The export dialog pins the displayed job ID. Continue drawing the
  // current points at any window size, then request the new resolution on close.
  const traces = view ? <TracePlot snapshot={view} measure={exporting ? undefined : measure} /> : empty
  const density = view ? <DensityPlot snapshot={view} highlight={highlight} /> : blank
  return (
    <section className="sp-page ice-trace" id="trace" aria-labelledby="traceHeading" data-dark={dark}>
      <Header
        parameter={parameter}
        alias={view?.chains[0].column !== parameter ? view?.chains[0].column : undefined}
        unit={view?.unit || ""}
        burn={burn}
        compact={() => setCompact(true)}
      />
      <div className="sp-analysis" id="analysis" data-detail={w.detail ? "open" : "closed"}>
        <TraceParameters table={table} compact={compact} toggle={setCompact} />
        <TraceSplitter name="params" target="params" min={302} max={0.48} label="Parameter list width" />
        <section
          className="sp-board"
          aria-label="Posterior analysis"
          aria-busy={busy}
          onPointerOver={(e) => linkChain(e.target)}
          onPointerLeave={() => setHighlight(undefined)}
          onFocus={(e) => linkChain(e.target)}
          onBlur={() => setHighlight(undefined)}
        >
          <div className="sp-topplots">
            <article className="sp-card sp-chart sp-traces" id="chart-traces">
              <div className="sp-row sp-between sp-chart-head">
                <div className="sp-row">
                  <h2>Chain traces</h2>
                  {view?.unit && <span className="sp-hint sp-hide-medium">{view.unit}</span>}
                </div>
                <div className="sp-row">
                  {view && busy ? (
                    <span className="sp-hint">Updating…</span>
                  ) : short ? (
                    <span
                      className="sp-hint"
                      title="Display resolution limited for this chain count. Estimates use all retained samples."
                    >
                      {view.width} px
                    </span>
                  ) : (
                    <span className="sp-hint sp-hide-medium sp-hide-small" id="burnNote">
                      {burn}
                    </span>
                  )}
                  {view && <Expand plot="traces" show={setExpanded} />}
                </div>
              </div>
              <div className="sp-plot ice-trace-plot" id="traces" data-preview-width={view?.width}>
                {expanded !== "traces" && traces}
              </div>
            </article>
            <Grip pane="side" />
            <div className="sp-sideplots" id="side">
              <article className="sp-card sp-chart sp-density" id="chart-density">
                <div className="sp-row sp-between sp-chart-head">
                  <h2>Posterior density</h2>
                  {view && <Expand plot="density" show={setExpanded} />}
                </div>
                <div className="sp-plot" id="density">
                  {expanded !== "density" && density}
                </div>
              </article>
              <Grip pane="density" />
              <TraceSummary snapshot={view} empty={blank} />
            </div>
          </div>
          <TraceDetails open={!!w.detail} snapshot={view} empty={blank} />
        </section>
      </div>
      {expanded && (
        <TraceDialog
          title={
            (expanded === "traces" ? "Chain traces" : "Posterior density") +
            " · " +
            parameterName(parameter) +
            (view?.unit ? " (" + view.unit + ")" : "")
          }
          close={() => setExpanded(undefined)}
        >
          <div className={"sp-plot " + (expanded === "traces" ? "ice-trace-plot" : "")}>
            {expanded === "traces" ? traces : density}
          </div>
        </TraceDialog>
      )}
    </section>
  )
}
