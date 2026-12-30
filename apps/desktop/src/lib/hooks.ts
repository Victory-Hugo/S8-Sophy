import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { getCurrentWebview } from "@tauri-apps/api/webview"
import { open } from "@tauri-apps/plugin-dialog"
import type { ColumnJob, Task } from "./engine"
import { showMainWindow } from "./engine"
import { emptyTemporal } from "./analysis"
import { figureDefaults } from "./figureView"
import { readColumns } from "./columns"
import {
  addFiles,
  change,
  failure,
  get,
  previewIdentity,
  stablePreview,
  run,
  showPreview,
  stop,
  update,
  useApp,
} from "./store"
import { action, columnTask, makeTask, needsInterval, tracerTask, type Kind } from "./workspace"

// The dashboard can be used as soon as React commits. Never await the
// engine, recent files, a remote volume or the end of an animation here.
export function useLaunch() {
  useEffect(() => {
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(reveal)
    })
    // Some hidden WebViews pause requestAnimationFrame until shown.
    const fallback = window.setTimeout(reveal, 96)
    function cancel() {
      clearTimeout(fallback)
      cancelAnimationFrame(frame)
    }
    function reveal() {
      cancel()
      const intro = document.getElementById("sophy-launch")
      const shown = showMainWindow()
      void shown?.catch(failure)
      if (!intro) return
      intro.setAttribute("inert", "")
      if (
        !shown ||
        intro.classList.contains("still") ||
        matchMedia("(prefers-reduced-motion: reduce)").matches
      ) {
        intro.remove()
        return
      }
      // WebView2 can spend a few hundred ms creating the first visible
      // surface. Advance only on delivered frames so that time cannot
      // consume the entire transition before the first frame is seen.
      const mark = intro.querySelector("img")
      let previous = 0
      let elapsed = 0
      function fade(now: number) {
        if (!intro?.isConnected) return
        if (previous) elapsed += Math.min(now - previous, 34)
        previous = now
        if (elapsed >= 250) return intro.remove()
        const progress = elapsed / 250
        intro.style.opacity = String(1 - progress)
        if (mark) mark.style.scale = String(1 + 0.18 * progress)
        frame = requestAnimationFrame(fade)
      }
      frame = requestAnimationFrame(fade)
    }
    return cancel
  }, [])
}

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
    if (w.screen !== "Traces") return task
    const active = tracerTask(w, task, plotWidth, publication)
    if (publication) Object.assign(active.options, figureDefaults(w, active))
    return active
  }, [w, catalog, plotWidth, publication])
}
export function usePreview() {
  const task = useTask()
  const w = useApp((s) => s.w)
  const reload = useApp((s) => s.reload)
  const manual = useApp((s) => s.manual)
  const host = useApp((s) => s.host)
  const publication = useApp((s) => s.publication)
  const render = !manual && publication && !!task && ["trace", "analyse", "demography"].includes(task.action)
  const watch = !manual && w.screen === "Monitor" && w.follow
  const tracer = w.screen === "Traces" && !publication && !manual
  const table = tracer && (w.tracerTab ?? "estimates") === "estimates" && w.selected.length > 1
  const ready =
    task &&
    !needsInterval(w) &&
    !emptyTemporal(w) &&
    !["Dashboard", "Settings"].includes(w.screen) &&
    (task.inputs.length || task.options.services === "true") &&
    (action(w) !== "trace" || w.selected.length) &&
    !(task.action === "annotate" && task.options.topology === "target" && !task.options.target) &&
    !(tracer && w.tracerTab === "joint" && w.selected.length < 2) &&
    !table
  const key = manual ? JSON.stringify(manual) : ready ? JSON.stringify(task) : ""
  useLayoutEffect(() => {
    const state = get()
    if (state.modal === "connection" || (state.modal === "export" && state.mode === "export")) return
    if (!key) {
      stop()
      update({ snapshotKey: undefined })
      return
    }
    const next: Task = JSON.parse(key)
    const identity = previewIdentity(host, reload, watch, render)
    const stable = stablePreview(identity, next)
    const cacheKey = !manual && !watch && next.action !== "monitor" ? identity + key : undefined
    if (cacheKey && showPreview(cacheKey, stable)) return
    const keep = !!(next.options?.workspace && state.result && state.snapshotKey === stable)
    const submit = () => {
      if (get().mode !== "export" && get().modal !== "connection")
        run(next, watch ? "watch" : "preview", render ? "render" : undefined, keep, cacheKey)
    }
    // Pointer drags do not change the committed selection. There is no
    // debounce or fixed poll wait on the interactive Tracer path.
    if (tracer) {
      update({ snapshotKey: stable })
      run(next, "preview", undefined, keep, cacheKey)
      return
    }
    stop(!keep)
    update({ snapshotKey: stable, pending: true, notice: "" })
    const timer = setTimeout(submit, manual ? 0 : 120)
    return () => clearTimeout(timer)
  }, [key, reload, render, watch, manual, host, tracer])
}

const pageSize = 100
const noNames: string[] = []
// Keep header metadata separate from preview rows. Live logs can change their
// header without an explicit reload, so the monitor does not use this cache.
const headers = new Map<string, { job: ColumnJob; bytes: number }>()
function keepHeader(key: string, job: ColumnJob) {
  if (!job.result || job.status !== "ready") return
  const bytes = 1024 + key.length * 2 + job.result.names.reduce((sum, name) => sum + 64 + name.length * 2, 0)
  if (bytes > 2 * 1024 * 1024) return
  headers.delete(key)
  headers.set(key, { job, bytes })
  let total = 0
  for (const item of headers.values()) total += item.bytes
  while (headers.size > 32 || total > 2 * 1024 * 1024) {
    const [oldest, item] = headers.entries().next().value!
    total -= item.bytes
    headers.delete(oldest)
  }
}

export function useColumns(search: string, offset: number, autoSelect = true) {
  const reload = useApp((s) => s.reload)
  const host = useApp((s) => s.host)
  const blocked = useApp((s) => s.modal === "connection" || !!s.manual)
  const [attempt, setAttempt] = useState(0)
  const [last, setLast] = useState<{ token: symbol; job?: ColumnJob }>()
  const release = useRef<() => void>(() => {})
  const task = useTask()
  const key = !blocked && task?.inputs.length ? JSON.stringify(columnTask(task)) : ""
  // Include the session and exact search page. Neither in-flight nor failed
  // reads are reused.
  const pageKey = key && task?.action !== "monitor" ? JSON.stringify([key, host, reload, search, offset]) : ""
  const token = useMemo(() => Symbol(), [key, offset, search, host, reload, attempt, autoSelect])
  useLayoutEffect(() => {
    if (!key) return
    let abort: (() => void) | undefined
    const receive = (job: ColumnJob) => {
      const s = get()
      if (s.modal === "connection" || s.manual || s.reload !== reload || s.host !== host) return
      if (
        job.status !== "running" &&
        (!s.catalog || JSON.stringify(columnTask(makeTask(s.w, s.catalog))) !== key)
      )
        return
      setLast({ token, job })
      if (pageKey) keepHeader(pageKey, job)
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
    }
    const cached = headers.get(pageKey)
    if (cached) {
      receive(cached.job)
      return
    }
    const timer = setTimeout(
      () => {
        if (get().modal === "connection" || get().host !== host) return
        abort = readColumns({ task: JSON.parse(key), offset, limit: pageSize, search }, receive)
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
  }, [token, key, offset, search, host, reload, autoSelect, pageKey])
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
    skygrid: page?.skygrid,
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

// Tracer sorts and selects across metadata pages. Only the small header strings
// are combined here. Posterior rows stay on the host. Retain the same array
// instance through selection and layout changes and invalidate on reload.
const emptyIndexes: number[] = []
export function useTraceColumns() {
  const reload = useApp((s) => s.reload)
  const host = useApp((s) => s.host)
  const blocked = useApp((s) => s.modal === "connection" || !!s.manual)
  const [attempt, setAttempt] = useState(0)
  const task = useTask()
  const spec = !blocked && task?.inputs.length ? JSON.stringify(columnTask(task)) : ""
  const key = JSON.stringify([spec, host, reload])
  const token = useMemo(() => Symbol(), [key, attempt])
  const [last, setLast] = useState<{ token: symbol; job?: ColumnJob }>()
  const release = useRef<() => void>(() => {})
  useLayoutEffect(() => {
    if (!spec) return
    function reconcile(names: string[]) {
      if (!names.length) return
      const fields = new Set(names)
      const current = get().w.selected
      const valid = current.filter((name) => fields.has(name))
      if (!valid.length && !current.length && get().w.tracerCleared) return
      if (!valid.length || valid.length !== current.length)
        change({ selected: valid.length ? valid : [names[0]], tracerOffset: 0 })
    }
    const cached = headers.get(key)?.job.result
    if (cached) {
      reconcile(cached.names)
      return
    }
    let abort: (() => void) | undefined
    const names: string[] = []
    const indexes: number[] = []
    let cancelled = false
    const next = () => {
      const offset = names.length
      abort = readColumns({ task: JSON.parse(spec), offset, limit: 1000, search: "" }, (job) => {
        const s = get()
        if (cancelled || s.host !== host || s.modal === "connection" || s.manual || s.reload !== reload)
          return
        if (job.status === "ready" && job.result) {
          const page = job.result
          names.push(...page.names)
          indexes.push(...(page.indexes ?? page.names.map((_, i) => offset + i)))
          if (names.length < page.total && names.length > offset) return next()
          if (names.length !== page.total || new Set(names).size !== page.total) {
            setLast({
              token,
              job: {
                ...job,
                status: "failed",
                error: "Header changed while reading. Reload the files.",
                result: null,
              },
            })
            return
          }
          job = { ...job, result: { ...page, names, indexes, offset: 0 } }
          keepHeader(key, job)
          reconcile(names)
        }
        setLast({ token, job })
      })
    }
    const cancel = () => {
      cancelled = true
      abort?.()
    }
    release.current = () => {
      cancel()
      setLast({ token })
    }
    next()
    return cancel
  }, [spec, key, host, reload, token])
  const current = last?.token === token ? last : undefined
  const job = headers.get(key)?.job ?? current?.job
  const status = !spec ? "idle" : (job?.status ?? (current ? "cancelled" : "waiting"))
  const page = status === "ready" ? job?.result : null
  return {
    token,
    status,
    indexes: page?.indexes ?? emptyIndexes,
    names: page?.names ?? noNames,
    total: page?.total ?? 0,
    delphy: page?.delphy ?? false,
    pageSize: 1000,
    loading: status === "waiting" || status === "running",
    progress: job?.progress,
    elapsed: job?.elapsed_ms ?? 0,
    error: status === "failed" ? job?.error || "Column query failed" : "",
    cancel: () => release.current(),
    retry: () => {
      headers.delete(key)
      setAttempt((n) => n + 1)
    },
  }
}
