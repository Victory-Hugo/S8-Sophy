import { afterEach, expect, it, vi } from "vitest"
import { invoke } from "@tauri-apps/api/core"
import { readColumns, retireColumnReads } from "../src/lib/columns"
import { engine, type Task } from "../src/lib/engine"

// IPC lifecycle tests only. Scientific results are exercised with the real
// Rust worker in browser.mjs.
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }))
const send = vi.mocked(invoke)
const query = { task: {} as Task, offset: 0, limit: 100, search: "" }
function pending() {
  let resolve!: (value: unknown) => void
  const reply = new Promise<unknown>((done) => {
    resolve = done
  })
  return { reply, resolve }
}
const done = (id: number) => ({
  id,
  status: "ready",
  result: { names: [], offset: 0, total: 0, delphy: false },
})
const ops = () => send.mock.calls.map(([, args]) => (args as { request: { op: string } }).request.op)
const expectLast = (op: string, id: number) =>
  expect(send).toHaveBeenLastCalledWith("rpc", { request: { op, id } })

afterEach(async () => {
  await retireColumnReads()
  await engine.idle()
  send.mockReset()
})

it("queues independent consumers, removes a queued query and reports only matching progress", async () => {
  const a = vi.fn(),
    b = vi.fn(),
    c = vi.fn()
  send
    .mockResolvedValueOnce({ id: 11 })
    .mockResolvedValueOnce({
      id: 11,
      status: "running",
      progress: { stage: "Scanning", done: 1, total: null },
    })
    .mockResolvedValueOnce(done(11))
    .mockResolvedValueOnce({ id: 12 })
    .mockResolvedValueOnce(done(12))
  readColumns(query, a)
  const cancel = readColumns(query, b)
  readColumns(query, c)
  cancel()
  await vi.waitFor(() => expect(c).toHaveBeenCalledOnce())
  expect(ops()).toEqual(["columns_start", "columns_poll", "columns_poll", "columns_start", "columns_poll"])
  expect(a.mock.calls[0][0].progress).toEqual({ stage: "Scanning", done: 1, total: null })
  expect(a).toHaveBeenLastCalledWith(done(11))
  expect(b).not.toHaveBeenCalled()
  expect(c).toHaveBeenCalledWith(done(12))
})

it("waits for a late start ID before issuing a replacement", async () => {
  const delayed = pending(),
    retired = pending()
  const a = vi.fn(),
    b = vi.fn()
  send
    .mockReturnValueOnce(delayed.reply)
    .mockReturnValueOnce(retired.reply)
    .mockResolvedValueOnce({ id: 14 })
    .mockResolvedValueOnce(done(14))
  const cancel = readColumns(query, a)
  cancel()
  readColumns({ ...query, search: "new" }, b)
  delayed.resolve({ id: 13 })
  await vi.waitFor(() => expectLast("columns_cancel", 13))
  expect(send).toHaveBeenCalledTimes(2)
  retired.resolve({ cancelled: true })
  await vi.waitFor(() => expect(b).toHaveBeenCalledWith(done(14)))
  expect(a).not.toHaveBeenCalled()
})

it("ignores late pages after reverting to the same query without blocking the replacement", async () => {
  const delayed = pending()
  const a = vi.fn(),
    b = vi.fn()
  send
    .mockResolvedValueOnce({ id: 15 })
    .mockReturnValueOnce(delayed.reply)
    .mockResolvedValueOnce({ cancelled: true })
    .mockResolvedValueOnce({ id: 16 })
    .mockResolvedValueOnce(done(16))
  const cancel = readColumns(query, a)
  await vi.waitFor(() => expectLast("columns_poll", 15))
  cancel()
  cancel()
  readColumns(query, b)
  await vi.waitFor(() => expect(b).toHaveBeenCalledWith(done(16)))
  delayed.resolve(done(15))
  await engine.idle()
  expect(a).not.toHaveBeenCalled()
  expect(ops()).toEqual(["columns_start", "columns_poll", "columns_cancel", "columns_start", "columns_poll"])
})

it("drains late starts and discards waiting tickets on a host switch", async () => {
  const delayed = pending(),
    a = vi.fn(),
    b = vi.fn(),
    retired = vi.fn()
  send.mockReturnValueOnce(delayed.reply).mockResolvedValueOnce({ cancelled: true })
  readColumns(query, a)
  readColumns(query, b)
  const drained = retireColumnReads().then(retired)
  await Promise.resolve()
  expect(retired).not.toHaveBeenCalled()
  delayed.resolve({ id: 17 })
  await drained
  expectLast("columns_cancel", 17)
  expect(send).toHaveBeenCalledTimes(2)
  expect(a).not.toHaveBeenCalled()
  expect(b).not.toHaveBeenCalled()
})

it("recovers after transport errors and timeouts", async () => {
  const a = vi.fn(),
    b = vi.fn(),
    c = vi.fn()
  send
    .mockRejectedValueOnce(Error("disconnected"))
    .mockResolvedValueOnce({ id: 18 })
    .mockResolvedValueOnce({ id: 18, status: "failed", error: "timed out" })
    .mockResolvedValueOnce({ id: 19 })
    .mockResolvedValueOnce(done(19))
  readColumns(query, a)
  readColumns(query, b)
  readColumns(query, c)
  await vi.waitFor(() => expect(c).toHaveBeenCalledWith(done(19)))
  expect(a).toHaveBeenCalledWith(expect.objectContaining({ status: "failed", error: "disconnected" }))
  expect(b).toHaveBeenCalledWith(expect.objectContaining({ status: "failed", error: "timed out" }))
})
