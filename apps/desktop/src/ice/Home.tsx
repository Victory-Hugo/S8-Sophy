import { useEffect, useState } from "react"
import { Activity, ArrowUpRight, FilePlus, FolderOpen, Search, Trash2, Upload, Server } from "lucide-react"
import { rpc } from "../lib/engine"
import { chooseFiles } from "../lib/hooks"
import { clearPreviews, failure, get, stop, update, useApp } from "../lib/store"
import { resetTracerUI } from "./TraceLayout"
import { openProject } from "../lib/project"
import { type Screen } from "../lib/workspace"
import { Brand, icons, navigate, toolNames } from "./Shell"
import { rememberProject } from "../lib/recents"

interface Recent {
  id: string
  name: string
  updated: number
  screen: Screen
  available: boolean
  chains: number
  remote: boolean
}
export function Home() {
  const host = useApp((s) => s.host)
  const catalog = useApp((s) => s.catalog)
  const modal = useApp((s) => s.modal)
  const hasFiles = useApp((s) => !!(s.w.logs.length || s.w.trees.length))
  const [projects, setProjects] = useState<Recent[]>([])
  const [filter, setFilter] = useState("")
  const [searching, setSearching] = useState(false)
  const [problem, setProblem] = useState("")
  const [revision, bump] = useState(0)
  useEffect(() => {
    let active = true
    if (!modal)
      void rpc<Recent[]>("recent_list")
        .then((data) => {
          if (active) {
            setProjects(data)
            setProblem("")
          }
        })
        .catch((e) => {
          if (active) setProblem(String(e))
        })
    return () => {
      active = false
    }
  }, [revision, modal])
  async function open(item: Recent) {
    if (!catalog || get().modal) return
    update({ modal: "recent" })
    try {
      const restored = openProject(await rpc("recent_open", { id: item.id }), catalog, host)
      const message = await rememberProject({ id: item.id })
      stop()
      clearPreviews()
      resetTracerUI()
      update((s) => ({
        w: restored.w,
        tools: restored.tools ?? {},
        inspector: false,
        rail: true,
        error: "",
        notice: message,
        publication: false,
        ...restored.layout,
        modal: null,
        reload: s.reload + 1,
      }))
    } catch (e) {
      update({ modal: null })
      failure(e)
    }
  }
  async function forget(id: string) {
    try {
      await rpc("recent_forget", { id })
      bump((i) => i + 1)
    } catch (e) {
      failure(e)
    }
  }
  const filtered = projects.filter((p) => p.name.toLowerCase().includes(filter.toLowerCase()))
  return (
    <section className="sp-page sp-home" aria-labelledby="welcome">
      <div className="sp-hero">
        <div className="sp-intro">
          <Brand />
          <h1 id="welcome">Sophy</h1>
          <p>Summaries of Phylogenies</p>
          <button className="sp-btn" onClick={() => navigate("Monitor")}>
            <Activity className="sp-icon" />
            View live monitor
          </button>
        </div>
        <div className="sp-import">
          <Upload className="sp-icon" />
          <h2>{host ? "Add server files" : "Drop files here"}</h2>
          <p>{host ? "Data stays on the server" : "LOG, TREES and NEXUS"}</p>
          <button
            className="sp-btn"
            id="browse"
            data-weight="primary"
            title="Browse files (Ctrl+I)"
            aria-label={host ? "Enter server paths" : "Browse files"}
            onClick={() => void chooseFiles()}
          >
            <FolderOpen className="sp-icon" />
            {host ? "Enter paths" : "Choose files"}
          </button>
          {!host && (
            <button
              className="sp-hint path-link"
              onClick={() => update({ modal: "paths", forcedKind: undefined })}
            >
              Enter paths
            </button>
          )}
        </div>
      </div>
      <div className="sp-row sp-between sp-recent-title">
        <h2>Recent projects</h2>
        <div className="sp-row">
          {searching && (
            <input
              autoFocus
              type="search"
              className="sp-field"
              aria-label="Filter recent projects"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Find a project"
            />
          )}
          <button
            className="sp-neutral-btn"
            title="Filter recent projects"
            aria-label="Search projects"
            aria-pressed={searching}
            onClick={() => {
              setFilter("")
              setSearching(!searching)
            }}
          >
            <Search className="sp-icon" />
          </button>
          <button
            className="sp-neutral-btn"
            title="New project (Ctrl+N)"
            aria-label="New project"
            onClick={() => update({ modal: "new" })}
          >
            <FilePlus className="sp-icon" />
          </button>
        </div>
      </div>
      {problem && (
        <p role="alert" className="sp-warning">
          Recent projects unavailable. {problem}
        </p>
      )}
      {filtered.length ? (
        <div className="sp-projects">
          {filtered.map((item) => {
            const Icon = icons[item.screen] ?? Activity
            return (
              <article key={item.id} className="sp-card sp-project">
                <div className="sp-row sp-between">
                  <span className="sp-emblem">
                    <Icon className="sp-icon" />
                  </span>
                  <span className="sp-row">
                    <time className="sp-hint" title={new Date(item.updated).toLocaleString()}>
                      {new Date(item.updated).toLocaleString("en-US", {
                        month: "short",
                        day: "numeric",
                        hour: "numeric",
                        minute: "2-digit",
                      })}
                    </time>
                    <button
                      className="sp-neutral-btn"
                      title="Forget project · keep the file"
                      aria-label={"Remove " + item.name + " from recent projects"}
                      onClick={() => void forget(item.id)}
                    >
                      <Trash2 className="sp-icon" />
                    </button>
                  </span>
                </div>
                <button
                  className="sp-row sp-between open-recent"
                  title={item.name}
                  onClick={() =>
                    item.available ? void open(item) : update({ modal: "open", relocating: item.id })
                  }
                >
                  <span className="sp-ellipsis">
                    <strong className="sp-ellipsis">{item.name}</strong>
                    <span className={item.available ? "sp-muted" : "sp-warning"}>
                      {item.available
                        ? (item.remote ? "SSH · " : "") +
                          (toolNames[item.screen] ?? item.screen) +
                          " · " +
                          item.chains +
                          " " +
                          (item.chains === 1 ? "chain" : "chains")
                        : "File moved · Locate project"}
                    </span>
                  </span>
                  <ArrowUpRight className="sp-icon" />
                </button>
              </article>
            )
          })}
        </div>
      ) : (
        <section className="sp-card empty-projects">
          <div>
            <strong>
              {projects.length
                ? "No matching projects"
                : hasFiles
                  ? "Save this workspace for later"
                  : "No recent projects"}
            </strong>
            <p className="sp-muted">
              {projects.length
                ? "Try a different name."
                : "Projects you open or save on this device will appear here."}
            </p>
          </div>
          <div className="sp-row">
            <button className="sp-btn" onClick={() => update({ modal: hasFiles ? "save" : "open" })}>
              <FolderOpen className="sp-icon" />
              {hasFiles ? "Save project" : "Open project"}
            </button>
            <button className="sp-btn" onClick={() => navigate("Settings")}>
              <Server className="sp-icon" />
              {host ? "SSH settings" : "Connect via SSH"}
            </button>
          </div>
        </section>
      )}
    </section>
  )
}
