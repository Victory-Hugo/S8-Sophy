import { useEffect, useMemo, useState } from "react"
import { getCurrentWebview } from "@tauri-apps/api/webview"
import { open } from "@tauri-apps/plugin-dialog"
import { engine, type Task } from "./engine"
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
  return useMemo(() => catalog && makeTask(w, catalog), [w, catalog])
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
  useEffect(() => {
    // Changes are coalesced before dispatch, including slider drags.
    if (get().modal === "connection" || (get().modal === "export" && get().mode === "export")) return
    stop()
    if (!key) return
    const next: Task = JSON.parse(key)
    const timer = setTimeout(() => {
      if (get().mode !== "export" && get().modal !== "connection") {
        run(next, watch ? "watch" : "preview", render ? "render" : undefined)
      }
    }, 230)
    return () => clearTimeout(timer)
  }, [key, reload, render, watch, manual])
}

const pageSize = 100
export function useColumns(search: string, offset: number, autoSelect = true) {
  const reload = useApp((s) => s.reload)
  const [result, setResult] = useState({
    names: [] as string[],
    total: 0,
    delphy: false,
    error: "",
    query: "",
  })
  const task = useTask()
  const key = task?.inputs.length ? JSON.stringify(columnTask(task)) : ""
  const query = JSON.stringify([key, offset, search, reload])
  useEffect(() => {
    let old = false
    if (!key) {
      setResult({ names: [], total: 0, delphy: false, error: "", query })
      return
    }
    const timer = setTimeout(
      () => {
        if (get().modal === "connection") return
        engine
          .columns(JSON.parse(key), offset, pageSize, search)
          .then((res) => {
            if (old) return
            setResult({ ...res, error: "", query })
            if (autoSelect && res.names.length && !get().w.selected.length && !search && offset === 0)
              change({ selected: [res.names[0]] })
          })
          .catch((err) => {
            if (old) return
            setResult({ names: [], total: 0, delphy: false, error: String(err), query })
            if (autoSelect && get().w.screen !== "Monitor") failure(err)
          })
      },
      search ? 160 : 0,
    )
    return () => {
      old = true
      clearTimeout(timer)
    }
  }, [key, offset, search, reload, autoSelect, query])
  const loading = result.query !== query
  return { ...result, names: loading ? [] : result.names, pageSize, loading }
}
