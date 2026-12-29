import {useState} from "react"
import {
  Activity, AreaChart, ChartNoAxesCombined, CircleStop, FileInput, FilePlus2,
  FolderOpen, GitMerge, LayoutDashboard, LoaderCircle, Moon, PanelLeft, PanelRight,
  Radio, RefreshCw, Settings2, SlidersHorizontal, Sun, TableProperties, Waypoints,
  type LucideIcon,
} from "lucide-react"
import {Button} from "./components/ui/button"
import {Input} from "./components/ui/input"
import {Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle} from "./components/ui/dialog"
import {ErrorBar, IconButton} from "./components/Common"
import {Inspector} from "./components/Inspector"
import {Parameters} from "./components/Parameters"
import {Results} from "./components/Results"
import {chooseFiles, useDrop, usePreview, useTheme} from "./lib/hooks"
import {addFiles, change, retry, stop, update, useApp} from "./lib/store"
import {action, fileName, kind, names, screens, type Screen} from "./lib/workspace"
import {bytes, display} from "./lib/format"

const icons: Record<Screen, LucideIcon> = {
  Dashboard: LayoutDashboard, Traces: Activity, Estimates: TableProperties,
  Distributions: AreaChart, Diagnostics: ChartNoAxesCombined, Demography: Waypoints,
  Trees: GitMerge, Combine: FileInput, Monitor: Radio, Settings: Settings2,
}

function SideNav() {
  const screen = useApp(s => s.w.screen)
  const expanded = useApp(s => s.nav)
  const host = useApp(s => s.host)
  return <nav aria-label="Workspaces" className={expanded ? "" : "compact"}>
    <div className="brand">
      <svg width="28" height="28" viewBox="0 0 32 32" fill="none" aria-hidden>
        <path d="M2 16h6m0-8v16M8 8h9m0-5v10m0-10h9m-9 10h9M8 24h9m0-5v10m0-10h9m-9 10h9" stroke="currentColor" strokeWidth="2.25" strokeLinejoin="round"/>
        {[3, 13, 19, 29].map(y => <circle key={y} cx="27" cy={y} r="2.6" fill="currentColor"/>)}
      </svg>
      <span>Sophy</span>
    </div>
    {screens.map(name => {
      const Icon = icons[name]
      return <div key={name} className={name === "Settings" ? "bottom" : ""}>
        {name === "Traces" && <div className="nav-caption">Analysis</div>}
        {name === "Combine" && <div className="nav-caption">Tools</div>}
        <button aria-current={screen === name ? "page" : undefined} className="nav-item" title={name} aria-label={name}
          onClick={() => change({screen: name})}><Icon/><span>{name}</span></button>
      </div>
    })}
    <div className="connection" title={host || "Local engine"}><span className="dot"/><span className="truncate">{host || "Local engine"}</span></div>
  </nav>
}
function TopBar({dark}: {dark: boolean}) {
  const w = useApp(s => s.w)
  const nav = useApp(s => s.nav)
  const inspector = useApp(s => s.inspector)
  const hasTools = !["Dashboard","Settings"].includes(w.screen)
  return <header>
    <IconButton label="Toggle navigation" onClick={() => update({nav: !nav})}><PanelLeft/></IconButton>
    <span className="project-name truncate">{w.name}</span>
    <span className="separator">/</span><h1>{w.screen}</h1>
    <div className="spacer"/>
    {hasTools && <IconButton label="Reload inputs" onClick={retry}><RefreshCw/></IconButton>}
    <IconButton label={dark ? "Light theme" : "Dark theme"} onClick={() => change({theme: dark ? "light" : "dark"})}>{dark ? <Sun/> : <Moon/>}</IconButton>
    <Button size="sm" onClick={() => chooseFiles()}><FilePlus2/>Add files</Button>
    {hasTools && <IconButton label="Toggle properties" aria-pressed={inspector} onClick={() => update({inspector: !inspector})}><PanelRight/></IconButton>}
  </header>
}
function Welcome() {
  const w = useApp(s => s.w)
  return <div className="welcome">
    <div className="kicker">Sophy · Summaries of Phylogenies</div>
    <h2>Posterior workspace</h2>
    <p>Inspect chains, compare distributions and summarise posterior trees.</p>
    <div className="drop-target">
      <FolderOpen size={32} strokeWidth={1.45}/>
      <strong>Drop logs or trees here</strong>
      <span className="hint">Delimited logs, NEXUS, Newick and gzip</span>
      <div className="row">
        <Button size="sm" onClick={() => chooseFiles()}><FilePlus2/>Browse files</Button>
        <Button size="sm" variant="outline" onClick={() => update({modal: "paths"})}>Enter paths</Button>
      </div>
    </div>
    {(w.logs.length + w.trees.length > 0) && <div className="file-overview">
      <div className="section-title">Project files</div>
      {(["logs","trees"] as const).map(key => w[key].map((s, i) =>
        <button className="file-item" key={key + s.path} title={s.path} onClick={() => change({screen: key === "logs" ? "Traces" : "Trees"})}>
          <span>{key === "logs" ? "Chain" : "Trees"} {i + 1}</span><strong className="truncate">{fileName(s.path)}</strong>
          <span>{s.enabled ? "Included" : "Excluded"}</span>
        </button>))}
    </div>}
  </div>
}
function Status() {
  const {job, pending, notice, catalog, error, w} = useApp()
  const p = job?.progress
  return <footer role="status">
    {pending ? <><LoaderCircle size={14} className="animate-spin"/><span>{p?.stage || "Starting"}</span>
      {p && <progress max={p.total ?? 1} value={p.total ? p.done : undefined}/>}
      {p && <span>{p.done}{p.total ? " / " + p.total : ""}</span>}
      <Button size="xs" variant="ghost" onClick={() => stop(false)}><CircleStop/>Cancel</Button></>
      : <span>{error ? "Review error" : notice || (job ? "Complete" : catalog ? "Ready" : "Connecting")}</span>}
    {job && <><span>{Math.round(job.elapsed_ms)} ms</span><span>{bytes(job.bytes)}</span></>}
    <div className="spacer"/>
    <span>{names[w.compat]}</span><span>Thin ×{w.thin}</span>
    <span>v{catalog?.version ?? "…"}</span>
  </footer>
}
function PathDialog() {
  const visible = useApp(s => s.modal === "paths")
  const [text, setText] = useState("")
  function close() { update({modal: null}); setText("") }
  return <Dialog open={visible} onOpenChange={open => {if (!open) close()}}>
    <DialogContent>
      <DialogHeader><DialogTitle>Add files by path</DialogTitle>
        <DialogDescription>Enter one path per line in chain order. Paths are passed directly to Sophy.</DialogDescription>
      </DialogHeader>
      <textarea rows={6} aria-label="File paths" value={text} onChange={e => setText(e.target.value)}/>
      <DialogFooter>
        <Button variant="outline" onClick={close}>Cancel</Button>
        <Button disabled={!text.trim()} onClick={() => {addFiles(text.split(/\r?\n/).filter(Boolean)); close()}}>Import</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
}
function Preferences() {
  const w = useApp(s => s.w)
  const catalog = useApp(s => s.catalog)
  return <div className="welcome">
    <h2>Settings</h2>
    <section className="section">
      <div className="section-title">Workspace</div>
      <label className="field"><span>Project name</span><Input value={w.name} onChange={e => change({name: e.target.value})}/></label>
      <label className="field"><span>Theme</span><select value={w.theme} onChange={e => change({theme: e.target.value as typeof w.theme})}>
        <option value="system">System</option><option value="dark">Dark</option><option value="light">Light</option>
      </select></label>
    </section>
    <section className="section">
      <div className="section-title">Rust engine</div>
      <p>Worker threads · {display(catalog?.defaults.threads)}</p>
    </section>
  </div>
}
export function App() {
  const dark = useTheme()
  const over = useDrop()
  const {w, inspector, rail} = useApp()
  const hasParams = ["analyse", "trace", "monitor"].includes(action(w))
  const loaded = w[kind(w)].some(s => s.enabled)
  usePreview()
  return <div className="app">
    <SideNav/>
    <div className="main">
      <TopBar dark={dark}/>
      <ErrorBar/>
      <main>
        {w.screen === "Settings" ? <Preferences/> : w.screen === "Dashboard" ? <Welcome/> : <>
          {loaded && hasParams && <div className={rail ? "param-container" : "hidden"}><Parameters/></div>}
          <div className="work">
            {loaded && hasParams && <IconButton label="Toggle parameters" className="toggle-params" onClick={() => update({rail: !rail})}><SlidersHorizontal/></IconButton>}
            {loaded ? <Results dark={dark}/> : <Welcome/>}
          </div>
          {inspector && <Inspector/>}
        </>}
      </main>
      <Status/>
    </div>
    <PathDialog/>
    {over && <div className="drop-overlay">Release to add posterior files</div>}
  </div>
}
