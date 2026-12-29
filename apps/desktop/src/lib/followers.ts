import { create } from "zustand"
import { isRow, rpc, type Job, type Page, type Row, type Task } from "./engine"

// Independent, read-only watches can outlive a route or project. Only the
// channel that received a page can export its generation or cancel its worker.
export type Channel = 2 | 3
export interface Watch {
  channel: Channel
  epoch: number
  project: string
  name: string
  task: Task
  slots: number[]
  paused: boolean
  reading: boolean
  exporting: boolean
  cancelRequested: boolean
  exportJob?: Job
  job?: Job
  id?: number
  frame?: Row
  received?: number
  payloadBytes?: number
  error?: string
  notice?: string
}
type Followers = {
  items: Partial<Record<Channel, Watch>>
  focus?: Channel
  save?: Channel
}
export const useFollowers = create<Followers>(() => ({ items: {} }))
const current = useFollowers.getState
const set = useFollowers.setState
const channels: Channel[] = [2, 3]
const queued: Record<Channel, Promise<unknown>> = { 2: Promise.resolve(), 3: Promise.resolve() }
const timers = new Map<Channel, ReturnType<typeof setTimeout>>()
let issued = 0
function enqueue(channel: Channel, op: () => Promise<void>) {
  const ready = queued[channel].then(op)
  queued[channel] = ready.catch(() => {})
  return ready
}
function active(w: Watch) {
  const found = current().items[w.channel]
  return found?.epoch === w.epoch ? found : undefined
}
function patch(w: Watch, value: Partial<Watch>) {
  const live = active(w)
  if (live) set((s) => ({ items: { ...s.items, [w.channel]: { ...live, ...value } } }))
}
function schedule(w: Watch, ms: number) {
  const live = active(w)
  if (!live || live.paused || live.exporting || live.error || current().save === w.channel) return
  clearTimeout(timers.get(w.channel))
  timers.set(
    w.channel,
    setTimeout(() => {
      timers.delete(w.channel)
      void enqueue(w.channel, async () => {
        const watch = active(w)
        if (
          !watch ||
          watch.paused ||
          watch.exporting ||
          watch.id === undefined ||
          current().save === w.channel
        )
          return
        const { id, channel } = watch
        const job = await rpc<Job>("poll", { channel, id })
        if (!active(w) || active(w)?.paused || current().save === w.channel) return
        if (job.id !== id) throw Error("Unexpected monitor identity")
        if (job.status === "failed" || job.status === "cancelled") throw Error(job.error || "Watcher stopped")
        patch(w, { job })
        if (
          (job.status === "watching" || job.status === "ready") &&
          job.pages > 0 &&
          job.generation !== watch.frame?.generation
        ) {
          patch(w, { reading: true })
          const page = await rpc<Page>("page", { channel, id, index: 0 })
          if (!active(w)) return
          // Poll can race a newer complete frame on the server. Accept only a
          // monotonic full replacement, never merge prefixes in the client.
          if (
            !isRow(page.data) ||
            typeof page.data.generation !== "number" ||
            page.data.generation < job.generation ||
            page.data.generation <= Number(watch.frame?.generation ?? 0)
          )
            throw Error("Invalid monitor generation")
          patch(w, {
            reading: false,
            frame: page.data,
            payloadBytes: page.payload_bytes,
            received: Date.now(),
          })
        }
        if (job.status === "watching" || job.status === "running")
          schedule(w, job.status === "running" ? 140 : 700)
      }).catch((e) => patch(w, { error: String(e), reading: false }))
    }, ms),
  )
}
export function beginWatch(
  input: Pick<Watch, "project" | "name" | "task" | "slots">,
  replace?: Channel,
  notice?: string,
) {
  const channel = replace ?? channels.find((c) => !current().items[c])
  if (!channel) throw Error("Stop a pinned task before adding another.")
  const old = current().items[channel]
  if (old?.exporting) throw Error("Wait for snapshot export to finish.")
  clearTimeout(timers.get(channel))
  const watch: Watch = {
    ...input,
    channel,
    epoch: ++issued,
    paused: false,
    reading: false,
    exporting: false,
    cancelRequested: false,
    exportJob: undefined,
    job: undefined,
    id: undefined,
    frame: undefined,
    received: undefined,
    payloadBytes: undefined,
    error: undefined,
    notice,
  }
  set((s) => ({ focus: channel, items: { ...s.items, [channel]: watch } }))
  void enqueue(channel, async () => {
    if (old?.id != null) await rpc("cancel", { channel, id: old.id }).catch(() => {})
    if (!active(watch)) return
    const { id } = await rpc<{ id: number }>("start", { channel, mode: "watch", task: watch.task })
    if (!active(watch)) {
      await rpc("cancel", { channel, id }).catch(() => {})
      return
    }
    patch(watch, { id })
    schedule(watch, 0)
  }).catch((e) => patch(watch, { error: String(e) }))
}
export function pauseWatch(w: Watch, paused: boolean) {
  const item = active(w)
  if (!item || item.reading || item.exporting) return
  patch(w, { paused })
  if (!paused) schedule(w, 0)
}
export function focusWatch(channel?: Channel) {
  set({ focus: channel })
}
export function showWatchExport(channel?: Channel) {
  const item = channel && current().items[channel]
  if (item && (!item.frame || item.exporting || item.reading || item.error)) return
  const old = current().save
  set({ save: channel })
  const prior = old && current().items[old]
  if (prior) schedule(prior, 0)
}
export function cancelWatchExport(w: Watch) {
  // Snapshot assignment changes the job ID. Let its owner cancel once it
  // knows the new ID, even if the user clicks while assignment is pending.
  if (active(w)?.exporting) patch(w, { cancelRequested: true })
}
export async function publishWatch(w: Watch, output: string) {
  const item = active(w)
  if (
    !item ||
    item.id == null ||
    item.exporting ||
    item.reading ||
    item.frame?.generation !== w.frame?.generation ||
    typeof item.frame?.generation !== "number"
  )
    throw Error("Select the current snapshot again.")
  const { id, channel } = item
  const generation = item.frame.generation
  patch(w, { exporting: true, cancelRequested: false, exportJob: undefined, notice: "" })
  await enqueue(channel, async () => {
    if (!active(w)) return
    const request = await rpc<{ id: number }>("snapshot", { channel, id, generation, output })
    if (!active(w)) {
      // Closing the window while the export is being assigned must cancel
      // the newly allocated worker, not its previous monitor ID.
      await rpc("cancel", { channel, id: request.id }).catch(() => {})
      return
    }
    patch(w, { id: request.id })
    while (active(w)) {
      const job = await rpc<Job>("poll", { channel, id: request.id })
      if (!active(w)) return
      if (job.id !== request.id) throw Error("Snapshot identity changed")
      if (job.status === "written") {
        patch(w, { exporting: false })
        showWatchExport()
        beginWatch(w, channel, "Saved generation " + generation)
        return
      }
      if (job.status !== "running") throw Error(job.error || "Could not write the snapshot")
      if (active(w)?.cancelRequested) {
        await rpc("cancel", { channel, id: request.id })
        if (!active(w)) return
        patch(w, { id: undefined, exporting: false })
        showWatchExport()
        beginWatch(w, channel, "Export cancellation requested")
        return
      }
      patch(w, { exportJob: job })
      await new Promise((resolve) => setTimeout(resolve, 160))
    }
  }).catch((e) => {
    patch(w, { exporting: false, error: String(e) })
    throw e
  })
}
export async function endWatch(w: Watch) {
  const item = active(w)
  if (!item) return
  const channel = item.channel
  clearTimeout(timers.get(channel))
  timers.delete(channel)
  set((s) => {
    const items = { ...s.items }
    delete items[channel]
    return {
      items,
      focus: s.focus === channel ? undefined : s.focus,
      save: s.save === channel ? undefined : s.save,
    }
  })
  await enqueue(channel, async () => {
    if (item.id != null) await rpc("cancel", { channel, id: item.id })
  })
}
export async function retireWatches() {
  await Promise.allSettled(Object.values(current().items).map(endWatch))
  await Promise.allSettled(Object.values(queued))
  set({ focus: undefined, save: undefined })
}
