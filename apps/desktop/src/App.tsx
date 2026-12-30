import { useState, useEffect, useRef } from "react"
import { useShallow } from "zustand/react/shallow"
import { useViewScroll } from "./lib/scroll"
import { CircleHelp, LoaderCircle, Radio, SlidersHorizontal, CircleStop, Upload, X } from "lucide-react"
import { Navigation, Toolbar, useAppearance, useDividers } from "./ice/Shell"
import { useControlFeedback } from "./ice/useControlFeedback"
import { TraceWorkspace } from "./ice/TraceWorkspace"
import { Live } from "./ice/Live"
import { Home } from "./ice/Home"
import { Inspection } from "./ice/Inspection"
import { Guide } from "./components/Guide"
import { ModelDialog } from "./components/Models"
import { AnalysisDialogs, TemporalActions, TemporalStart } from "./components/AnalysisDialogs"
import { emptyTemporal, temporalTitle } from "./lib/analysis"
import { t } from "./lib/i18n"
import { Button } from "./components/ui/button"
import { Preferences, ProjectDialog } from "./components/Projects"
import { OptionDialog } from "./components/Options"
import { CommandDialog, ExportDialog } from "./components/Exports"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./components/ui/dialog"
import { ErrorBar, IconButton } from "./components/Common"
import { Inspector } from "./components/Inspector"
import { Parameters } from "./components/Parameters"
import { Results } from "./components/Results"
import { ToolWorkspace, ToolAnalyzer } from "./components/ToolWorkspace"
import { chooseFiles, useDrop, useLaunch, usePreview, useTheme } from "./lib/hooks"
import { addFiles, get, retry, stop, update, useApp, useToolView } from "./lib/store"
import { chainVariables } from "./lib/palette"
import { action, kind, names } from "./lib/workspace"
import { bytes } from "./lib/format"

function PreviewController() {
  usePreview()
  return null
}
function Status() {
  const { job, pending, paused, notice, catalog, error, compat, thin, mode } = useApp(
    useShallow(({ job, pending, paused, notice, catalog, error, w, mode }) => ({
      job,
      pending,
      paused,
      notice,
      catalog,
      error,
      compat: w.compat,
      thin: w.thin,
      mode,
    })),
  )
  const following = job?.status === "watching"
  const p = following ? null : job?.progress
  return (
    <footer role="status" data-job-id={job?.id}>
      {pending ? (
        <>
          {following ? <Radio size={14} /> : <LoaderCircle size={14} className="animate-spin" />}
          <span>{following ? t(paused ? "paused" : "following") : p?.stage || t("starting")}</span>
          {p && <progress max={p.total ?? 1} value={p.total ? p.done : undefined} />}
          {p && (
            <span>
              {p.done}
              {p.total ? " / " + p.total : ""}
            </span>
          )}
          {mode !== "watch" && (
            <Button size="xs" variant="ghost" onClick={() => stop(false)}>
              <CircleStop />
              {t("cancel")}
            </Button>
          )}
        </>
      ) : (
        <span>{error ? t("failed") : notice || t(job ? "complete" : catalog ? "ready" : "connecting")}</span>
      )}
      {job && (
        <>
          <span>{Math.round(job.elapsed_ms)} ms</span>
          {job.bytes > 0 && <span>{bytes(job.bytes)}</span>}
        </>
      )}
      <div className="spacer" />
      <span>{names[compat]}</span>
      <span>Thin ×{thin}</span>
      <span>v{catalog?.version ?? "…"}</span>
      <IconButton label={t("help")} size="icon-xs" onClick={() => update({ modal: "help" })}>
        <CircleHelp />
      </IconButton>
    </footer>
  )
}
function PathDialog() {
  const visible = useApp((s) => s.modal === "paths")
  const [text, setText] = useState("")
  const forced = useApp((s) => s.forcedKind)
  function close() {
    update({ modal: null, forcedKind: undefined })
    setText("")
  }
  return (
    <Dialog
      open={visible}
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add files by path</DialogTitle>
          <DialogDescription>
            Enter one path per line in chain order. Paths are passed directly to Sophy.
          </DialogDescription>
        </DialogHeader>
        <textarea rows={6} aria-label="File paths" value={text} onChange={(e) => setText(e.target.value)} />
        <DialogFooter>
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button
            disabled={!text.trim()}
            onClick={() => {
              const paths = text.split(/\r?\n/).filter(Boolean)
              close()
              addFiles(paths, forced)
            }}
          >
            Import
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
function chrome({ w, inspector, rail, modal, catalog, manual, publication }: ReturnType<typeof get>) {
  const a = action(w)
  const hasParams =
    ["analyse", "trace"].includes(a) ||
    (a === "monitor" && w.monitorKind === "logs") ||
    (a === "combine" && !w.combineAll && w.combineKind === "logs")
  const loaded = w[kind(w)].some((s) => s.enabled) || w.options[a]?.services === "true"
  return {
    screen: w.screen,
    theme: w.theme,
    loaded,
    hasParams,
    inspector,
    rail,
    modal,
    catalog,
    manual,
    publication,
    firstLog: w.logs.find((s) => s.enabled)?.path,
    timeTitle: w.screen === "Temporal" ? temporalTitle(w) : "",
    noCurves: emptyTemporal(w),
  }
}
export function App() {
  useLaunch()
  const root = useRef<HTMLDivElement>(null)
  const dark = useTheme()
  const appearance = useAppearance()
  useControlFeedback(appearance.motion)
  const over = useDrop()
  const {
    screen,
    theme,
    loaded,
    hasParams,
    inspector,
    rail,
    modal,
    catalog,
    manual,
    publication,
    firstLog,
    timeTitle,
    noCurves,
  } = useApp(useShallow(chrome))
  const w = { screen, theme }
  const scroll = useViewScroll(screen)
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (get().modal || event.altKey || document.querySelector('[role="dialog"]')) return
      if (event.key === "Escape" && get().inspector && !document.querySelector(".sp-popup"))
        update({ inspector: false })
      if (event.key.toLowerCase() === "f" && get().w.screen === "Traces" && !get().publication) return
      if (
        event.key === "?" &&
        !(event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement)
      ) {
        update({ modal: "help" })
        return
      }
      if (!(event.ctrlKey || event.metaKey)) return
      const k = event.key.toLowerCase()
      if (["o", "s", "n", "i", "r", "j", "f", ","].includes(k)) event.preventDefault()
      if (k === "o") update({ modal: "open" })
      if (k === "s") update({ modal: "save" })
      if (k === "n") update({ modal: "new" })
      if (k === "i") void chooseFiles()
      if (k === "r") retry()
      if (k === "j") update({ modal: "command" })
      if (k === "," && !["Dashboard", "Settings"].includes(get().w.screen)) update({ modal: "options" })
      if (k === "f") {
        update({ rail: true })
        requestAnimationFrame(() =>
          document.querySelector<HTMLInputElement>(".parameters input[type=search]")?.select(),
        )
      }
    }
    window.addEventListener("keydown", down)
    return () => window.removeEventListener("keydown", down)
  }, [])
  const traces = w.screen === "Traces" && !publication
  const [showDetails, setDetails] = useToolView("monitorDetails", false)
  const monitor = w.screen === "Monitor"
  const reset = useDividers(root, traces)
  const tools = !["Settings", "Dashboard"].includes(w.screen)
  const editor = screen === "Combine" || screen === "Trees"
  const analyzer = screen === "Estimates"
  const overlay = !editor && !analyzer && (traces || monitor || !loaded)
  const active =
    w.screen === "Settings" ? (
      <div className="sp-page ice-preferences">
        <Preferences />
      </div>
    ) : w.screen === "Dashboard" ? (
      <Home />
    ) : monitor && (!showDetails || !loaded) ? (
      <Live details={() => setDetails(true)} />
    ) : editor ? (
      <ToolWorkspace key={screen} dark={dark} />
    ) : analyzer ? (
      <ToolAnalyzer dark={dark} />
    ) : traces ? (
      <TraceWorkspace dark={dark} />
    ) : !loaded ? (
      <section className="sp-page">
        <div className="sp-page-head">
          <h1>{t(w.screen)}</h1>
        </div>
        <div className="sp-card empty-input">
          <Upload size={34} />
          <h2>Choose files to get started</h2>
          <p className="sp-muted">
            {w.screen === "Monitor"
              ? "Follow changes to local or remote logs and trees."
              : "Drop files here or choose one or more posterior chains."}
          </p>
          <div className="sp-row">
            <button className="sp-btn" data-weight="primary" onClick={() => void chooseFiles()}>
              Browse files
            </button>
            <button className="sp-btn" onClick={() => update({ modal: "paths", forcedKind: undefined })}>
              Enter paths
            </button>
          </div>
        </div>
      </section>
    ) : (
      <section className="sp-page scientific">
        <div className="sp-page-head">
          <h1 className="sp-ellipsis" title={timeTitle || undefined}>
            {timeTitle || t(w.screen)}
          </h1>
          <div className="sp-actions">
            {screen === "Temporal" && <TemporalActions />}
            {monitor && (
              <button className="sp-btn" onClick={() => setDetails(false)}>
                Live overview
              </button>
            )}
            {hasParams && (
              <button
                className="sp-btn"
                aria-label="Toggle parameters"
                aria-pressed={rail}
                onClick={() => update({ rail: !rail })}
              >
                <SlidersHorizontal className="sp-icon" />
                Parameters
              </button>
            )}
            <button className="sp-btn" onClick={() => update({ modal: "options" })}>
              Analysis options
            </button>
          </div>
        </div>
        <div className="scientific-body">
          {hasParams && (
            <div className={rail ? "param-container sp-card" : "hidden"}>
              <Parameters key={firstLog} />
            </div>
          )}
          <div className="work sp-card">
            {!manual && (noCurves ? <TemporalStart /> : <Results key={w.screen} dark={dark} />)}
          </div>
          {!overlay && inspector && (
            <div className="sp-card properties">
              <Inspector />
            </div>
          )}
        </div>
      </section>
    )
  return (
    <div
      className="sp-app"
      style={chainVariables}
      ref={root}
      data-screen-active={screen}
      data-theme={w.theme}
      data-glass={appearance.glass ? "on" : "off"}
      data-motion={appearance.motion ? "on" : "off"}
    >
      <PreviewController />
      <Toolbar reset={reset} appearance={appearance} />
      <Navigation />
      <main className="sp-work" {...scroll}>
        {active}
        {overlay && tools && inspector && (
          <div className="sp-card properties floating">
            <div className="sp-row sp-between">
              <strong>Analysis properties</strong>
              <button
                className="sp-neutral-btn"
                aria-label="Close properties"
                onClick={() => update({ inspector: false })}
              >
                <X className="sp-icon" />
              </button>
            </div>
            <Inspector />
          </div>
        )}
      </main>
      <ErrorBar />
      <Status />
      {modal === "inspect" && <Inspection />}
      <PathDialog />
      {modal === "help" && <Guide />}
      {catalog && modal === "models" && <ModelDialog />}
      {catalog && modal && <AnalysisDialogs modal={modal} />}
      {catalog && modal === "options" && <OptionDialog />}
      {catalog && modal === "export" && <ExportDialog />}
      {catalog && modal === "command" && <CommandDialog />}
      {(modal === "open" || modal === "new" || modal === "save") && <ProjectDialog />}
      {over && <div className="drop-overlay">Release to add posterior files</div>}
    </div>
  )
}
