import { retireWatches, focusWatch } from "./followers"
import { retireColumnReads } from "./columns"
import type { AnalysisCommand } from "./analysis"
import { create } from "zustand"
import { engine, type Catalog, type Job, type Mode, type Page, type Row, type Task } from "./engine"
import {
  action,
  amendOption,
  guessKind,
  initial,
  makeTask,
  tracerTask,
  type Kind,
  type Source,
  type Workspace,
} from "./workspace"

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
  | AnalysisCommand
  | "editTemporal"
  | "closeTemporal"
  | "manageTemporal"
  | null
interface State {
  tools: ToolStates
  catalog?: Catalog
  manual?: Row
  w: Workspace
  inspector: boolean
  plotWidth: number
  relocating?: string
  review?: { paths: string[]; kind?: Kind; directory?: string }
  snapshotKey?: string
  previewKey?: string
  recalled?: boolean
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
  tools: {},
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
export type ToolState = Pick<State, "w" | "rail" | "inspector" | "publication">
export type ToolStates = Partial<Record<Workspace["screen"], ToolState>>
const toolFor = (screen: Workspace["screen"]) =>
  ["Diagnostics", "Distributions"].includes(screen) ? "Traces" : screen
// A tool gets a copy of the current project inputs on first use. Subsequent
// edits and layout settings are independent. Theme, resources and project
// name belong to the whole project, including its inactive tools.
export const change = (patch: Partial<Workspace>) =>
  update((s) => {
    const screen = patch.screen
    if (!screen || screen === s.w.screen) {
      const w = { ...s.w, ...patch }
      if (
        !s.publication &&
        Object.keys(patch).some((key) => !["toolLayout", "theme", "detail", "name"].includes(key))
      )
        return { w, ...immediateTrace(s, w) }
      return { w }
    }
    const from = toolFor(s.w.screen)
    const to = toolFor(screen)
    const tools = { ...s.tools }
    if (!["Settings", "Dashboard"].includes(from)) {
      tools[from] = { w: s.w, inspector: s.inspector, rail: s.rail, publication: s.publication }
    }
    const saved = tools[to]
    const { name, theme, resources } = s.w
    const compat = s.w.compat === "tracer" && ["Trees", "Combine"].includes(to) ? "sophy" : s.w.compat
    // A newly opened tree tool has its own sample axis and burn-in. Log
    // cutoffs may exceed the entire tree file. Revisited tools always win.
    const base = saved?.w ?? {
      ...s.w,
      compat,
      ...(to === "Trees" ? { burnin: initial.burnin, thin: initial.thin } : {}),
      toolOutput: undefined,
      toolLayout: undefined,
    }
    const w = { ...base, name, theme, resources, ...patch, screen }
    const same = from === to
    return {
      w,
      tools,
      ...(!saved?.publication ? immediateTrace(s, w) : undefined),
      publication: !same && !!saved?.publication,
      inspector: !same && !!saved?.inspector,
      rail: saved?.rail ?? true,
      error: "",
      notice: "",
    }
  })
// Remember presentation preferences independently of the computational task.
// Values are scalars only. No posterior data is written to project documents.
export function useToolView<T extends string | number | boolean>(key: string, initial: T) {
  type Scalar = T extends string ? string : T extends boolean ? boolean : number
  const screen = useApp((s) => s.w.screen)
  const property = screen + "." + key
  const value = useApp((s) => s.w.toolLayout?.[property])
  const set = (next: Scalar) => {
    const w = get().w
    if (screen === w.screen && w.toolLayout?.[property] !== next)
      change({ toolLayout: { ...w.toolLayout, [property]: next } })
  }
  return [(typeof value === typeof initial ? value : initial) as Scalar, set] as const
}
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
  const { w: current, modal, tools } = get()
  if (modal === "connection" || !entries.some((e) => e.path)) return
  const log = entries.some(({ path, kind }) => path && (kind ?? guessKind(path)) === "logs")
  const stay =
    ["Combine", "Monitor", "Demography", "Temporal"].includes(current.screen) ||
    (log && ["Traces", "Estimates", "Distributions", "Diagnostics"].includes(current.screen))
  const screen = stay ? current.screen : log ? "Traces" : "Trees"
  // Home can be reached from any tool. A new import belongs to the target's
  // list and must not replace it with the inputs of the tool just visited.
  const w = screen === current.screen ? current : (tools[toolFor(screen)]?.w ?? current)
  const logs = [...w.logs],
    trees = [...w.trees]
  const map = (list: Source[]) => ({
    positions: new Map(list.map((s, i) => [s.path, i])),
    next: list.reduce((n, s, i) => Math.max(n, s.slot ?? i + 1), 0) + 1,
  })
  const catalog = { logs: map(logs), trees: map(trees) }
  for (const { path, kind: force } of entries) {
    if (!path) continue
    const list = (force ?? guessKind(path)) === "trees" ? trees : logs
    const state = list === logs ? catalog.logs : catalog.trees
    const existing = state.positions.get(path)
    if (existing !== undefined) list[existing] = { ...list[existing], enabled: true }
    else {
      state.positions.set(path, list.length)
      list.push({ path, enabled: true, slot: state.next++ })
    }
  }
  const first = (s: Source[]) => s.find((v) => v.enabled)?.path
  const directory = get().review?.directory
  focusWatch()
  change({
    options: directory ? amendOption(w, action({ ...w, screen }), directory, "true") : w.options,
    logs,
    trees,
    screen,
    selected: first(logs) !== first(w.logs) ? [] : w.selected,
    ...(log && screen === "Traces" ? { tracerRange: undefined, tracerOffset: 0, tracerCleared: false } : {}),
    combineKind: w.screen === "Combine" ? (log ? "logs" : "trees") : w.combineKind,
    monitorKind: w.screen === "Monitor" && !log && !logs.length ? "trees" : w.monitorKind,
  })
  update({
    error: "",
    notice: "",
    modal: null,
    review: undefined,
    inspector: !["Traces", "Monitor", "Combine", "Trees", "Estimates"].includes(screen),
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
  clearPreviews()
  update((s) => ({ reload: s.reload + 1, error: "", notice: "" }))
}

// Only the newest RPC sequence is allowed to update the viewport. In particular,
// a slow remote response cannot replace an edit, a new page, or another monitor.
let serial = Promise.resolve()
let token = 0
let pageToken = 0
let liveId: number | undefined
let wake: (() => void) | undefined

function invalidate() {
  token++
  pageToken++
  wake?.()
  const id = liveId
  liveId = undefined
  if (id != null) void engine.cancel(id).catch(() => {})
}
export function stop(clear = true) {
  invalidate()
  update({
    recalled: false,
    previewKey: undefined,
    pending: false,
    reading: false,
    paused: false,
    mode: undefined,
    job: undefined,
    ...(clear ? { result: undefined, page: 0 } : { notice: "Cancelled" }),
  })
}
export async function retireSession() {
  clearPreviews()
  stop()
  await Promise.all([retireColumnReads(), retireWatches()])
  await serial
  await engine.idle()
}
type Preview = Required<Pick<State, "job" | "result" | "page" | "received">> & { cost: number }
const previews = new Map<string, Preview>()
let previewBytes = 0
const limit = 12 * 1024 * 1024
function rememberPreview(key: string, job: Job, result: Page, page: number, received: number) {
  const cost = job.bytes + 8192 + key.length * 2
  const old = previews.get(key)
  if (old) {
    previewBytes -= old.cost
    previews.delete(key)
  }
  if (cost > limit || job.bytes > 4 * 1024 * 1024) return
  while (previews.size && (previewBytes + cost > limit || previews.size >= 96)) {
    const oldest = previews.entries().next().value!
    previewBytes -= oldest[1].cost
    previews.delete(oldest[0])
  }
  previews.set(key, { job, result, page, received, cost })
  previewBytes += cost
}
export function clearPreviews() {
  previews.clear()
  previewBytes = 0
}
export function previewIdentity(host: string, reload: number, watch: boolean, render: boolean) {
  return JSON.stringify([host, reload, watch, render])
}
export function stablePreview(identity: string, next: Task) {
  return identity + JSON.stringify({ ...next, options: { ...next.options, "preview-width": undefined } })
}
// Commit selection and its cached output in one store update. The chart
// therefore never renders an intermediate no-data state on a warm click.
function immediateTrace(s: State, w: Workspace) {
  if (
    !s.catalog ||
    s.manual ||
    s.mode === "export" ||
    w.screen !== "Traces" ||
    !w.selected.length ||
    (w.selected.length > 1 && (w.tracerTab ?? "estimates") === "estimates") ||
    (w.selected.length < 2 && w.tracerTab === "joint")
  )
    return
  const task = tracerTask(w, makeTask(w, s.catalog), s.plotWidth)
  const identity = previewIdentity(s.host, s.reload, false, false)
  const key = identity + JSON.stringify(task)
  if (s.previewKey !== key) return cachedPatch(key, stablePreview(identity, task))
}
export function showPreview(key: string, stable: string) {
  if (get().previewKey === key && get().result && get().job?.status === "ready") return true
  const row = cachedPatch(key, stable)
  if (!row) return false
  update(row)
  return true
}
function cachedPatch(key: string, stable: string): Partial<State> | undefined {
  const entry = previews.get(key)
  if (!entry) return
  invalidate()
  previews.delete(key)
  previews.set(key, entry)
  const { job, result, page, received } = entry
  return {
    job,
    result,
    page,
    received,
    mode: "preview",
    recalled: true,
    pending: false,
    reading: false,
    paused: false,
    previewKey: key,
    snapshotKey: stable,
    error: "",
    notice: "",
  }
}
export async function readPage(index: number, id = get().job?.id) {
  if (id == null || get().modal === "connection" || (get().modal === "export" && get().mode === "watch"))
    return
  const request = ++pageToken
  update({ reading: true })
  try {
    if (get().recalled) {
      await engine.recall(id)
      if (request !== pageToken || id !== get().job?.id) return
      update({ recalled: false })
    }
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
    if (request === pageToken && id === get().job?.id) {
      const { job, previewKey } = get()
      const received = Date.now()
      if (previewKey && job?.status === "ready") rememberPreview(previewKey, job, result, index, received)
      update({ result, page: index, received, reading: false })
    }
  } catch (e) {
    if (request === pageToken) failure(e)
  } finally {
    if (request === pageToken && get().reading) update({ reading: false })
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
  previewKey?: string,
) {
  if (get().modal === "connection") return
  const recall = get().recalled
  if (!variant || variant === "render") invalidate()
  else wake?.()
  const ticket = ++token
  update({
    mode,
    pending: true,
    paused: false,
    reading: false,
    recalled: false,
    previewKey,
    error: "",
    notice: "",
    job: undefined,
    ...(mode !== "export" && !keep ? { result: undefined, page: 0 } : {}),
  })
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
    let interval = mode === "preview" ? 6 : 80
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
      await nextTick(job.status === "watching" ? 550 : interval)
      interval = Math.min(120, interval * 2)
    }
  }
  serial = serial
    .then(async () => {
      if (ticket !== token) return
      if (recall && variant && variant !== "render" && "extras" in variant) {
        await engine.recall(variant.id)
        if (ticket !== token) return
      }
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
