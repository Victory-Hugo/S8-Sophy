import { useEffect, useRef, useState } from "react"
import { rpc, rows, type Job, type Page, type Row, type Task } from "../lib/engine"
import { useTask } from "../lib/hooks"
import { get, useApp } from "../lib/store"

let queue = Promise.resolve()

// The independent index job covers only the visible parameter page. This
// serializes start/cancel, not the analysis. Select a parameter at any time.
export function useEssIndex(names: string[]) {
  const task = useTask()
  const reload = useApp((s) => s.reload)
  const host = useApp((s) => s.host)
  const [attempt, setAttempt] = useState(0)
  const abort = useRef(() => {})
  const [state, set] = useState({ key: "", rows: [] as Row[], error: "", loading: false })
  let spec = ""
  if (task && names.length && task.inputs.length) {
    const options = { ...task.options }
    for (const k of ["panel", "workspace", "preview-width", "tag", "rename", "combined", "independent"])
      delete options[k]
    options["workspace-index"] = "true"
    spec = JSON.stringify({ ...task, columns: names, options })
  }
  const key = JSON.stringify([spec, attempt, host, reload])
  useEffect(() => {
    if (!spec) return
    let cancelled = false
    let id: number | undefined
    let timer: ReturnType<typeof setTimeout>
    const active = () => !cancelled && get().host === host && get().modal !== "connection"
    const cancel = () => {
      cancelled = true
      clearTimeout(timer)
      if (id !== undefined) void rpc("cancel", { channel: 1, id }).catch(() => {})
    }
    abort.current = () => {
      cancel()
      set({ key, rows: [], loading: false, error: "ESS index cancelled" })
    }
    function fail(e: unknown) {
      if (active()) set({ key, rows: [], loading: false, error: String(e) })
    }
    async function poll() {
      if (!active()) return
      const job = await rpc<Job>("poll", { channel: 1, id })
      if (!active()) return
      if (job.id !== id) throw Error("Unexpected ESS index job")
      if (job.status === "running") {
        timer = setTimeout(() => void poll().catch(fail), 150)
        return
      }
      if (job.status !== "ready") throw Error(job.error || "ESS index stopped")
      const result: Row[] = []
      for (let index = 0; index < job.pages; index++) {
        if (!active()) return
        const page = await rpc<Page>("page", { channel: 1, id, index })
        if (!Array.isArray(page.data)) throw Error("Index page too large")
        result.push(...rows(page.data))
      }
      if (active()) set({ key, rows: result, loading: false, error: "" })
    }
    timer = setTimeout(() => {
      queue = queue
        .then(async () => {
          if (!active()) return
          const task: Task = JSON.parse(spec)
          const start = await rpc<{ id: number }>("start", { mode: "preview", channel: 1, task })
          id = start.id
          if (!active()) {
            cancel()
            return
          }
          void poll().catch(fail)
        })
        .catch(fail)
    }, 350)
    return cancel
  }, [spec, key, host])
  const valid = state.key === key && !!spec
  return {
    rows: valid ? state.rows : [],
    loading: !!spec && (!valid || state.loading),
    error: valid ? state.error : "",
    cancel: () => abort.current(),
    retry: () => setAttempt((i) => i + 1),
  }
}
