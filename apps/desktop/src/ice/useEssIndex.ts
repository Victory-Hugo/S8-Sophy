import { useEffect, useMemo, useRef, useState } from "react"
import { rpc, rows, type Job, type Page, type Row, type Task } from "../lib/engine"
import { columnTask, makeTask } from "../lib/workspace"
import { get, useApp } from "../lib/store"

let queue = Promise.resolve()
const empty: Row[] = []
const cached = new Map<string, { rows: Row[]; cost: number }>()
const budget = 8 * 1024 * 1024
function store(key: string, rows: Row[], bytes: number) {
  const cost = bytes + 2 * key.length
  if (cost > budget) return
  cached.delete(key)
  let total = cost
  for (const v of cached.values()) total += v.cost
  while ((total > budget || cached.size >= 6) && cached.size) {
    const [old, v] = cached.entries().next().value!
    cached.delete(old)
    total -= v.cost
  }
  cached.set(key, { rows, cost })
}

// Independent of the active tab, selected rows, split panes and chart options.
// All table statistics come from one exact Rust task and are reused by Estimates.
export function useEssIndex(names: string[]) {
  const catalog = useApp((s) => s.catalog)
  const sources = useApp((s) => s.w.logs)
  const options = useApp((s) => s.w.options.trace)
  const compat = useApp((s) => s.w.compat)
  const burnin = useApp((s) => s.w.burnin)
  const thin = useApp((s) => s.w.thin)
  const resources = useApp((s) => s.w.resources)
  const format = useApp((s) => s.w.format)
  const reload = useApp((s) => s.reload)
  const host = useApp((s) => s.host)
  const [attempt, setAttempt] = useState(0)
  const abort = useRef(() => {})
  const [state, set] = useState({ key: "", rows: empty, error: "" })
  const spec = useMemo(() => {
    if (!catalog || !names.length) return ""
    const task = makeTask(
      { ...get().w, screen: "Traces", logs: sources, compat, burnin, thin, resources, format },
      catalog,
    )
    if (!task.inputs.length) return ""
    const query = columnTask(task)
    for (const key of ["types", "filter", "until-state", "missing"])
      if (options?.[key]) query.options[key] = options[key]
    query.options["workspace-index"] = "true"
    query.options["column-batch"] = "128"
    return JSON.stringify({
      ...query,
      columns: names,
      burnin: task.burnin,
      chain_burnin: task.chain_burnin,
      thin,
    })
  }, [catalog, names, sources, compat, burnin, thin, resources, format, options])
  const key = useMemo(() => JSON.stringify([spec, host, reload, attempt]), [spec, host, reload, attempt])
  useEffect(() => {
    if (!spec || cached.has(key)) return
    let cancelled = false
    let id: number | undefined
    let timer: ReturnType<typeof setTimeout>
    let interval = 12
    const active = () =>
      !cancelled && get().host === host && get().modal !== "connection" && get().reload === reload
    const cancel = () => {
      cancelled = true
      clearTimeout(timer)
      if (id !== undefined) void rpc("cancel", { channel: 1, id }).catch(() => {})
    }
    abort.current = () => {
      cancel()
      set({ key, rows: empty, error: "ESS index cancelled" })
    }
    function fail(e: unknown) {
      if (active()) set({ key, rows: empty, error: String(e) })
    }
    async function poll() {
      if (!active()) return
      const job = await rpc<Job>("poll", { channel: 1, id })
      if (!active()) return
      if (job.id !== id) throw Error("Unexpected ESS index job")
      if (job.status === "running") {
        timer = setTimeout(() => void poll().catch(fail), interval)
        interval = Math.min(160, interval * 2)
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
      if (active()) {
        id = undefined
        store(key, result, job.bytes)
        set({ key, rows: result, error: "" })
      }
    }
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
    return cancel
  }, [spec, key, host, reload])
  const data = cached.get(key)?.rows
  const valid = state.key === key && !!spec
  return {
    rows: data ?? (valid ? state.rows : empty),
    loading: !!spec && !data && !valid,
    error: valid ? state.error : "",
    cancel: () => abort.current(),
    retry: () => setAttempt((i) => i + 1),
  }
}
