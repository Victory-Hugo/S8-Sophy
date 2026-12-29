import { engine, type ColumnJob, type Task } from "./engine"

interface Query {
  task: Task
  offset: number
  limit: number
  search: string
}
interface Ticket extends Query {
  notify: (job: ColumnJob) => void
  id?: number
  timer?: ReturnType<typeof setTimeout>
}

// The Rust worker has a single header slot independent of its analysis slot.
// Queue consumers (e.g. an open parameter list and a model binding dialog) so
// one component's request never supersedes another component's in-flight job.
const waiting = new Set<Ticket>()
let active: Ticket | undefined
let starting: Promise<void> | undefined

function fail(ticket: Ticket, err: unknown) {
  if (active !== ticket) return
  active = undefined
  ticket.notify({
    id: ticket.id ?? 0,
    status: "failed",
    error: err instanceof Error ? err.message : String(err),
    progress: null,
    result: null,
    elapsed_ms: 0,
  })
  startNext()
}

async function poll(ticket: Ticket, id: number) {
  try {
    const job = await engine.columnsPoll(id)
    if (active !== ticket) return
    if (job.id !== id) throw Error("Unexpected column job ID")
    if (job.status === "ready" && (!job.result || job.result.offset !== ticket.offset))
      throw Error("Unexpected column page")
    if (job.status === "running") ticket.timer = setTimeout(() => void poll(ticket, id), 75)
    else active = undefined
    ticket.notify(job)
    startNext()
  } catch (e) {
    fail(ticket, e)
  }
}

function startNext() {
  if (active || starting) return
  const ticket = waiting.values().next().value
  if (!ticket) return
  waiting.delete(ticket)
  active = ticket
  starting = engine
    .columnsStart(ticket.task, ticket.offset, ticket.limit, ticket.search)
    .then(async ({ id }) => {
      // A late start must be retired before issuing a newer start, even if
      // the component that requested it has already unmounted.
      if (active !== ticket) {
        await engine.columnsCancel(id).catch(() => {})
        return
      }
      ticket.id = id
      void poll(ticket, id)
    })
    .catch((err) => fail(ticket, err))
    .finally(() => {
      starting = undefined
      startNext()
    })
}

function cancel(ticket: Ticket) {
  waiting.delete(ticket)
  if (ticket !== active) return
  active = undefined
  clearTimeout(ticket.timer)
  if (ticket.id !== undefined) void engine.columnsCancel(ticket.id).catch(() => {})
  startNext()
}

export function readColumns(query: Query, notify: Ticket["notify"]) {
  const ticket: Ticket = { ...query, notify }
  waiting.add(ticket)
  startNext()
  return () => cancel(ticket)
}

// Called before engine.idle() on a local/remote session transition.
export async function retireColumnReads() {
  waiting.clear()
  if (active) cancel(active)
  await starting
}
