import { rememberProject } from "../lib/recents"
import { resetTracerUI } from "@/ice/TraceLayout"
import { useRef, useState } from "react"
import { FolderOpen, Globe2, HardDrive, LoaderCircle, Save, Server, Unplug } from "lucide-react"
import { Button } from "./ui/button"
import { Input } from "./ui/input"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog"
import { DialogError, PathField } from "./Options"
import { Field } from "./Common"
import { engine } from "@/lib/engine"
import { change, clearPreviews, get, retireSession, stop, update, useApp, type ToolStates } from "@/lib/store"
import { focusWatch } from "@/lib/followers"
import { openProject } from "@/lib/project"
import { initial, type Theme, type Workspace } from "@/lib/workspace"

const close = () => update({ modal: null, relocating: undefined })
export function ProjectDialog() {
  const { w, modal, host, catalog, relocating } = useApp()
  const [path, setPath] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [name, setName] = useState(modal === "new" ? "Untitled project" : w.name)
  const create = modal === "new",
    save = modal === "save"
  async function submit() {
    if (!catalog) return
    setError("")
    setBusy(true)
    try {
      if (save) {
        const workspace = { ...w, name }
        const { nav, rail, inspector, publication, tools } = get()
        await engine.save(path, { host, workspace, tools, layout: { nav, rail, inspector, publication } })
        const message = await rememberProject({ path })
        update({ w: workspace, notice: message || "Project saved", modal: null, relocating: undefined })
      } else {
        const restored = create
          ? { w: { ...initial, name, theme: w.theme, resources: w.resources }, tools: {}, layout: undefined }
          : openProject(await engine.open(path), catalog, host)
        const message = create ? "" : await rememberProject({ path, id: relocating })
        focusWatch()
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
          relocating: undefined,
          publication: false,
          ...restored.layout,
          modal: null,
          reload: s.reload + 1,
        }))
      }
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            {create
              ? "New project"
              : save
                ? "Save project as"
                : relocating
                  ? "Locate moved project"
                  : "Open project"}
          </DialogTitle>
          <DialogDescription>
            {save
              ? "Stores paths and settings locally. No samples or credentials are copied. Choose a new JSON file."
              : "This will replace the active workspace. Save your current settings first if you need them."}
          </DialogDescription>
        </DialogHeader>
        {(save || create) && (
          <Field label="Name">
            <Input aria-label="Project name" value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
        )}
        {!create && (
          <PathField
            label="Project path"
            local
            output={save}
            suggested="project.sophy.json"
            value={path}
            set={setPath}
          />
        )}
        <DialogError message={error} />
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={close}>
            Cancel
          </Button>
          <Button
            disabled={busy || !catalog || (!create && !path) || ((create || save) && !name.trim())}
            onClick={submit}
          >
            {busy ? "Working…" : create ? "Create project" : save ? "Save project" : "Open project"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

// Never resolve a local path against a remote home, or vice versa. Switching
// engines parks the old workspace in memory. Project I/O always remains local.
const parked = new Map<string, { w: Workspace; tools: ToolStates }>()
function Connection() {
  const { host, modal } = useApp()
  const [target, setTarget] = useState("")
  const [exe, setExe] = useState("sophy")
  const busy = modal === "connection"
  const cancelled = useRef(false)
  const [cancelling, setCancelling] = useState(false)
  const [error, setError] = useState("")
  function cancel() {
    if (host) return
    cancelled.current = true
    setCancelling(true)
  }
  async function connect() {
    if (get().modal) return
    cancelled.current = false
    setCancelling(false)
    update({ modal: "connection", error: "", notice: "" })
    setError("")
    try {
      await retireSession()
      if (cancelled.current) return
      const next = host ? "" : target.trim()
      const catalog = host ? await engine.disconnect() : await engine.connect(next, exe)
      // The SSH handshake cannot be interrupted halfway through a version
      // check. Keep the window isolated until the active host is known.
      if (!host && cancelled.current) {
        try {
          const local = await engine.disconnect()
          update({ catalog: local, notice: "Connection cancelled" })
          return
        } catch (e) {
          // The remote session remains active if dropping it failed.
          setError("Still connected. Try Disconnect again. " + String(e))
        }
      }
      const { w } = get()
      parked.set(host, { w, tools: get().tools })
      resetTracerUI()
      const workspace = { ...(parked.get(next)?.w ?? initial), theme: w.theme, screen: "Settings" as const }
      update({
        host: next,
        w: workspace,
        tools: parked.get(next)?.tools ?? {},
        reload: get().reload + 1,
        rail: true,
        inspector: false,
        catalog,
        error: "",
        notice: host ? "Disconnected" : "Connected",
        publication: false,
      })
    } catch (err) {
      if (cancelled.current) update({ notice: "Connection cancelled" })
      else setError(String(err))
    } finally {
      update({ modal: null })
    }
  }
  return (
    <section className="section setting">
      <h3>{host ? <Server /> : <HardDrive />}Compute location</h3>
      {busy && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open) cancel()
          }}
        >
          <DialogContent showCloseButton={false}>
            <DialogHeader>
              <DialogTitle className="row">
                <LoaderCircle className="animate-spin" size={16} />
                {host
                  ? "Returning to this computer"
                  : cancelling
                    ? "Cancelling connection"
                    : "Connecting via SSH"}
              </DialogTitle>
              <DialogDescription>
                {host
                  ? "Closing the server session."
                  : cancelling
                    ? "Waiting for the SSH handshake to finish before restoring the local workspace."
                    : "Verifying the Sophy version on " + target + ". The server keeps all data and exports."}
              </DialogDescription>
            </DialogHeader>
            {!host && (
              <DialogFooter>
                <Button variant="outline" disabled={cancelling} onClick={cancel}>
                  Cancel connection
                </Button>
              </DialogFooter>
            )}
          </DialogContent>
        </Dialog>
      )}
      <div>
        <p className="engine-name">{host || "This computer"}</p>
        <p className="hint">
          The server keeps its data and generated files. Connect using an existing OpenSSH configuration and
          key or agent. Server workspaces use server paths.
        </p>
        {!host && (
          <>
            <Field label="SSH host">
              <Input
                disabled={busy}
                placeholder="Alias or user@host"
                autoComplete="off"
                value={target}
                onChange={(e) => setTarget(e.target.value)}
              />
            </Field>
            <Field label="Executable">
              <Input
                disabled={busy}
                aria-label="Server executable"
                placeholder="sophy"
                value={exe}
                onChange={(e) => setExe(e.target.value)}
              />
            </Field>
          </>
        )}
        <DialogError message={error} />
        <Button
          size="sm"
          variant={host ? "outline" : "default"}
          disabled={busy || (!host && (!target.trim() || !exe))}
          onClick={connect}
        >
          {host ? <Unplug /> : <Globe2 />}
          {busy ? "Working…" : host ? "Disconnect" : "Connect via SSH"}
        </Button>
      </div>
    </section>
  )
}
function ResourcesForm() {
  const defaults = useApp((s) => s.catalog?.defaults)
  const resources = useApp((s) => s.w.resources)
  const host = useApp((s) => s.host)
  const [v, set] = useState({ ...defaults, ...resources })
  if (!defaults) return null
  const valid =
    Number.isSafeInteger(v.threads) &&
    v.threads! > 0 &&
    v.threads! <= 1024 &&
    Number.isSafeInteger(v.memory_limit) &&
    v.memory_limit! >= 65536 &&
    Number.isSafeInteger(v.temp_limit) &&
    v.temp_limit! >= 0 &&
    !!v.temp_dir
  const submit = () => {
    if (!valid) return
    const resources = {
      threads: v.threads,
      memory_limit: v.memory_limit,
      temp_dir: v.temp_dir,
      temp_limit: v.temp_limit,
    }
    change({ resources })
    update({ notice: "Resource settings applied" })
  }
  return (
    <section className="section setting">
      <h3>
        <HardDrive />
        Compute limits
      </h3>
      <div>
        {(["threads", "memory_limit", "temp_limit"] as const).map((key) => (
          <Field
            key={key}
            label={
              key === "threads"
                ? "Worker threads"
                : key === "memory_limit"
                  ? "Memory (MiB)"
                  : "Scratch space (MiB)"
            }
          >
            <Input
              type="number"
              min={key === "threads" ? 1 : 0}
              step={key === "threads" ? 1 : "any"}
              value={key === "threads" ? v.threads : (v[key] ?? 0) / 1048576}
              onChange={(e) =>
                set({ ...v, [key]: Number(e.target.value) * (key === "threads" ? 1 : 1048576) })
              }
            />
          </Field>
        ))}
        <div className="field">
          <span>Scratch directory</span>
          <PathField
            label={host ? "Server scratch directory" : "Scratch directory"}
            directory
            value={v.temp_dir || ""}
            set={(temp_dir) => set({ ...v, temp_dir })}
          />
        </div>
        {!valid && (
          <DialogError message="Choose 1–1024 workers, at least 0.0625 MiB of memory and a scratch directory." />
        )}
        <div className="row">
          <Button size="sm" disabled={!valid} onClick={submit}>
            Apply limits
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              change({ resources: {} })
              set({ ...defaults })
            }}
          >
            Engine defaults
          </Button>
        </div>
      </div>
    </section>
  )
}

export function Preferences() {
  const { w, catalog, host } = useApp()
  return (
    <div className="settings">
      <h2>Preferences</h2>
      <section className="section setting">
        <h3>
          <FolderOpen />
          Workspace
        </h3>
        <div>
          <Field label="Project name">
            <Input value={w.name} onChange={(e) => change({ name: e.target.value })} />
          </Field>
          <Field label="Theme">
            <select value={w.theme} onChange={(e) => change({ theme: e.target.value as Theme })}>
              <option value="system">System</option>
              <option value="dark">Dark</option>
              <option value="light">Light</option>
            </select>
          </Field>
          <div className="row">
            <Button size="sm" variant="outline" onClick={() => update({ modal: "open" })}>
              <FolderOpen />
              Open project
            </Button>
            <Button size="sm" variant="outline" onClick={() => update({ modal: "save" })}>
              <Save />
              Save as
            </Button>
          </div>
        </div>
      </section>
      <Connection />
      {catalog && <ResourcesForm key={host} />}
      <p className="hint">Sophy v{catalog?.version} · English · Tauri 2</p>
    </div>
  )
}
