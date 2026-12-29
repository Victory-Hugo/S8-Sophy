import { useEffect, useState } from "react"
import {
  Activity,
  AreaChart,
  CircleHelp,
  BookOpen,
  Code2,
  Download,
  FilePlus,
  Save,
  Server,
  ChartNoAxesCombined,
  CircleStop,
  FileInput,
  FilePlus2,
  FolderOpen,
  GitMerge,
  LayoutDashboard,
  LoaderCircle,
  Moon,
  PanelLeft,
  PanelRight,
  Radio,
  RefreshCw,
  Settings2,
  SlidersHorizontal,
  Sun,
  TableProperties,
  Waypoints,
  type LucideIcon,
} from "lucide-react"
import { Guide } from "./components/Guide"
import { ModelDialog } from "./components/Models"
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
import { chooseFiles, useDrop, usePreview, useTheme } from "./lib/hooks"
import { addFiles, change, get, retry, stop, update, useApp } from "./lib/store"
import { action, fileName, kind, names, needsInterval, screens, type Screen } from "./lib/workspace"
import { bytes } from "./lib/format"

const icons: Record<Screen, LucideIcon> = {
  Dashboard: LayoutDashboard,
  Traces: Activity,
  Estimates: TableProperties,
  Distributions: AreaChart,
  Diagnostics: ChartNoAxesCombined,
  Demography: Waypoints,
  Trees: GitMerge,
  Combine: FileInput,
  Monitor: Radio,
  Settings: Settings2,
}

function SideNav() {
  const screen = useApp((s) => s.w.screen)
  const expanded = useApp((s) => s.nav)
  const host = useApp((s) => s.host)
  return (
    <nav aria-label={t("workspaces")} className={expanded ? "" : "compact"}>
      <div className="brand">
        <svg width="28" height="28" viewBox="0 0 32 32" fill="none" aria-hidden>
          <path
            d="M2 16h6m0-8v16M8 8h9m0-5v10m0-10h9m-9 10h9M8 24h9m0-5v10m0-10h9m-9 10h9"
            stroke="currentColor"
            strokeWidth="2.25"
            strokeLinejoin="round"
          />
          {[3, 13, 19, 29].map((y) => (
            <circle key={y} cx="27" cy={y} r="2.6" fill="currentColor" />
          ))}
        </svg>
        <span>Sophy</span>
      </div>
      {screens.map((name) => {
        const Icon = icons[name]
        return (
          <div key={name} className={name === "Settings" ? "bottom" : ""}>
            {name === "Traces" && <div className="nav-caption">{t("analysis")}</div>}
            {name === "Combine" && <div className="nav-caption">{t("tools")}</div>}
            <button
              aria-current={screen === name ? "page" : undefined}
              className="nav-item"
              title={t(name)}
              aria-label={t(name)}
              onClick={() => change({ screen: name })}
            >
              <Icon />
              <span>{t(name)}</span>
            </button>
          </div>
        )
      })}
      <div className="connection" title={host || t("local")}>
        <span className="dot" />
        <span className="truncate">{host || t("local")}</span>
      </div>
    </nav>
  )
}
function TopBar({ dark }: { dark: boolean }) {
  const w = useApp((s) => s.w)
  const nav = useApp((s) => s.nav)
  const inspector = useApp((s) => s.inspector)
  const hasTools = !["Dashboard", "Settings"].includes(w.screen)
  const catalog = useApp((s) => s.catalog)
  const reading = useApp((s) => s.reading)
  const hasFrame = useApp(
    (s) => s.mode === "watch" && !!s.result && !!s.job && ["ready", "watching"].includes(s.job.status),
  )
  const ready =
    catalog &&
    !needsInterval(w) &&
    (w[kind(w)].some((s) => s.enabled) || w.options[action(w)]?.services === "true") &&
    (action(w) !== "trace" || w.selected.length > 0) &&
    (w.screen !== "Monitor" || !w.follow || (hasFrame && !reading))
  return (
    <header>
      <IconButton label={t("nav")} onClick={() => update({ nav: !nav })}>
        <PanelLeft />
      </IconButton>
      <span className="project-name truncate">{w.name}</span>
      <span className="separator">/</span>
      <h1>{t(w.screen)}</h1>
      <div className="spacer" />
      <IconButton label={t("open")} onClick={() => update({ modal: "open" })}>
        <FolderOpen />
      </IconButton>
      <IconButton label={t("save")} onClick={() => update({ modal: "save" })}>
        <Save />
      </IconButton>
      <IconButton label={t("request")} disabled={!catalog} onClick={() => update({ modal: "command" })}>
        <Code2 />
      </IconButton>
      {hasTools && (
        <IconButton label={t("reload")} onClick={retry}>
          <RefreshCw />
        </IconButton>
      )}
      <IconButton
        label={t(dark ? "light" : "dark")}
        onClick={() => change({ theme: dark ? "light" : "dark" })}
      >
        {dark ? <Sun /> : <Moon />}
      </IconButton>
      <Button size="sm" variant={hasTools ? "outline" : "default"} onClick={() => chooseFiles()}>
        <FilePlus2 />
        {t("add")}
      </Button>
      {hasTools && (
        <Button size="sm" disabled={!ready} onClick={() => update({ modal: "export" })}>
          <Download />
          {t("export")}
        </Button>
      )}
      {hasTools && (
        <IconButton
          label={t("inspect")}
          aria-pressed={inspector}
          onClick={() => update({ inspector: !inspector })}
        >
          <PanelRight />
        </IconButton>
      )}
    </header>
  )
}
function Welcome() {
  const w = useApp((s) => s.w)
  const host = useApp((s) => s.host)
  const count = w.logs.length + w.trees.length
  return (
    <div className="welcome">
      <div className="kicker">Sophy · Summaries of Phylogenies</div>
      <h2>{count ? w.name : t("workspace")}</h2>
      <p>Inspect chains, compare distributions and summarise posterior trees.</p>
      <div className="welcome-grid">
        <div className="drop-target">
          <FilePlus2 size={30} strokeWidth={1.5} />
          <strong>{host ? "Add files from the server" : "Drop logs or trees here"}</strong>
          <span className="hint">Delimited logs, NEXUS, Newick and gzip</span>
          <div className="row">
            {!host && (
              <Button size="sm" onClick={() => chooseFiles()}>
                <FolderOpen />
                Browse files
              </Button>
            )}
            <Button
              size="sm"
              variant={host ? "default" : "outline"}
              onClick={() => update({ modal: "paths", forcedKind: undefined })}
            >
              Enter paths
            </Button>
          </div>
        </div>
        <div className="welcome-actions">
          <button onClick={() => update({ modal: "open" })}>
            <FolderOpen />
            <span>
              <strong>Open project</strong>
              <small>Restore files and settings</small>
            </span>
          </button>
          <button onClick={() => update({ modal: "new" })}>
            <FilePlus />
            <span>
              <strong>New project</strong>
              <small>Start a separate workspace</small>
            </span>
          </button>
          <button onClick={() => change({ screen: "Settings" })}>
            <Server />
            <span>
              <strong>{host || "Connect via SSH"}</strong>
              <small>Manage the compute location</small>
            </span>
          </button>
        </div>
      </div>
      {w.screen === "Dashboard" && (
        <div className="launch">
          <div className="section-title">Analysis tools</div>
          <div className="launch-grid">
            {(
              [
                ["Traces", "Plot chains and inspect burn-in"],
                ["Estimates", "Compare estimates and intervals"],
                ["Distributions", "Explore joint and marginal densities"],
                ["Diagnostics", "Inspect ESS, R̂ and autocorrelation"],
                ["Demography", "Reconstruct population histories"],
                ["Trees", "Summarise and annotate trees"],
                ["Combine", "Preview and merge posterior files"],
                ["Monitor", "Follow active chains"],
              ] as const
            ).map(([screen, text]) => {
              const Icon = icons[screen]
              return (
                <button key={screen} onClick={() => change({ screen })}>
                  <Icon />
                  <span>
                    <strong>{t(screen)}</strong>
                    <small>{text}</small>
                  </span>
                </button>
              )
            })}
          </div>
        </div>
      )}
      {count === 0 && (
        <div className="tip">
          <BookOpen size={16} />
          Add one file per chain. Choose a parameter to plot it, then use the checkboxes to compare
          parameters.
        </div>
      )}
      {w.logs.length + w.trees.length > 0 && (
        <div className="file-overview">
          <div className="section-title">Project files</div>
          {(["logs", "trees"] as const).map((key) =>
            w[key].map((s, i) => (
              <button
                className="file-item"
                key={key + s.path}
                title={s.path}
                onClick={() => change({ screen: key === "logs" ? "Traces" : "Trees" })}
              >
                <span>
                  {key === "logs" ? "Chain" : "Trees"} {i + 1}
                </span>
                <strong className="truncate">{fileName(s.path)}</strong>
                <span>{s.enabled ? "Included" : "Excluded"}</span>
              </button>
            )),
          )}
        </div>
      )}
    </div>
  )
}
function Status() {
  const { job, pending, paused, notice, catalog, error, w } = useApp()
  const following = job?.status === "watching"
  const p = following ? null : job?.progress
  return (
    <footer role="status">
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
          <Button size="xs" variant="ghost" onClick={() => stop(false)}>
            <CircleStop />
            {t("cancel")}
          </Button>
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
      <span>{names[w.compat]}</span>
      <span>Thin ×{w.thin}</span>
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
              addFiles(text.split(/\r?\n/).filter(Boolean), forced)
              close()
            }}
          >
            Import
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
export function App() {
  const dark = useTheme()
  const over = useDrop()
  const { w, inspector, rail, modal, catalog, manual } = useApp()
  useEffect(() => {
    const narrow = window.matchMedia("(max-width: 1130px)")
    const resize = () => update({ nav: !narrow.matches })
    resize()
    narrow.addEventListener("change", resize)
    return () => narrow.removeEventListener("change", resize)
  }, [])
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (get().modal || event.altKey || document.querySelector('[role="dialog"]')) return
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
  const hasParams =
    ["analyse", "trace"].includes(action(w)) ||
    (action(w) === "monitor" && w.monitorKind === "logs") ||
    (action(w) === "combine" && !w.combineAll && w.combineKind === "logs")
  const loaded = w[kind(w)].some((s) => s.enabled) || w.options[action(w)]?.services === "true"
  usePreview()
  return (
    <div className="app">
      <SideNav />
      <div className="main">
        <TopBar dark={dark} />
        <ErrorBar />
        <main>
          {w.screen === "Settings" ? (
            <Preferences />
          ) : w.screen === "Dashboard" ? (
            <Welcome />
          ) : (
            <>
              {loaded && hasParams && (
                <div className={rail ? "param-container" : "hidden"}>
                  <Parameters key={w.logs.find((s) => s.enabled)?.path} />
                </div>
              )}
              <div className="work">
                {loaded && hasParams && (
                  <IconButton
                    label="Toggle parameters"
                    className="toggle-params"
                    onClick={() => update({ rail: !rail })}
                  >
                    <SlidersHorizontal />
                  </IconButton>
                )}
                {loaded ? !manual && <Results key={w.screen} dark={dark} /> : <Welcome />}
              </div>
              {inspector && <Inspector />}
            </>
          )}
        </main>
        <Status />
      </div>
      <PathDialog />
      {modal === "help" && <Guide />}
      {catalog && modal === "models" && <ModelDialog />}
      {catalog && modal === "options" && <OptionDialog />}
      {catalog && modal === "export" && <ExportDialog />}
      {catalog && modal === "command" && <CommandDialog />}
      {(modal === "open" || modal === "new" || modal === "save") && <ProjectDialog />}
      {over && <div className="drop-overlay">Release to add posterior files</div>}
    </div>
  )
}
