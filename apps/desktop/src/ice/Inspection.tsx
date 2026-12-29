import { useMemo, useEffect, useState } from "react"
import { ArrowDown, ArrowUp, FileChartLine, Folder, Network } from "lucide-react"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { rpc, type Progress } from "@/lib/engine"
import { confirmFiles, get, update, useApp } from "@/lib/store"
import { guessKind, type Kind } from "@/lib/workspace"

interface Segment {
  index: number
  reason: string
  first_state: string | null
  last_state: string | null
  records: number
}
interface Entry {
  index: number
  path: string
  kind: "log" | "tree" | "directory" | "unknown"
  source: string
  chain: number | null
  columns: number
  missing: string[]
  extra: string[]
  first_state: string | null
  last_state: string | null
  records: number
  segment_count: number
  segments: Segment[]
  complete: boolean
  warnings: string[]
  error: string | null
}
interface Review {
  offset: number
  total: number
  files: Entry[]
  warnings: string[]
  sets_complete: boolean
  intersection: string[]
  difference: string[]
  intersection_total: number
  difference_total: number
}
interface Check {
  id: number
  status: string
  progress: Progress | null
  result: Review | null
  error: string | null
}
type Choice = Kind | "skip"

function labels(paths: string[]) {
  const parts = paths.map((path) => path.split(/[\\/]/))
  const occurrences = new Map<string, number>()
  for (const tokens of parts) {
    for (let i = 0; i < tokens.length; i++) {
      const key = tokens.slice(-1 - i).join("/")
      occurrences.set(key, (occurrences.get(key) ?? 0) + 1)
    }
  }
  return parts.map((tokens, i) => {
    for (let j = 1; j < tokens.length; j++) {
      const key = tokens.slice(-j).join("/")
      if (occurrences.get(key) === 1) return key
    }
    return paths[i]
  })
}
function note(v: string[], n: number) {
  return v.join(", ") + (v.length < n ? " …" : "") || "None"
}
export function Inspection() {
  const review = useApp((s) => s.review)!
  const { paths, kind } = review
  const catalog = useApp((s) => s.catalog)
  const w = useApp((s) => s.w)
  const [order, sort] = useState(() => paths.map((_, i) => i))
  const [choice, setChoice] = useState<Record<number, Choice>>({})
  const [files, setFiles] = useState<Record<number, Entry>>({})
  const [page, go] = useState(0)
  const [reload, checkAgain] = useState(0)
  const [data, setData] = useState<Review>()
  const [progress, setProgress] = useState<Progress | null>(null)
  const [error, setError] = useState("")
  const names = useMemo(() => labels(paths), [paths])
  const limit = 256
  const pages = Math.ceil(paths.length / limit)
  const offset = page * limit
  const close = () => update({ review: undefined, modal: null })
  useEffect(() => {
    if (!catalog) return
    let old = false
    let id: number | undefined
    let timer: ReturnType<typeof setTimeout>
    setData(undefined)
    setProgress(null)
    setError("")
    const fail = (err: unknown) => {
      if (!old) setError(String(err))
    }
    async function poll() {
      if (old || get().review !== review) return
      const reply = await rpc<Check>("columns_poll", { channel: 4, id })
      if (old || get().review !== review) return
      setProgress(reply.progress)
      if (reply.status === "running") {
        timer = setTimeout(() => void poll().catch(fail), 85)
        return
      }
      const scan = reply.result
      if (reply.status !== "ready" || !scan || scan.offset !== offset)
        throw Error(reply.error || "File inspection stopped")
      setFiles((prev) => {
        const next = { ...prev }
        for (const file of scan.files) next[file.index - 1] = file
        return next
      })
      setData(scan)
    }
    const cancel = () => {
      if (id != null) void rpc("columns_cancel", { channel: 4, id }).catch(() => {})
    }
    const task = { ...catalog.defaults, inputs: paths, action: "analyse", ...w.resources }
    void rpc<{ id: number }>("inspect_start", { channel: 4, task, offset, limit })
      .then((job) => {
        id = job.id
        if (old) {
          cancel()
          return
        }
        return poll()
      })
      .catch(fail)
    return () => {
      old = true
      clearTimeout(timer)
      cancel()
    }
  }, [catalog, review, paths, offset, reload, w.resources])
  const pick = (i: number): Choice =>
    choice[i] ??
    (files[i]?.error
      ? "skip"
      : (kind ??
        (files[i]?.kind === "tree" ? "trees" : files[i]?.kind === "log" ? "logs" : guessKind(paths[i]))))
  const entries = order.flatMap((i) => {
    const type = pick(i)
    return type === "skip" ? [] : [{ path: paths[i], kind: type }]
  })
  const chains = { logs: new Map<string, number>(), trees: new Map<string, number>() }
  const nextSlot = { logs: 1, trees: 1 }
  for (const k of ["logs", "trees"] as const)
    w[k].forEach((s, i) => {
      const id = s.slot ?? i + 1
      chains[k].set(s.path, id)
      nextSlot[k] = Math.max(nextSlot[k], id + 1)
    })
  for (const entry of entries) {
    const map = chains[entry.kind]
    if (!map.has(entry.path)) map.set(entry.path, nextSlot[entry.kind]++)
  }
  function move(index: number, delta: number) {
    const next = [...order]
    const i = next.indexOf(index)
    ;[next[i], next[i + delta]] = [next[i + delta], next[i]]
    sort(next)
  }
  const complete = order.every((i) => !!files[i])
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent className="wide-modal inspection">
        <DialogHeader>
          <DialogTitle>Review files</DialogTitle>
          <DialogDescription>
            Check the detected formats and chain order. Each input is independent. Restart segments stay in
            their original file.
          </DialogDescription>
        </DialogHeader>
        {error ? (
          <div role="alert" className="alert">
            {error}{" "}
            <Button size="sm" onClick={() => checkAgain((n) => n + 1)}>
              Retry
            </Button>
          </div>
        ) : !data ? (
          <div role="status" className="row">
            Inspecting files… <progress value={progress?.done} max={progress?.total ?? 1} />
          </div>
        ) : (
          <>
            <div className="review-files">
              {order
                .filter((i) => i >= offset && i < offset + limit)
                .map((i) => {
                  const file = files[i],
                    group = pick(i)
                  const Icon =
                    file.kind === "directory" ? Folder : group === "trees" ? Network : FileChartLine
                  return (
                    <article key={i} className="review-file">
                      <div className="row">
                        <Icon size={17} />
                        <strong className="truncate" title={paths[i]}>
                          {names[i]}
                        </strong>
                        <div className="spacer" />
                        {group !== "skip" && (
                          <span>
                            {group === "logs" ? "Chain" : "Tree set"} {chains[group].get(paths[i])}
                          </span>
                        )}
                        <select
                          aria-label={"File type " + (i + 1)}
                          value={group}
                          onChange={(e) => setChoice({ ...choice, [i]: e.target.value as Choice })}
                        >
                          <option value="logs">Log</option>
                          <option value="trees">Trees</option>
                          <option value="skip">Exclude</option>
                        </select>
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          aria-label={"Move file " + (i + 1) + " earlier"}
                          disabled={order.indexOf(i) === 0}
                          onClick={() => move(i, -1)}
                        >
                          <ArrowUp />
                        </Button>
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          aria-label={"Move file " + (i + 1) + " later"}
                          disabled={order.indexOf(i) === order.length - 1}
                          onClick={() => move(i, 1)}
                        >
                          <ArrowDown />
                        </Button>
                      </div>
                      <p className="hint">
                        {file.source} {file.columns > 0 && " · " + file.columns + " parameters"} ·{" "}
                        {file.records.toLocaleString("en-US")}{" "}
                        {file.complete ? "records" : "records inspected"}{" "}
                        {file.first_state !== null &&
                          " · State " + file.first_state + " – " + file.last_state}
                      </p>
                      {file.error && <p role="alert">{file.error}</p>}
                      {file.warnings.map((text) => (
                        <p key={text} className="inspection-note">
                          {text}
                        </p>
                      ))}
                      {(file.segment_count > 1 || file.missing.length > 0 || file.extra.length > 0) && (
                        <details>
                          <summary>{file.segment_count} segments · Column differences</summary>
                          {file.segments.map((s) => (
                            <div key={s.index}>
                              Segment {s.index} · {s.reason} · {s.first_state} – {s.last_state} · {s.records}{" "}
                              records
                            </div>
                          ))}
                          <p>Missing {file.missing.join(", ") || "—"}</p>
                          <p>Additional {file.extra.join(", ") || "—"}</p>
                        </details>
                      )}
                    </article>
                  )
                })}
            </div>
            {data.sets_complete ? (
              <details className="review-sets">
                <summary>
                  {data.intersection_total} shared parameters · {data.difference_total} differences
                </summary>
                <p>Shared · {note(data.intersection, data.intersection_total)}</p>
                <p>Differences · {note(data.difference, data.difference_total)}</p>
              </details>
            ) : (
              <p className="inspection-note">Column sets unavailable. Inspect a smaller group of files.</p>
            )}
            {data.warnings.map((text) => (
              <p key={text} className="inspection-note">
                {text}
              </p>
            ))}
          </>
        )}
        <DialogFooter>
          {pages > 1 && (
            <div className="row">
              <Button size="xs" disabled={!page} onClick={() => go(page - 1)}>
                Back
              </Button>
              Page {page + 1} / {pages}
              <Button disabled={page >= pages - 1} size="xs" onClick={() => go(page + 1)}>
                Next
              </Button>
            </div>
          )}
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button disabled={!complete || !entries.length || !data} onClick={() => confirmFiles(entries)}>
            Import files
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
