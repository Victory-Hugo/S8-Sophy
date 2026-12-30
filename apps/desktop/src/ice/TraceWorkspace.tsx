import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { ChevronDown, FolderOpen, List, ListFilter, Maximize, Ungroup } from "lucide-react"
import { chooseFiles } from "@/lib/hooks"
import { change, get, retry, update, useApp } from "@/lib/store"
import { fileName } from "@/lib/workspace"
import { TraceDetails, TraceSummary } from "./TraceDetails"
import { TraceDialog } from "./TraceDialog"
import { TraceParameters, useTraceTable } from "./TraceParameters"
import { ChainLegend, DensityPlot, TracePlot } from "./TracePlots"
import { burnSummary, parameterName, snapshot } from "./traceModel"
import { TraceSplitter, useTraceSizes, useTracerUI, setTracerUI, usePanelScroll } from "./TraceLayout"
import "./trace.css"
import "./traceTable.css"
import { TraceTools } from "./TraceZoomControls"
import { TraceCompare } from "./TraceCompare"
import { TraceTabs, TracePager } from "./TraceTabs"
import { TracePanels } from "./TracePanels"
import { pageColumns, panelLayers } from "./traceLayers"
import "./traceViews.css"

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
  if (
    state.w.screen === "Traces" &&
    state.w.tracerTab === "trace" &&
    state.modal !== "export" &&
    state.plotWidth !== width
  )
    update({ plotWidth: width })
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
      ? enabled.length > 1 && w.tracerCombined !== false
        ? "Combined"
        : "All chains"
      : selected === "custom"
        ? (w.tracerCombined !== false ? "Combined · " : "") + enabled.length + " chains"
        : "Chain " + enabled[0].slot
  const presets = [0, 5, 10, 20, 25, 50]
  const activeBurn = presets.find((p) => burn === "Burn-in " + p + "%")

  function selectChain(v: string) {
    if (v === "choose") return update({ inspector: true })
    if (v === "pool" || v === "custom-separate") return change({ tracerCombined: v === "pool" })
    change({
      logs: all.map((s) => ({ ...s, enabled: v === "all" || v === "separate" || v === "c" + s.slot })),
      tracerCombined: v === "all",
      tracerRange: undefined,
    })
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
          {w.selected.length > 1 ? w.selected.length + " parameters" : alias || parameter || "Tracer"}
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
            disabled={!all.length}
            value={
              selected === "all" && enabled.length > 1 && w.tracerCombined === false ? "separate" : selected
            }
            onChange={(e) => selectChain(e.target.value)}
          >
            <option value="all">{all.length > 1 ? "Combined" : "All chains"}</option>
            {all.length > 1 && <option value="separate">All chains separately</option>}
            {selected === "custom" &&
              enabled.length > 1 &&
              (w.tracerCombined === false ? (
                <option value="pool">Combine selected chains</option>
              ) : (
                <option value="custom-separate">Selected chains separately</option>
              ))}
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
        {(w.tracerTab == null ||
          w.tracerTab === "estimates" ||
          (w.tracerTab === "trace" && w.selected.length === 1)) && (
          <button
            className="sp-btn"
            id="detail"
            ref={control}
            disabled={!enabled.length || !w.selected.length}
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
        )}
      </div>
    </header>
  )
}

function setHighlight(highlight?: number) {
  if (useTracerUI.getState().highlight !== highlight) setTracerUI({ highlight })
}

export const TraceWorkspace = memo(function TraceWorkspace({ dark }: { dark: boolean }) {
  const generation = useTracerUI((s) => s.generation)
  return <TraceContent key={generation} dark={dark} />
})

function TraceContent({ dark }: { dark: boolean }) {
  const w = useApp((s) => s.w)
  useTraceSizes()
  const table = useTraceTable()
  const data = useApp((s) => s.result?.data)
  const busy = useApp((s) => s.pending || s.reading)
  const error = useApp((s) => s.error)
  const plotWidth = useApp((s) => s.plotWidth)
  const exporting = useApp((s) => s.modal === "export")
  const { ref: root, onScroll: onRootScroll } = usePanelScroll<HTMLElement>("tracer-main", true)
  const tab = w.tracerTab ?? "estimates"
  const page = useMemo(() => pageColumns(w.selected, tab, w.tracerOffset), [w.selected, tab, w.tracerOffset])
  const multiple = w.selected.length > 1
  const parameter = page.names[0] ?? ""
  const estimates = tab === "estimates"
  const trace = tab === "trace"
  const compare = estimates && multiple
  const showDetail = (estimates || trace) && !multiple && !!w.detail
  const [expanded, setExpanded] = useState<Plot>()
  const [compact, setCompact] = useState(false)
  const active = useMemo(() => w.logs.flatMap((s, i) => (s.enabled ? [s.slot ?? i + 1] : [])), [w.logs])
  const independent = estimates && !multiple && w.tracerCombined === false && active.length > 1
  const views = useMemo(
    () => (trace || (estimates && !multiple) ? page.names.map((name) => snapshot(data, name, w.logs)) : []),
    [trace, estimates, multiple, page.names, data, w.logs],
  )
  const view = views[0]
  const panels = useMemo(
    () => (trace || estimates ? undefined : panelLayers(data, active)),
    [trace, estimates, data, active],
  )
  useEffect(() => () => setHighlight(undefined), [view])
  function linkChain(target: EventTarget) {
    const row =
      target instanceof Element
        ? target.closest<HTMLElement>(".ice-trace-row, tr[data-chain], .tracer-legend [data-slot-id]")
        : null
    const slot = row?.dataset.slotId ?? row?.dataset.chain
    setHighlight(slot ? Number(slot) : undefined)
  }
  const burn = burnSummary(
    view
      ? view.chains.map((c) => c.burnin)
      : active.length
        ? w.logs.filter((s) => s.enabled).map((s) => s.burnin ?? w.burnin)
        : [w.burnin],
  )
  const compareReady = compare && !table.ess.loading && !table.ess.error && table.index.size > 0
  const panelReady = !!panels?.layers.length
  const working = compare ? table.ess.loading : busy
  const ready = !!parameter && !working && (compareReady || panelReady || !!view)
  useLayoutEffect(() => {
    const host = root.current!
    host.dataset.ready = "false"
    if (!ready) return
    const drawn = () => {
      if (trace && multiple) {
        const mounted = host.querySelectorAll(".tracer-multi article[data-mounted=true]")
        return (
          !!mounted.length && Array.from(mounted).every((node) => node.querySelector(".ice-trace-row svg"))
        )
      }
      if (trace) return !!host.querySelector(".ice-trace-row svg")
      if (compare) return !!host.querySelector("#estimateComparison tbody [data-column]")
      if (estimates) return !!host.querySelector(".ice-density-plot svg,.ice-density-plot .ice-empty")
      return !!host.querySelector(".tracer-panel canvas,.tracer-panel svg[role=img],.tracer-matrix")
    }
    if (drawn()) {
      host.dataset.ready = "true"
      return
    }
    const observer = new MutationObserver(() => {
      if (drawn()) {
        observer.disconnect()
        host.dataset.ready = "true"
      }
    })
    observer.observe(host, { subtree: true, childList: true })
    return () => observer.disconnect()
  }, [ready, trace, compare, estimates, multiple, views, panels, expanded])
  const empty = (
    <div className="ice-empty sp-muted">
      {!active.length ? (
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
      ) : tab === "joint" && !multiple ? (
        "Select two parameters for a joint plot or at least three numeric parameters for correlations."
      ) : working ? (
        "Reading posterior…"
      ) : (
        <>
          <span>{(compare ? table.ess.error : error) || "No posterior results"}</span>
          <button className="ice-text-button" onClick={compare ? table.ess.retry : retry}>
            Retry
          </button>
        </>
      )}
    </div>
  )
  const blank = <p className="ice-empty sp-muted">{working ? "Updating…" : "No results"}</p>
  const comparison = (
    <TraceCompare
      names={w.selected}
      index={table.index}
      logs={w.logs}
      together={w.tracerCombined !== false}
      detail={!!w.detail}
      snapshot={independent ? view : undefined}
    />
  )
  const density = view ? <DensityPlot snapshot={view} showSummary={!independent} /> : blank
  const densityCard = (
    <article className="sp-card sp-chart sp-density" id="chart-density">
      <div className="sp-row sp-between sp-chart-head">
        <h2>Posterior density</h2>
        {view && <Expand plot="density" show={setExpanded} />}
      </div>
      {!!view && estimates && view.chains.length > 1 && <ChainLegend chains={view.chains} />}
      <div className="sp-plot" id="density">
        {expanded !== "density" && density}
      </div>
    </article>
  )
  const traces = view ? <TracePlot snapshot={view} measure={exporting ? undefined : measure} /> : empty
  const traceCard = (
    <article className="sp-card sp-chart sp-traces" id="chart-traces">
      <div className="sp-row sp-between sp-chart-head">
        <div className="sp-row">
          <h2>Chain traces</h2>
          {view?.unit && <span className="sp-hint sp-hide-medium">{view.unit}</span>}
        </div>
        <div className="sp-row">
          {view && busy ? (
            <span className="sp-hint">Updating…</span>
          ) : view && view.width < plotWidth ? (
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
  )
  return (
    <section
      ref={root}
      onScroll={onRootScroll}
      className="sp-page ice-trace"
      id="trace"
      aria-labelledby="traceHeading"
      data-dark={dark}
      data-field={parameter}
      data-tab={tab}
    >
      <Header
        parameter={parameter}
        alias={view?.chains[0].column !== parameter ? view?.chains[0].column : undefined}
        unit={(!multiple && view?.unit) || ""}
        burn={burn}
        compact={() => setCompact(true)}
      />
      <div
        className="sp-analysis"
        id="analysis"
        data-detail={showDetail || (compare && w.detail) ? "open" : "closed"}
      >
        <TraceParameters table={table} compact={compact} toggle={setCompact} />
        <TraceSplitter name="params" target="params" min={302} max={0.48} label="Parameter list width" />
        <section
          className="sp-board"
          aria-label="Posterior analysis"
          aria-busy={working}
          onPointerOver={(e) => linkChain(e.target)}
          onPointerLeave={() => setHighlight(undefined)}
          onFocus={(e) => linkChain(e.target)}
          onBlur={() => setHighlight(undefined)}
        >
          <TraceTabs tab={tab} />
          <TracePager page={page} />
          {trace && <TraceTools snapshot={view} />}
          <section id="tracer-panel" role="tabpanel" aria-labelledby={"tracer-tab-" + tab}>
            {compare ? (
              compareReady ? (
                comparison
              ) : (
                empty
              )
            ) : estimates ? (
              view ? (
                <div className="tracer-estimates">
                  {independent ? comparison : <TraceSummary snapshot={view} empty={blank} extended />}
                  {densityCard}
                </div>
              ) : (
                empty
              )
            ) : trace ? (
              multiple ? (
                view ? (
                  <MultiTrace names={page.names} views={views} exporting={exporting} />
                ) : (
                  empty
                )
              ) : (
                <div className="sp-topplots">
                  {traceCard}
                  <TraceSplitter name="side" target="side" min={238} max={0.5} label="Summary column width" />
                  <div className="sp-sideplots" id="side">
                    {densityCard}
                    <TraceSplitter
                      name="density"
                      target="chart-density"
                      min={170}
                      max={0.66}
                      label="Posterior density height"
                    />
                    <TraceSummary snapshot={view} empty={blank} />
                  </div>
                </div>
              )
            ) : (
              <TracePanels
                layers={panels?.layers ?? []}
                omitted={panels?.omitted ?? 0}
                names={page.names}
                dark={dark}
                joint={tab === "joint"}
                fallback={empty}
              />
            )}
          </section>
          {(showDetail || (trace && !multiple)) && (
            <TraceDetails open={showDetail} snapshot={view} empty={blank} samplingOnly={independent} />
          )}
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

// Keep the page's scroll geometry, but allocate SVG paths and point probes
// only for charts intersecting the viewport and one neighbouring chart.
const MultiTrace = memo(function MultiTrace({
  names,
  views,
  exporting,
}: {
  names: string[]
  views: ReturnType<typeof snapshot>[]
  exporting: boolean
}) {
  const { ref, onScroll, top, height } = usePanelScroll("trace-groups", true, true)
  const itemHeight = Math.max(305, Math.floor((height - 10) / 2))
  const stride = itemHeight + 10
  const first = Math.max(0, Math.min(names.length - 1, Math.floor(top / stride)) - 1)
  const last = Math.max(first + 1, Math.ceil((top + height) / stride) + 1)
  return (
    <div className="tracer-multi" tabIndex={0} ref={ref} onScroll={onScroll}>
      {views.map((view, i) => {
        const mounted = i >= first && i < last
        return (
          <article
            key={names[i]}
            className="sp-card sp-chart"
            data-mounted={mounted}
            style={{ flexBasis: itemHeight }}
          >
            <h2 title={names[i]} className="sp-ellipsis">
              {names[i]}
            </h2>
            <div className="sp-plot ice-trace-plot">
              {mounted &&
                (view ? (
                  <TracePlot
                    snapshot={view}
                    group={i}
                    measure={i === first && !exporting ? measure : undefined}
                  />
                ) : (
                  <p className="ice-empty sp-warning">No trace for this parameter.</p>
                ))}
            </div>
          </article>
        )
      })}
    </div>
  )
})
