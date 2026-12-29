import { afterEach, expect, it, vi } from "vitest"
import { invoke } from "@tauri-apps/api/core"
import { engine, type Task } from "../src/lib/engine"
import { addFiles, get, retireSession, run, stop, update } from "../src/lib/store"

// Only the transport handshake is exercised here. No calculation is started
// and no result rows or estimates are supplied by these tests.
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }))
const send = vi.mocked(invoke)
const emptyRequest = {} as Task
function pending() {
  let resolve!: (value: unknown) => void
  const reply = new Promise<unknown>((done) => {
    resolve = done
  })
  return { reply, resolve }
}

afterEach(async () => {
  stop()
  update({ modal: null })
  await engine.idle()
  send.mockReset()
})

it("waits for a late job ID and cancellation before replacing an engine", async () => {
  const start = pending()
  const cancel = pending()
  send.mockReturnValueOnce(start.reply).mockReturnValueOnce(cancel.reply)
  run(emptyRequest)
  await vi.waitFor(() => expect(send).toHaveBeenCalledTimes(1))
  update({ modal: "connection" })
  const retired = vi.fn()
  const closing = retireSession().then(retired)
  start.resolve({ id: 25 })
  await vi.waitFor(() => expect(send).toHaveBeenLastCalledWith("rpc", { request: { op: "cancel", id: 25 } }))
  expect(retired).not.toHaveBeenCalled()
  cancel.resolve({ cancelled: true })
  await closing
  expect(retired).toHaveBeenCalledOnce()
  expect(get().job).toBeUndefined()
  expect(get().pending).toBe(false)
})

it("drains outstanding header reads and ignores imports until the host switch completes", async () => {
  const columns = pending()
  send.mockReturnValueOnce(columns.reply)
  const read = engine.columns(emptyRequest, 0, 100, "")
  const previous = get().w
  update({ modal: "connection" })
  const retired = vi.fn()
  const closing = retireSession().then(retired)
  addFiles(["different-host.log"])
  run(emptyRequest)
  await Promise.resolve()
  expect(retired).not.toHaveBeenCalled()
  expect(get().w).toBe(previous)
  expect(send).toHaveBeenCalledTimes(1)
  columns.resolve({ names: [], total: 0, delphy: false })
  await Promise.all([read, closing])
  expect(retired).toHaveBeenCalledOnce()
})
