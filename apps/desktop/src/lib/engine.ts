// All computation runs in Rust. This file is the single IPC boundary.
import { invoke, isTauri } from "@tauri-apps/api/core"

export function showMainWindow() {
  if (isTauri()) return invoke<void>("frontend_ready")
}

export const actions = [
  "analyse",
  "trace",
  "demography",
  "annotate",
  "treetrace",
  "combine",
  "monitor",
] as const
export type Action = (typeof actions)[number]
export type Compat = "sophy" | "tracer" | "beastx" | "beast2"
export type InputFormat = Exclude<Compat, "sophy" | "tracer"> | "auto" | "delphy"
export type Burnin = { percent: number } | { samples: number } | { states: number | string }
export type Options = Record<string, string>
export interface Task {
  version: 1
  inputs: string[]
  action: Action
  compat: Compat
  input_format: InputFormat
  burnin: Burnin | null
  chain_burnin: Record<string, Burnin>
  thin: number
  columns: string[]
  output: string | null
  format: "json" | "tsv" | "native"
  threads: number
  memory_limit: number
  temp_dir: string
  temp_limit: number
  options: Options
}
export interface Spec {
  name: string
  value: string
  help: string
}
export interface Catalog {
  version: string
  actions: Record<Action, Spec[]>
  defaults: Task
  outputs: string[]
}
export type Mode = "preview" | "export" | "watch"
export type Row = Record<string, unknown>
export interface Progress {
  stage: string
  done: number
  total: number | null
}
export interface Job {
  id: number
  status: "running" | "ready" | "watching" | "written" | "failed" | "cancelled"
  progress: Progress | null
  elapsed_ms: number
  pages: number
  bytes: number
  generation: number
  error: string | null
}
export interface Page {
  payload_bytes?: number
  slices?: { name: string; offset: number; total: number }[]
  data: unknown
  text: string | null
  offset: number
  pages: number
}
export interface Columns {
  indexes?: number[]
  names: string[]
  skygrid?: Options
  total: number
  offset: number
  delphy: boolean
}
export interface ColumnJob extends Pick<Job, "id" | "elapsed_ms" | "progress" | "error"> {
  status: "running" | "ready" | "failed" | "cancelled"
  result: Columns | null
}
// A host switch must wait for outstanding reads and cancellations. The native
// bridge serializes requests, but arrival order depends on the thread pool.
const outstanding = new Set<Promise<unknown>>()
export function rpc<T>(op: string, args: Row = {}) {
  const reply = invoke<T>("rpc", { request: { op, ...args } })
  outstanding.add(reply)
  const settled = () => outstanding.delete(reply)
  void reply.then(settled, settled)
  return reply
}
export const engine = {
  async idle() {
    while (outstanding.size) await Promise.allSettled(outstanding)
  },
  catalog: () => rpc<Catalog>("catalog"),
  columnsStart: (task: Task, offset: number, limit: number, search: string, timeout_ms = 30000) =>
    rpc<{ id: number }>("columns_start", { task, offset, limit, search, timeout_ms }),
  columnsPoll: (id: number) => rpc<ColumnJob>("columns_poll", { id }),
  columnsCancel: (id: number) => rpc<{ cancelled: true }>("columns_cancel", { id }),
  start: (task: Task, mode: Mode) => rpc<{ id: number }>("start", { task, mode }),
  poll: (id: number) => rpc<Job>("poll", { id }),
  recall: (id: number) => rpc<{ id: number }>("recall", { id }),
  page: (id: number, index: number) => rpc<Page>("page", { id, index }),
  cancel: (id: number) => rpc<{ cancelled: true }>("cancel", { id }),
  snapshot: (id: number, output: string, generation: number) =>
    rpc<{ id: number }>("snapshot", { id, output, generation }),
  publish: (id: number, format: Task["format"], output: string | null, extras: Options) =>
    rpc<{ id: number }>("publish", { id, format, output, extras }),
  render: (task: Task) => rpc<{ id: number }>("render", { task }),
  connect: (host: string, executable: string) => rpc<Catalog>("connect", { host, executable }),
  disconnect: () => rpc<Catalog>("disconnect"),
  save: (path: string, project: object) => rpc<{ saved: true }>("save_project", { path, project }),
  open: (path: string) => rpc<unknown>("open_project", { path }),
}
export function isRow(item: unknown): item is Row {
  return item !== null && typeof item === "object" && !Array.isArray(item)
}
export function rows(value: unknown): Row[] {
  return Array.isArray(value) ? value.filter(isRow) : isRow(value) ? [value] : []
}
