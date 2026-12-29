import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { getCurrentWebview } from "@tauri-apps/api/webview"
import { open } from "@tauri-apps/plugin-dialog"
import type { ColumnJob, Task } from "./engine"
import { readColumns } from "./columns"
import { addFiles, change, failure, get, run, stop, update, useApp } from "./store"
import { action, columnTask, makeTask, needsInterval, type Kind } from "./workspace"

export async function chooseFiles(kind?: Kind) {
  if (get().modal) return
  if (get().host) {
    update({ modal: "paths", forcedKind: kind })
    return
  }
  try {
    const files = await open({ multiple: true, title: "Add posterior files" })
    if (files && !get().host && !get().modal) addFiles(files, kind)
  } catch (err) {
    failure(err)
  }
}
export function useDrop() {
  const [over, setOver] = useState(false)
  useEffect(() => {
    const ready = getCurrentWebview()
      .onDragDropEvent((e) => {
        setOver(!get().modal && !get().host && (e.payload.type === "enter" || e.payload.type === "over"))
        if (e.payload.type !== "drop") return
        if (get().modal || document.querySelector('[role="dialog"]')) return
        if (get().host) failure("Use server paths while connected to SSH.")
        else addFiles(e.payload.paths)
      })
      .catch(failure)
    return () => {
      void ready.then((cancel) => cancel?.())
    }
  }, [])
  return over
}
export function useTheme() {
  const theme = useApp((s) => s.w.theme)
  const [dark, setDark] = useState(false)
  useEffect(() => {
    const matcher = window.matchMedia("(prefers-color-scheme: dark)")
    const apply = () => {
      const d = theme === "dark" || (theme === "system" && matcher.matches)
      document.documentElement.classList.toggle("dark", d)
      setDark(d)
    }
    apply()
    matcher.addEventListener("change", apply)
    return () => matcher.removeEventListener("change", apply)
  }, [theme])
  return dark
}
export function useTask() {
  const w = useApp((s) => s.w)
  const catalog = useApp((s) => s.catalog)
  const plotWidth = useApp((s) => s.plotWidth)
  const publication = useApp((s) => s.publication)
  return useMemo(() => {
    if (!catalog) return
    const task = makeTask(w, catalog)
    if (w.screen === "Traces" && !publication) {
      task.columns = w.selected.slice(0, 1)
      task.options.workspace = "true"
      // Other analysis panels can keep their own export and table options.
      for (const key of [
        "tag",
        "combined",
        "independent",
        "short",
        "oneline",
        "marginal",
        "fields",
        "diagnostic-step",
        "column-batch",
      ])
        delete task.options[key]
      // Bound total chart points even when many chains are visible. Only
      // drawing resolution changes; summary statistics use the complete data.
      task.options["preview-width"] = String(
        Math.max(
          4,
          Math.min(2048, Math.round(plotWidth), Math.floor(45000 / Math.max(1, task.inputs.length))),
        ),
      )
    }
    return task
  }, [w, catalog, plotWidth, publication])
}
export function usePreview() {
  const task = useTask()
  const w = useApp((s) => s.w)
  const reload = useApp((s) => s.reload)
  const manual = useApp((s) => s.manual)
  const publication = useApp((s) => s.publication)
  const render = !manual && publication && !!task && ["trace", "analyse", "demography"].includes(task.action)
  const watch = !manual && w.screen === "Monitor" && w.follow
  const ready =
    task &&
    !needsInterval(w) &&
    !["Dashboard", "Settings"].includes(w.screen) &&
    (task.inputs.length || task.options.services === "true") &&
    (action(w) !== "trace" || w.selected.length)
  const key = manual ? JSON.stringify(manual) : ready ? JSON.stringify(task) : ""
  useLayoutEffect(() => {
    // Changes are coalesced before dispatch, including slider drags.
    if (get().modal === "connection" || (get().modal === "export" && get().mode === "export")) return
    if (!key) {
      stop()
      update({ snapshotKey: undefined })
      return
    }
    const next: Task = JSON.parse(key)
    const stable = JSON.stringify([
      watch,
      render,
      reload,
      get().host,
      { ...next, options: { ...next.options, "preview-width": undefined } },
    ])
    const keep = !!(next.options?.workspace && get().result && get().snapshotKey === stable)
    stop(!keep)
    update({ snapshotKey: stable, pending: true, notice: "" })
    const timer = setTimeout(() => {
      if (get().mode !== "export" && get().modal !== "connection") {
        run(next, watch ? "watch" : "preview", render ? "render" : undefined, keep)
      }
    }, 230)
    return () => clearTimeout(timer)
  }, [key, reload, render, watch, manual])
}

const pageSize = 100
const noNames: string[] = []

export function useColumns(search: string, offset: number, autoSelect = true) {
  const reload = useApp((s) => s.reload)
  const host = useApp((s) => s.host)
  const blocked = useApp((s) => s.modal === "connection" || !!s.manual)
  const [attempt, setAttempt] = useState(0)
  const [last, setLast] = useState<{ token: symbol; job?: ColumnJob }>()
  const release = useRef<() => void>(() => {})
  const task = useTask()
  const key = !blocked && task?.inputs.length ? JSON.stringify(columnTask(task)) : ""
  // A -> B -> A still requires a fresh A. Include the backend session even
  // when the project references identical paths on two machines.
  const token = useMemo(() => Symbol(), [key, offset, search, host, reload, attempt, autoSelect])
  useLayoutEffect(() => {
    if (!key) return
    let abort: (() => void) | undefined
    const timer = setTimeout(
      () => {
        if (get().modal === "connection" || get().host !== host) return
        abort = readColumns({ task: JSON.parse(key), offset, limit: pageSize, search }, (job) => {
          const s = get()
          if (s.modal === "connection" || s.manual || s.reload !== reload || s.host !== host) return
          if (
            job.status !== "running" &&
            (!s.catalog || JSON.stringify(columnTask(makeTask(s.w, s.catalog))) !== key)
          )
            return
          setLast({ token, job })
          if (
            job.status === "ready" &&
            autoSelect &&
            !search &&
            !offset &&
            !s.w.selected.length &&
            job.result?.names.length
          )
            change({ selected: [job.result.names[0]] })
          if (job.status === "failed" && autoSelect && !search && !offset && s.w.screen !== "Monitor")
            failure(job.error || "Column query failed")
        })
      },
      search ? 160 : 0,
    )
    const stopRead = () => {
      clearTimeout(timer)
      abort?.()
    }
    release.current = () => {
      stopRead()
      setLast({ token })
    }
    return stopRead
  }, [token, key, offset, search, host, reload, autoSelect])
  const current = last?.token === token ? last : undefined
  const job = current?.job
  const status = !key ? "idle" : !current ? "waiting" : (job?.status ?? "cancelled")
  const page = status === "ready" ? job?.result : null
  const error = status === "failed" ? job?.error || "Column query failed" : ""
  return {
    token,
    status,
    indexes: page?.indexes,
    names: page?.names ?? noNames,
    total: page?.total ?? 0,
    delphy: page?.delphy ?? false,
    pageSize,
    loading: status === "waiting" || status === "running",
    progress: job?.progress,
    elapsed: job?.elapsed_ms ?? 0,
    error,
    cancel: () => release.current(),
    retry: () => {
      if (error && error === get().error) update({ error: "" })
      setAttempt((n) => n + 1)
    },
  }
}
