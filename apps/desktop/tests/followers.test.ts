import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { invoke } from "@tauri-apps/api/core"
import type { Task } from "../src/lib/engine"
import {
  beginWatch,
  cancelWatchExport,
  endWatch,
  pauseWatch,
  publishWatch,
  retireWatches,
  showWatchExport,
  useFollowers,
} from "../src/lib/followers"

// Test the asynchronous protocol and ownership only. Native tests exercise
// real append streams and the engine's statistical values.
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }))
const send = vi.mocked(invoke)
const messages = () =>
  send.mock.calls.map(([, args]) => (args as { request: Record<string, unknown> }).request)
const first = { project: "First", name: "A", task: { action: "monitor" } as Task, slots: [1] }
const second = { ...first, name: "B" }
const current = () => useFollowers.getState().items
function deferred() {
  let resolve!: (v: unknown) => void
  const promise = new Promise<unknown>((r) => {
    resolve = r
  })
  return { resolve, promise }
}
beforeEach(() => {
  vi.useFakeTimers()
})
afterEach(async () => {
  send.mockReset().mockResolvedValue({ cancelled: true })
  await retireWatches()
  vi.useRealTimers()
  send.mockReset()
})
it("keeps two jobs with identical server IDs independent", async () => {
  send.mockImplementation(async (_, args) => {
    const { op, channel } = (args as { request: { op: string; channel: number } }).request
    if (op === "start") return { id: 1 }
    if (op === "poll") return { id: 1, generation: channel, pages: 1, status: "watching" }
    if (op === "page") return { data: { generation: channel } }
    return { cancelled: true }
  })
  beginWatch(first)
  beginWatch(second)
  expect(() => beginWatch(second)).toThrow(/Stop a pinned task/)
  await vi.advanceTimersByTimeAsync(25)
  expect(current()[2]?.frame?.generation).toBe(2)
  expect(current()[3]?.frame?.generation).toBe(3)
  pauseWatch(current()[2]!, true)
  const count = send.mock.calls.length
  await vi.advanceTimersByTimeAsync(2200)
  expect(
    messages()
      .slice(count)
      .every((op) => op.channel === 3 && op.op === "poll"),
  ).toBe(true)
  await endWatch(current()[2]!)
  expect(messages().slice(-1)[0]).toEqual({ op: "cancel", id: 1, channel: 2 })
  expect(current()[3]?.name).toBe("B")
  expect(current()[2]).toBeUndefined()
})
it("retires an ID assigned during reconnection and ignores stale controls", async () => {
  const assigned = deferred()
  send
    .mockReturnValueOnce(assigned.promise)
    .mockResolvedValueOnce({ cancelled: true })
    .mockResolvedValueOnce({ id: 2 })
  beginWatch(first)
  await Promise.resolve()
  const old = current()[2]!
  beginWatch(second, 2)
  assigned.resolve({ id: 1 })
  await vi.advanceTimersByTimeAsync(0)
  await endWatch(old)
  expect(
    messages()
      .slice(0, 3)
      .map((v) => v.op),
  ).toEqual(["start", "cancel", "start"])
  expect(messages()[1]).toEqual({ op: "cancel", channel: 2, id: 1 })
  expect(current()[2]?.id).toBe(2)
  expect(current()[2]?.name).toBe("B")
})
it("prevents a delayed old page from replacing a fresh generation", async () => {
  const page = deferred()
  send
    .mockResolvedValueOnce({ id: 501 })
    .mockResolvedValueOnce({ id: 501, status: "watching", pages: 1, generation: 4 })
    .mockReturnValueOnce(page.promise)
  beginWatch(first)
  await vi.advanceTimersByTimeAsync(25)
  expect(current()[2]?.reading).toBe(true)
  pauseWatch(current()[2]!, true)
  expect(current()[2]?.paused).toBe(false)
  page.resolve({ data: { generation: 2 } })
  await vi.advanceTimersByTimeAsync(1500)
  expect(current()[2]?.error).toContain("generation")
  expect(current()[2]?.frame).toBeUndefined()
})
it("pins the displayed generation throughout a save, then restarts only the exported channel", async () => {
  send
    .mockResolvedValueOnce({ id: 5 })
    .mockResolvedValueOnce({ id: 5, status: "watching", pages: 1, generation: 8 })
    .mockResolvedValueOnce({ data: { generation: 8 } })
  beginWatch(first)
  await vi.advanceTimersByTimeAsync(30)
  showWatchExport(2)
  const pinned = current()[2]!
  await vi.advanceTimersByTimeAsync(1800)
  expect(send).toHaveBeenCalledTimes(3)
  send
    .mockResolvedValueOnce({ id: 6 })
    .mockResolvedValueOnce({ id: 6, status: "written" })
    .mockResolvedValueOnce({ cancelled: true })
    .mockResolvedValueOnce({ id: 7 })
  await publishWatch(pinned, "snapshot.json")
  expect(messages()[3]).toEqual({ op: "snapshot", channel: 2, id: 5, generation: 8, output: "snapshot.json" })
  expect(current()[2]?.epoch).not.toBe(pinned.epoch)
  expect(current()[2]?.notice).toContain("8")
  await expect(publishWatch(pinned, "stale.json")).rejects.toThrow(/current snapshot/)
})

async function openExport() {
  send
    .mockResolvedValueOnce({ id: 501 })
    .mockResolvedValueOnce({ id: 501, status: "watching", pages: 1, generation: 5 })
    .mockResolvedValueOnce({ data: { generation: 5 } })
  beginWatch(first)
  await vi.advanceTimersByTimeAsync(30)
  showWatchExport(2)
  return current()[2]!
}

it("cancels the assigned export without cancelling another watcher, then resumes monitoring", async () => {
  const w = await openExport()
  const assigned = deferred()
  send
    .mockReturnValueOnce(assigned.promise)
    .mockResolvedValueOnce({ id: 502, status: "running" })
    .mockResolvedValueOnce({ cancelled: true })
    .mockResolvedValueOnce({ id: 503 })
  const saving = publishWatch(w, "snapshot.json")
  cancelWatchExport(w)
  assigned.resolve({ id: 502 })
  await saving
  await Promise.resolve()
  expect(messages().filter((m) => m.op === "cancel")).toEqual([{ op: "cancel", channel: 2, id: 502 }])
  expect(current()[2]?.notice).toContain("cancellation")
  expect(current()[2]?.cancelRequested).toBe(false)
  expect(useFollowers.getState().save).toBeUndefined()
  expect(current()[2]?.id).toBe(503)
})

it("shows live export progress and reports a completed write if it won the cancellation race", async () => {
  const w = await openExport()
  send
    .mockResolvedValueOnce({ id: 502 })
    .mockResolvedValueOnce({
      id: 502,
      status: "running",
      progress: { stage: "reading", done: 15, total: 56 },
    })
    .mockResolvedValueOnce({ id: 502, status: "written" })
    .mockResolvedValueOnce({ cancelled: true })
    .mockResolvedValueOnce({ id: 503 })
  const saving = publishWatch(w, "snapshot.json")
  await vi.advanceTimersByTimeAsync(100)
  expect(current()[2]?.exportJob?.progress?.done).toBe(15)
  cancelWatchExport(w)
  await vi.advanceTimersByTimeAsync(60)
  await saving
  expect(current()[2]?.notice).toBe("Saved generation 5")
  expect(current()[2]?.exportJob).toBeUndefined()
  cancelWatchExport(w)
  expect(current()[2]?.cancelRequested).toBe(false)
})
