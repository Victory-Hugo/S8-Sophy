import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react"
import {
  Activity,
  AlignVerticalSpaceAround,
  AudioLines,
  ChartNoAxesCombined,
  ChevronDown,
  ChevronRight,
  CircleHelp,
  Code2,
  Contrast,
  Download,
  FilePlus2,
  Folder,
  FolderOpen,
  House,
  PanelRight,
  PanelsTopLeft,
  Plus,
  RefreshCw,
  Save,
  Settings2,
  SlidersHorizontal,
  TableProperties,
  Waypoints,
  GitMerge,
  AreaChart,
  Network,
  X,
  type LucideIcon,
} from "lucide-react"
import { action, kind, names, needsInterval, type Theme, type Screen } from "../lib/workspace"
import { useFollowers, showWatchExport, focusWatch } from "../lib/followers"
import { isRow, rows } from "../lib/engine"
import { chooseFiles } from "../lib/hooks"
import { change, get, retry, update, useApp, type Modal } from "../lib/store"
import { t } from "../lib/i18n"
import type { SophyPanelController } from "../ui/panels.js"
import "../ui/panels.js"

export const icons: Record<Screen, LucideIcon> = {
  Dashboard: House,
  Traces: AudioLines,
  Monitor: Activity,
  Combine: GitMerge,
  Trees: Network,
  Estimates: TableProperties,
  Distributions: AreaChart,
  Diagnostics: ChartNoAxesCombined,
  Demography: Waypoints,
  Settings: SlidersHorizontal,
}
const order: Screen[] = [
  "Dashboard",
  "Traces",
  "Monitor",
  "Combine",
  "Trees",
  "Estimates",
  "Distributions",
  "Diagnostics",
  "Demography",
  "Settings",
]
const labels: Partial<Record<Screen, string>> = {
  Dashboard: "Home",
  Traces: "Trace analysis",
  Monitor: "Live monitor",
  Trees: "Tree summaries and topology",
  Combine: "Combine logs or trees",
}
export function Brand() {
  return (
    <svg
      viewBox="0 0 40 40"
      className="sp-logo"
      aria-hidden
      fill="none"
      stroke="currentColor"
      strokeWidth="3.15"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M3 35 34 4M10 28V14L18 6M18 20V13M10 28H24L35 17M18 20H25M26 12H34M17 35H27L35 27" />
    </svg>
  )
}
export function navigate(screen: Screen) {
  const { w } = get()
  if (screen === w.screen) return
  focusWatch()
  update({
    inspector: !["Dashboard", "Traces", "Monitor", "Settings"].includes(screen) && window.innerWidth >= 1040,
  })
  change({ screen })
}
export function Navigation() {
  const current = useApp((s) => s.w.screen)
  return (
    <nav className="sp-rail" aria-label={t("workspaces")}>
      {order.map((key, i) => {
        const Icon = icons[key]
        return (
          <button
            key={key}
            className={
              "sp-rail-item" +
              (i === 3 || i === 5 ? " group-start" : "") +
              (key === "Settings" ? " sp-rail-bottom" : "")
            }
            title={labels[key] ?? t(key)}
            aria-label={t(key)}
            aria-current={key === current ? "page" : undefined}
            onClick={() => navigate(key)}
          >
            <Icon className="sp-icon" aria-hidden />
          </button>
        )
      })}
    </nav>
  )
}
export function preference(name: string) {
  try {
    return localStorage.getItem("sophy.ui." + name)
  } catch {
    return null
  }
}
function remember(name: string, value: string) {
  try {
    localStorage.setItem("sophy.ui." + name, value)
  } catch {
    /* private session */
  }
}
export function useAppearance() {
  const theme = useApp((s) => s.w.theme)
  const [glass, setGlass] = useState(() => preference("glass") !== "off")
  const [motion, setMotion] = useState(() => preference("motion") !== "off")
  useEffect(() => {
    remember("theme", theme)
  }, [theme])
  useEffect(() => {
    remember("glass", glass ? "on" : "off")
  }, [glass])
  useEffect(() => {
    remember("motion", motion ? "on" : "off")
  }, [motion])
  return { glass, setGlass, motion, setMotion }
}
export function useDividers(root: RefObject<HTMLDivElement | null>, active: boolean) {
  const api = useRef<SophyPanelController | null>(null)
  useLayoutEffect(() => {
    if (!active || !root.current) return
    let storage: Storage | undefined
    try {
      storage = window.localStorage
    } catch {
      /* ephemeral */
    }
    const panel = window.SophyPanels.mount(root.current, { key: "sophy.desktop.panels.v1", storage })
    api.current = panel
    return () => {
      panel.destroy()
      api.current = null
    }
  }, [root, active])
  return () => {
    if (api.current) api.current.reset()
    else
      try {
        localStorage.removeItem("sophy.desktop.panels.v1")
      } catch {
        /* ephemeral */
      }
  }
}
type TopProps = { reset: () => void; appearance: ReturnType<typeof useAppearance> }
export function Toolbar({ reset, appearance }: TopProps) {
  const { w, job, result, reading, catalog, manual, inspector, host, mode, error, pending, publication } =
    useApp()
  const { glass, setGlass, motion, setMotion } = appearance
  const [menu, setMenu] = useState<"view" | "project" | null>(null)
  const ref = useRef<HTMLElement>(null)
  const focus = useRef<HTMLButtonElement | null>(null)
  const home = w.screen === "Dashboard"
  const tools = !home && w.screen !== "Settings"
  const live = w.screen === "Monitor" && w.follow
  const trace = w.screen === "Traces" && !publication
  const hasSources = w[w.monitorKind].some((s) => s.enabled)
  const follower = useFollowers((s) =>
    s.focus ? s.items[s.focus] : !hasSources ? (s.items[2] ?? s.items[3]) : undefined,
  )
  const pinned = w.screen === "Monitor" ? follower : undefined
  const available = (frame: unknown) => isRow(frame) && !rows(frame.chains).some((c) => c.error)
  const ready = pinned
    ? !pinned.error && !pinned.reading && !pinned.exporting && available(pinned.frame)
    : !!catalog &&
      !manual &&
      !error &&
      !reading &&
      !needsInterval(w) &&
      (w[kind(w)].some((s) => s.enabled) || w.options[action(w)]?.services === "true") &&
      (action(w) !== "trace" || w.selected.length > 0) &&
      (!trace || (!pending && job?.status === "ready" && !!result)) &&
      (!live ||
        (mode === "watch" && available(result?.data) && !!job && ["ready", "watching"].includes(job.status)))
  function dismiss() {
    setMenu(null)
    focus.current?.focus()
  }
  function show(modal: Modal) {
    setMenu(null)
    update({ modal })
  }
  useEffect(() => {
    if (!menu) return
    const onDown = (ev: PointerEvent) => {
      if (!ref.current?.contains(ev.target as Node)) setMenu(null)
    }
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.preventDefault()
        dismiss()
      }
    }
    document.addEventListener("pointerdown", onDown)
    document.addEventListener("keydown", onKey)
    return () => {
      document.removeEventListener("pointerdown", onDown)
      document.removeEventListener("keydown", onKey)
    }
  }, [menu])
  useEffect(() => setMenu(null), [w.screen])
  const project = w.name === "Untitled project" && !w.logs.length && !w.trees.length ? "Workspace" : w.name
  return (
    <header className="sp-top" ref={ref}>
      <div className="sp-row brand-zone">
        <div className="sp-brand">
          <Brand />
          <span>Sophy</span>
        </div>
        <button
          className="sp-row sp-crumbs project-picker"
          aria-label="Project menu"
          aria-expanded={menu === "project"}
          title={project}
          onClick={(e) => {
            focus.current = e.currentTarget
            setMenu(menu === "project" ? null : "project")
          }}
        >
          <Folder className="sp-icon" />
          <span className="sp-ellipsis">{project}</span>
          {!home && (
            <span className="sp-row sp-crumb-model sp-muted">
              <ChevronRight className="sp-icon" />
              {names[w.compat]}
            </span>
          )}
          <ChevronDown className="sp-icon" />
        </button>
        {host && (
          <span className="sp-pill sp-ellipsis" title={host}>
            SSH
          </span>
        )}
      </div>
      <div className="sp-actions toolbar-actions">
        {tools && (
          <button
            className="sp-icon-btn"
            aria-label={t("add")}
            title="Add files (Ctrl+I)"
            onClick={() => void chooseFiles()}
          >
            <FilePlus2 className="sp-icon" />
          </button>
        )}
        <label className="sp-pick theme-picker">
          <Contrast className="sp-icon" />
          <span aria-hidden>{w.theme.charAt(0).toUpperCase() + w.theme.slice(1)}</span>
          <ChevronDown className="sp-icon sp-caret" />
          <select
            aria-label="Appearance"
            value={w.theme}
            onChange={(e) => change({ theme: e.target.value as Theme })}
          >
            <option value="system">System</option>
            <option value="light">Light</option>
            <option value="dark">Dark</option>
          </select>
        </label>
        <button
          className="sp-icon-btn"
          aria-label="View settings"
          title="View settings"
          aria-expanded={menu === "view"}
          onClick={(e) => {
            focus.current = e.currentTarget
            setMenu(menu === "view" ? null : "view")
          }}
        >
          <PanelsTopLeft className="sp-icon" />
        </button>
        {tools && (
          <button
            className="sp-icon-btn"
            aria-label={t("inspect")}
            title="Analysis settings and files"
            aria-pressed={inspector}
            onClick={() => update({ inspector: !inspector })}
          >
            <PanelRight className="sp-icon" />
          </button>
        )}
        {tools ? (
          <button
            className="sp-btn"
            disabled={!ready}
            aria-label={t("export")}
            title={ready ? "Export results" : "Wait for a complete result"}
            onClick={() => (pinned ? showWatchExport(pinned.channel) : show("export"))}
          >
            <Download className="sp-icon" />
            <span className="sp-wide">Export</span>
          </button>
        ) : (
          <button
            className="sp-btn"
            title="Open project (Ctrl+O)"
            aria-label={t("open")}
            onClick={() => show("open")}
          >
            <FolderOpen className="sp-icon" />
            <span className="sp-wide">Open</span>
          </button>
        )}
      </div>
      {menu === "view" && (
        <section className="sp-popup" aria-label="View settings">
          <div className="sp-row sp-between">
            <h2>View settings</h2>
            <button className="sp-neutral-btn" aria-label="Close settings" onClick={dismiss}>
              <X className="sp-icon" />
            </button>
          </div>
          <label className="sp-row sp-between">
            Translucent panels
            <input type="checkbox" checked={glass} onChange={(e) => setGlass(e.target.checked)} />
          </label>
          <label className="sp-row sp-between">
            Reduce motion
            <input type="checkbox" checked={!motion} onChange={(e) => setMotion(!e.target.checked)} />
          </label>
          <div className="sp-row sp-between">
            Panel sizes
            <button className="sp-btn" onClick={reset}>
              Reset layout
            </button>
          </div>
          <p className="sp-hint sp-row">Drag a divider or use the arrow keys. Enter resets it.</p>
          {w.screen === "Traces" && (
            <button
              className="sp-row sp-btn"
              onClick={() => {
                dismiss()
                update({ publication: !publication })
              }}
            >
              <AlignVerticalSpaceAround className="sp-icon" />
              {publication ? "Back to chain traces" : "Publication figure"}
            </button>
          )}
          <button className="sp-row sp-btn" onClick={() => show("help")}>
            <CircleHelp className="sp-icon" />
            Keyboard shortcuts
          </button>
        </section>
      )}
      {menu === "project" && (
        <section className="sp-popup file-menu" aria-label="Project commands">
          <button onClick={() => show("new")}>
            <Plus className="sp-icon" />
            New project<kbd>Ctrl N</kbd>
          </button>
          <button onClick={() => show("open")}>
            <FolderOpen className="sp-icon" />
            Open project<kbd>Ctrl O</kbd>
          </button>
          <button onClick={() => show("save")}>
            <Save className="sp-icon" />
            Save project as<kbd>Ctrl S</kbd>
          </button>
          <hr />
          <button
            onClick={() => {
              dismiss()
              void chooseFiles()
            }}
          >
            <FilePlus2 className="sp-icon" />
            Add files<kbd>Ctrl I</kbd>
          </button>
          <button onClick={() => show("paths")}>
            <Folder className="sp-icon" />
            Enter paths
          </button>
          <button
            disabled={!tools}
            onClick={() => {
              dismiss()
              retry()
            }}
          >
            <RefreshCw className="sp-icon" />
            Reload inputs<kbd>Ctrl R</kbd>
          </button>
          <button disabled={!catalog} onClick={() => show("command")}>
            <Code2 className="sp-icon" />
            CLI request<kbd>Ctrl J</kbd>
          </button>
          <button disabled={!tools} onClick={() => show("options")}>
            <Settings2 className="sp-icon" />
            Analysis options<kbd>Ctrl ,</kbd>
          </button>
        </section>
      )}
    </header>
  )
}
