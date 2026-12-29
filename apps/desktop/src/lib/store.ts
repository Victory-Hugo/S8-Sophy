import { retireWatches, focusWatch } from "./followers"
import { retireColumnReads } from "./columns"
import { create } from "zustand"
import { engine, type Catalog, type Job, type Mode, type Page, type Row, type Task } from "./engine"
import { action, amendOption, guessKind, initial, type Kind, type Source, type Workspace } from "./workspace"

export type Modal =
  | "paths"
  | "inspect"
  | "recent"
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
  plotWidth: number
  relocating?: string
  review?: { paths: string[]; kind?: Kind; directory?: string }
  snapshotKey?: string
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
  received?: number
  page: number
  reload: number
}

export const useApp = create<State>(() => ({
  w: initial,
  inspector: false,
  plotWidth: 672,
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

export function addFiles(paths: string[], force?: Kind, directory?: string) {
  if (get().modal === "connection" || !paths.length) return
  update({ review: { paths, kind: force, directory }, modal: "inspect", error: "" })
}
export function confirmFiles(entries: { path: string; kind?: Kind }[]) {
  if (get().modal === "connection") return
  const { w } = get()
  const logs = [...w.logs],
    trees = [...w.trees]
  const map = (list: Source[]) => ({
    positions: new Map(list.map((s, i) => [s.path, i])),
    next: list.reduce((n, s, i) => Math.max(n, s.slot ?? i + 1), 0) + 1,
  })
  const catalog = { logs: map(logs), trees: map(trees) }
  let log = false
  for (const { path, kind: force } of entries) {
    if (!path) continue
    const list = (force ?? guessKind(path)) === "trees" ? trees : logs
    if (list === logs) log = true
    const state = list === logs ? catalog.logs : catalog.trees
    const existing = state.positions.get(path)
    if (existing !== undefined) list[existing] = { ...list[existing], enabled: true }
    else {
      state.positions.set(path, list.length)
      list.push({ path, enabled: true, slot: state.next++ })
    }
  }
  if (!entries.length) return
  const stay =
    ["Combine", "Monitor", "Demography"].includes(w.screen) ||
    (log && ["Traces", "Estimates", "Distributions", "Diagnostics"].includes(w.screen))
  const screen = stay ? w.screen : log ? "Traces" : "Trees"
  const first = (s: Source[]) => s.find((v) => v.enabled)?.path
  const directory = get().review?.directory
  focusWatch()
  change({
    options: directory ? amendOption(w, action(w), directory, "true") : w.options,
    logs,
    trees,
    screen,
    selected: first(logs) !== first(w.logs) ? [] : w.selected,
    combineKind: w.screen === "Combine" ? (log ? "logs" : "trees") : w.combineKind,
    monitorKind: w.screen === "Monitor" && !log && !logs.length ? "trees" : w.monitorKind,
  })
  update({
    error: "",
    notice: "",
    modal: null,
    review: undefined,
    inspector: !["Traces", "Monitor"].includes(screen),
  })
}
export function editSource(kind: Kind, i: number, patch?: Partial<Source>) {
  const { w } = get()
  const list: Source[] = w[kind].map((s, i) => ({ ...s, slot: s.slot ?? i + 1 }))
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
  await Promise.all([retireColumnReads(), retireWatches()])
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
    if (get().w.screen === "Traces" && !get().manual && !get().publication && index === 0) {
      if (!Array.isArray(result.data))
        throw Error("Trace page exceeds the display budget. Select fewer chains or use a narrower plot.")
      const count = result.pages
      for (let page = 1; page < count; page++) {
        if (request !== pageToken || id !== get().job?.id) return
        const next = await engine.page(id, page)
        if (!Array.isArray(next.data) || next.pages !== count) throw Error("Unexpected trace page")
        result.data.push(...next.data)
      }
      result.pages = 1
    }
    if (request === pageToken && id === get().job?.id) update({ result, page: index, received: Date.now() })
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
  variant?:
    | "render"
    | { id: number; output: string; generation: number }
    | { id: number; extras: Record<string, string> },
  keep = false,
) {
  if (get().modal === "connection") return
  if (!variant || variant === "render") stop(mode !== "export" && !keep)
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
          : variant && "extras" in variant
            ? await engine.publish(variant.id, task.format, task.output, variant.extras)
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
