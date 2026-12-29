import { create } from "zustand"
import { engine, type Catalog, type Job, type Mode, type Page, type Row, type Task } from "./engine"
import { action, amendOption, guessKind, initial, type Kind, type Source, type Workspace } from "./workspace"

export type Modal =
  | "paths"
  | "export"
  | "command"
  | "help"
  | "options"
  | "save"
  | "open"
  | "new"
  | "connection"
  | "models"
  | null
interface State {
  catalog?: Catalog
  manual?: Row
  w: Workspace
  inspector: boolean
  publication: boolean
  forcedKind?: Kind
  rail: boolean
  nav: boolean
  modal: Modal
  error: string
  notice: string
  host: string
  pending: boolean
  reading: boolean
  mode?: Mode
  paused: boolean
  job?: Job
  result?: Page
  page: number
  reload: number
}

export const useApp = create<State>(() => ({
  w: initial,
  inspector: true,
  publication: false,
  rail: true,
  nav: true,
  modal: null,
  error: "",
  notice: "",
  host: "",
  pending: false,
  reading: false,
  paused: false,
  page: 0,
  reload: 0,
}))
export const update = useApp.setState
export const get = useApp.getState
export const change = (patch: Partial<Workspace>) =>
  update((s) => ({
    w: { ...s.w, ...patch },
    ...(patch.screen && patch.screen !== s.w.screen ? { publication: false, error: "", notice: "" } : {}),
  }))
export const setOption = (name: string, value: string) => {
  const { w } = get()
  change({ options: amendOption(w, action(w), name, value) })
}
export function failure(err: unknown) {
  update({ error: err instanceof Error ? err.message : String(err) })
}
export async function initialize() {
  try {
    const catalog = await engine.catalog()
    update({ catalog, error: "" })
  } catch (err) {
    failure(err)
  }
}

export function addFiles(paths: string[], force?: Kind) {
  if (get().modal === "connection") return
  const { w } = get()
  const logs = [...w.logs],
    trees = [...w.trees]
  let log = false
  for (const path of paths) {
    if (!path) continue
    const list = (force ?? guessKind(path)) === "trees" ? trees : logs
    if (list === logs) log = true
    const existing = list.findIndex((s) => s.path === path)
    if (existing >= 0) list[existing] = { ...list[existing], enabled: true }
    else list.push({ path, enabled: true })
  }
  if (!paths.length) return
  const stay =
    ["Combine", "Monitor", "Demography"].includes(w.screen) ||
    (log && ["Traces", "Estimates", "Distributions", "Diagnostics"].includes(w.screen))
  const screen = stay ? w.screen : log ? "Traces" : "Trees"
  const first = (s: Source[]) => s.find((v) => v.enabled)?.path
  change({
    logs,
    trees,
    screen,
    selected: first(logs) !== first(w.logs) ? [] : w.selected,
    combineKind: w.screen === "Combine" ? (log ? "logs" : "trees") : w.combineKind,
    monitorKind: w.screen === "Monitor" && !log && !logs.length ? "trees" : w.monitorKind,
  })
  update({ error: "", notice: "", modal: null, inspector: true })
}
export function editSource(kind: Kind, i: number, patch?: Partial<Source>) {
  const { w } = get()
  const list = [...w[kind]]
  if (patch) list[i] = { ...list[i], ...patch }
  else list.splice(i, 1)
  const selected =
    kind === "logs" && list.find((s) => s.enabled)?.path !== w.logs.find((s) => s.enabled)?.path
      ? []
      : w.selected
  change({ [kind]: list, selected })
  update({ error: "" })
}
export function retry() {
  update((s) => ({ reload: s.reload + 1, error: "", notice: "" }))
}

// Only the newest RPC sequence is allowed to update the viewport. In particular,
// a slow remote response cannot replace an edit, a new page, or another monitor.
let serial = Promise.resolve()
let token = 0
let pageToken = 0
let liveId: number | undefined
let wake: (() => void) | undefined

export function stop(clear = true) {
  token++
  pageToken++
  wake?.()
  const id = liveId
  liveId = undefined
  if (id != null) void engine.cancel(id).catch(() => {})
  update({
    pending: false,
    reading: false,
    paused: false,
    mode: undefined,
    job: undefined,
    ...(clear ? { result: undefined, page: 0 } : { notice: "Cancelled" }),
  })
}
export async function retireSession() {
  stop()
  await serial
  await engine.idle()
}
export async function readPage(index: number, id = get().job?.id) {
  if (id == null || get().modal === "connection" || (get().modal === "export" && get().mode === "watch"))
    return
  const request = ++pageToken
  update({ reading: true })
  try {
    const result = await engine.page(id, index)
    if (request === pageToken && id === get().job?.id) update({ result, page: index })
  } catch (e) {
    if (request === pageToken) failure(e)
  } finally {
    if (request === pageToken) update({ reading: false })
  }
}
function nextTick(ms: number) {
  return new Promise<void>((done) => {
    const clear = () => {
      clearTimeout(timer)
      wake = undefined
      done()
    }
    const timer = setTimeout(clear, ms)
    wake = clear
  })
}
export function run(
  task: Task,
  mode: Mode = "preview",
  variant?: "render" | { id: number; output: string; generation: number },
) {
  if (get().modal === "connection") return
  if (!variant || variant === "render") stop(mode !== "export")
  else wake?.()
  const ticket = ++token
  update({ mode, pending: true, paused: false, error: "", notice: "", job: undefined })
  const failed = (err: unknown) => {
    if (ticket !== token) return
    const id = liveId
    liveId = undefined
    if (id != null) void engine.cancel(id).catch(() => {})
    update({ pending: false })
    failure(err)
  }
  const poll = async (id: number) => {
    let generation: number | undefined
    while (ticket === token) {
      if (mode === "watch" && (get().paused || get().modal === "export")) {
        await nextTick(200)
        continue
      }
      const job = await engine.poll(id)
      if (ticket !== token) return
      if (mode === "watch" && (get().paused || get().modal === "export")) continue
      const done = !["running", "watching"].includes(job.status)
      if (done) liveId = undefined
      update({ job, pending: !done })
      if (job.status === "failed") throw Error(job.error || "Analysis failed")
      if (job.status === "cancelled") return update({ notice: "Cancelled" })
      if (job.status === "written") return update({ notice: "Export complete" })
      if (
        (job.status === "ready" || job.status === "watching") &&
        job.pages > 0 &&
        generation !== job.generation &&
        !get().paused
      ) {
        await readPage(Math.min(get().page, job.pages - 1), id)
        generation = job.generation
      }
      if (done || ticket !== token) return
      await nextTick(job.status === "watching" ? 550 : 120)
    }
  }
  serial = serial
    .then(async () => {
      if (ticket !== token) return
      const { id } =
        variant === "render"
          ? await engine.render(task)
          : variant
            ? await engine.snapshot(variant.id, variant.output, variant.generation)
            : await engine.start(task, mode)
      if (ticket !== token) {
        await engine.cancel(id).catch(() => {})
        return
      }
      liveId = id
      void poll(id).catch(failed)
    })
    .catch(failed)
}
