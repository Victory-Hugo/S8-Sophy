import { useState } from "react"
import { open } from "@tauri-apps/plugin-dialog"
import { FolderOpen } from "lucide-react"
import { Button } from "../components/ui/button"
import { Input } from "../components/ui/input"
import { Field } from "../components/Common"
import { PathField } from "../components/Options"
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "../components/ui/dialog"
import { exportPaths } from "../lib/exportPaths"
import { get, stop, update, useApp, failure } from "../lib/store"
import {
  beginWatch,
  cancelWatchExport,
  endWatch,
  publishWatch,
  showWatchExport,
  type Watch,
} from "../lib/followers"
import { fileName, guessKind, makeTask } from "../lib/workspace"

export function AddWatch({ close }: { close: () => void }) {
  const { w, host, catalog } = useApp()
  const [paths, edit] = useState("")
  const [title, name] = useState("")
  const [column, select] = useState("")
  const [error, explain] = useState("")
  const current = w[w.monitorKind].filter((s) => s.enabled)
  const [borrow, choose] = useState(current.length > 0)
  const list = borrow ? current.map((s) => s.path) : paths.split(/\r?\n/).filter((s) => s.trim())
  async function browse() {
    try {
      const files = await open({ multiple: true, title: "Follow posterior files" })
      if (files?.length) edit(files.join("\n"))
    } catch (e) {
      explain(String(e))
    }
  }
  const trees = borrow ? w.monitorKind === "trees" : list.length > 0 && guessKind(list[0]) === "trees"
  function start() {
    if (!list.length || !catalog) return
    const task = makeTask(w, catalog)
    if (!borrow) {
      if (list.some((s) => (guessKind(s) === "trees") !== trees))
        return explain("Choose either logs or trees.")
      if (new Set(list).size !== list.length) return explain("Use each file only once.")
      task.inputs = list
      task.chain_burnin = {}
      task.options = trees ? {} : { "curve-points": "32" }
      task.columns = !trees && column.trim() ? [column.trim()] : []
    } else {
      // Only the selected parameter is pinned. The full project can continue
      // to page all configured columns without sharing a worker.
      task.columns = trees ? [] : task.columns.slice(0, 1)
      for (const key of ["snapshots", "snapshot-config", "cutoffs", "follow"]) delete task.options[key]
    }
    try {
      const slots = borrow ? current.map((s, i) => s.slot ?? i + 1) : list.map((_, i) => i + 1)
      beginWatch({ task, name: title.trim() || fileName(list[0]), project: w.name, slots })
      close()
    } catch (e) {
      explain(String(e))
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add task</DialogTitle>
          <DialogDescription>
            Monitor files {host ? "on the SSH server" : "on this device"} while you switch views or projects.
            The watcher stops when you close Sophy or change servers.
          </DialogDescription>
        </DialogHeader>
        <Field label="Task name">
          <Input
            aria-label="Task name"
            value={title}
            placeholder={list.length ? fileName(list[0]) : "Use file name"}
            onChange={(e) => name(e.target.value)}
          />
        </Field>
        <Field label="Source">
          <select
            aria-label="Task source"
            value={borrow ? "current" : "files"}
            onChange={(e) => choose(e.target.value === "current")}
          >
            {current.length > 0 && (
              <option value="current">Pin current files and first selected parameter</option>
            )}
            <option value="files">Other files</option>
          </select>
        </Field>
        {!borrow && (
          <>
            <Field label="File paths">
              <textarea
                aria-label="Task paths"
                rows={3}
                value={paths}
                placeholder="One file per line, in chain order"
                onChange={(e) => edit(e.target.value)}
              />
            </Field>
            {!host && (
              <Button variant="outline" onClick={browse}>
                <FolderOpen />
                Choose task files
              </Button>
            )}
            {!trees && (
              <Field label="Parameter">
                <Input
                  aria-label="Task parameter"
                  value={column}
                  placeholder="Column name"
                  onChange={(e) => select(e.target.value)}
                />
              </Field>
            )}
            {!trees && (
              <span className="hint">
                Enter one column to keep the watcher small. Leave blank to follow the first numeric parameter.
                Use uncompressed files for live updates.
              </span>
            )}
          </>
        )}
        <p className="hint">
          {list.length} files · {trees ? "Trees" : "Logs"} · Project burn-in and thinning apply.
        </p>
        {error && (
          <div role="alert" className="alert">
            {error}
          </div>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button disabled={!list.length || !catalog} onClick={start}>
            Start monitoring
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

export function SaveWatch({ item }: { item: Watch }) {
  const suggested = exportPaths(item.task, "json").defaults.primary
  const [path, edit] = useState(suggested)
  const [error, explain] = useState("")
  const progress = item.exportJob?.progress
  const close = () => {
    if (!item.exporting) showWatchExport()
  }
  function write() {
    void publishWatch(item, path).catch((e) => explain(String(e)))
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent showCloseButton={!item.exporting}>
        <DialogHeader>
          <DialogTitle>Export {item.name}</DialogTitle>
          <DialogDescription>
            Save generation {String(item.frame?.generation)} and its chain cutoffs to JSON. Only this watcher
            restarts after export.
          </DialogDescription>
        </DialogHeader>
        {item.exporting ? (
          <div role="status" className="grid gap-2">
            <span className="truncate" title={path}>
              {path}
            </span>
            <span>
              {progress?.stage || "Exporting snapshot"} {progress?.done}
              {progress?.total ? " / " + progress.total : ""}
            </span>
            <progress
              aria-label="Snapshot export progress"
              value={progress?.total ? progress.done : undefined}
              max={progress?.total || 1}
            />
          </div>
        ) : (
          <PathField label="Primary output" value={path} set={edit} suggested={suggested} output />
        )}
        {error && (
          <div className="alert" role="alert">
            {error}
          </div>
        )}
        <DialogFooter>
          <Button
            variant="outline"
            disabled={item.exporting && item.cancelRequested}
            onClick={item.exporting ? () => cancelWatchExport(item) : close}
          >
            {item.exporting ? (item.cancelRequested ? "Cancelling…" : "Cancel export") : "Close"}
          </Button>
          <Button disabled={!path || item.exporting || !!item.error} onClick={write}>
            {item.exporting ? "Exporting…" : "Export snapshot"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

export type CancelTarget = { watch?: Watch; id?: number; name: string; project: string; identity: string }
export function ConfirmStop({ target, close }: { target: CancelTarget; close: () => void }) {
  function confirm() {
    const { watch, id } = target
    if (watch) void endWatch(watch).catch(failure)
    else if (id != null && id === get().job?.id && get().w.screen === "Monitor" && get().mode === "watch") {
      stop()
      update({ notice: "Monitor stopped" })
    } else failure("The job changed. Select the new task to stop it.")
    close()
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Stop monitoring {target.name}?</DialogTitle>
          <DialogDescription>
            {target.project} · Task {target.identity}. This closes only the Sophy watcher. External samplers
            and source files are unaffected.
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={close}>
            Keep watching
          </Button>
          <Button variant="destructive" onClick={confirm}>
            Stop monitoring
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
