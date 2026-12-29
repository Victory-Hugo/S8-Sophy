import { useEffect, useMemo, useState } from "react"
import {
  Activity,
  AudioLines,
  ChartNoAxesCombined,
  FilePlus2,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Square,
  Table2,
} from "lucide-react"
import { rows, type Row, type Job } from "../lib/engine"
import { get, retry, update, useApp } from "../lib/store"
import { beginWatch, focusWatch, pauseWatch, useFollowers, type Watch } from "../lib/followers"
import { fileName } from "../lib/workspace"
import { chooseFiles, useTask } from "../lib/hooks"
import { display } from "../lib/format"
import { chainColor } from "./traceAxis"
import { parameterName, pretty } from "./traceModel"
import { navigate } from "./Shell"
import { Trend, Pick } from "./Trends"
import { AddWatch, SaveWatch, ConfirmStop, type CancelTarget } from "./WatchDialogs"
import "./live.css"

type View = CancelTarget & {
  slots: number[]
  paths: string[]
  job?: Job
  frame?: Row
  received?: number
  payloadBytes?: number
  paused: boolean
  reading: boolean
  error?: string
  delay: number
  notice?: string
  stopped: boolean
}
function duration(ms: number) {
  const t = Math.trunc(ms / 1000)
  return t >= 3600
    ? Math.trunc(t / 3600) + "h " + Math.trunc((t / 60) % 60) + "m"
    : t >= 60
      ? Math.trunc(t / 60) + "m " + (t % 60) + "s"
      : t + "s"
}
function formatTime(stamp?: number) {
  return stamp ? new Date(stamp).toLocaleTimeString("en-GB") : "—"
}
function tick(view: View, now: number) {
  const chains = rows(view.frame?.chains)
  const failed = chains.find((c) => c.error)
  const reason =
    view.error ||
    (failed ? "Chain " + (view.slots[Number(failed.chain) - 1] ?? failed.chain) + " · " + failed.error : "")
  if (view.watch?.exporting) return { status: "Exporting snapshot", reason }
  if (reason) return { status: "Failed", reason }
  if (view.stopped) return { status: "Stopped", reason }
  if (view.paused) return { status: "Paused view", reason }
  if (view.job?.status === "ready") return { status: "Complete", reason }
  if (view.reading || view.job?.status === "running") return { status: "Refreshing diagnostics", reason }
  if (!chains.some((c) => Number(c.complete) > 0)) return { status: "Waiting for data", reason }
  if (view.received && now - view.received > Math.max(4000, view.delay * 3))
    return { status: "No new samples", reason }
  return { status: "Running", reason }
}

function primaryName(watch?: Watch) {
  return watch ? "Pinned · " + watch.channel + "." + watch.epoch : "Project"
}
function canPause(view: View) {
  return view.job?.status === "watching" && !view.stopped && !view.reading && !view.watch?.exporting
}
function pause(view: View) {
  if (view.watch) pauseWatch(view.watch, !view.paused)
  else if (view.job?.id === get().job?.id) update({ paused: !view.paused })
}
function reconnect(view: View) {
  if (view.watch) beginWatch(view.watch, view.watch.channel)
  else retry()
}
function PauseButton({ view, icon = false }: { view: View; icon?: boolean }) {
  const Icon = view.paused ? Play : Pause
  const action = view.paused ? "Resume" : "Pause"
  return (
    <button
      className={icon ? "sp-neutral-btn" : "sp-btn"}
      disabled={!canPause(view)}
      title={action + " view · " + view.name}
      aria-label={icon ? action + " " + view.name : action + " updates"}
      onClick={() => pause(view)}
    >
      <Icon className="sp-icon" />
      {!icon && action + " updates"}
    </button>
  )
}
function Progress({ view, chains }: { view: View; chains: Row[] }) {
  const [index, focus] = useState("1")
  const selected = chains.find((c) => String(c.chain) === index) ?? chains[0]
  const slot = (c: Row) => view.slots[Number(c.chain) - 1] ?? Number(c.chain)
  const label = selected ? "Chain " + slot(selected) : "Waiting for data"
  const tint = selected ? chainColor(slot(selected)) : "var(--sp-muted)"
  const count = Number(selected?.complete ?? 0)
  return (
    <article className="sp-card sp-progress">
      <div className="sp-row sp-between">
        <h2>Run progress</h2>
        {chains.length > 0 && (
          <Pick
            label="Progress chain"
            value={String(selected.chain)}
            items={chains.map((c) => [String(c.chain), "Chain " + slot(c)])}
            choose={focus}
          />
        )}
      </div>
      <div className="sp-ring" title={label + " · complete records, target unspecified"}>
        <svg viewBox="0 0 120 120" aria-hidden="true">
          <circle cx="60" cy="60" r="54" stroke="var(--sp-line)" fill="none" strokeWidth="7" />
          <circle
            cx="60"
            cy="60"
            r="54"
            stroke={tint}
            fill="none"
            strokeWidth="4.5"
            strokeLinecap="round"
            strokeDasharray="1 7.48"
          />
        </svg>
        <strong data-complete={count} className={count > 99999 ? "large-count" : ""} title={String(count)}>
          {pretty(count)}
        </strong>
        <span className="sp-hint">records read</span>
      </div>
      <p title="Latest complete state on disk and the last retained state used for diagnostics">
        <span className="sp-muted">Latest state </span>
        <b data-latest={display(selected?.latest)}>{display(selected?.latest)}</b>
        <br />
        <span className="sp-muted">Analysed to </span>
        <b data-cutoff={display(selected?.cutoff)}>{display(selected?.cutoff)}</b>
      </p>
      <div className="sp-row sp-between sp-muted">
        <span>{pretty(Number(selected?.retained ?? 0))} retained</span>
        <span>
          {chains.length} {chains.length === 1 ? "chain" : "chains"}
        </span>
      </div>
    </article>
  )
}
function toView(watch: Watch): View {
  return {
    ...watch,
    watch,
    identity: primaryName(watch) + " / " + (watch.id ?? "starting"),
    paths: watch.task.inputs,
    delay: Number(watch.task.options["interval-ms"] ?? 1000),
    stopped: false,
  }
}
function sourceText(paths: string[]) {
  return paths.length
    ? fileName(paths[0]) + (paths.length === 1 ? "" : " + " + (paths.length - 1))
    : "No files"
}
function Tasks({
  views,
  selected,
  now,
  cancel,
  add,
}: {
  views: View[]
  selected?: View
  now: number
  cancel: (v: View) => void
  add: () => void
}) {
  const [filter, choose] = useState("any")
  const pinned = views.filter((v) => v.watch).length
  const visible = views.filter((v) => {
    const { status } = tick(v, now)
    if (filter === "any") return true
    const group =
      status === "Failed"
        ? "issues"
        : status === "Paused view"
          ? "paused"
          : status === "Complete" || status === "Stopped"
            ? "done"
            : "running"
    return group === filter
  })
  return (
    <article className="sp-card sp-tasks">
      <div className="sp-row sp-between">
        <div className="sp-row">
          <h2>Tasks</h2>
          <span className="sp-pill" id="taskCount">
            {views.length}
          </span>
        </div>
        <div className="sp-actions">
          <Pick
            label="Filter tasks"
            id="taskFilter"
            items={[
              ["any", "All tasks"],
              ["running", "Active"],
              ["paused", "Paused"],
              ["done", "Finished"],
              ["issues", "Failed"],
            ]}
            value={filter}
            choose={choose}
          />
          <button
            className="sp-btn"
            disabled={pinned >= 2}
            title={
              pinned >= 2
                ? "Stop a pinned task to free a slot"
                : "Add a watcher that stays active across projects"
            }
            onClick={add}
          >
            <Plus className="sp-icon" />
            Add task
          </button>
        </div>
      </div>
      <div className="sp-scroller" role="region" aria-label="Task list" tabIndex={0}>
        <table className="sp-table">
          <thead>
            <tr>
              <th>Task</th>
              <th>Project</th>
              <th>Status</th>
              <th>Progress</th>
              <th>Observed</th>
              <th>Actions</th>
            </tr>
          </thead>
          <tbody id="tasks">
            {visible.map((v) => {
              const { status, reason } = tick(v, now)
              const chains = rows(v.frame?.chains)
              const frozen = v.paused || v.job?.status !== "watching" || !!reason
              const elapsed = v.received
                ? Number(v.frame?.observed_seconds) * 1000 + (frozen ? 0 : Math.max(0, now - v.received))
                : v.job?.elapsed_ms
              return (
                <tr
                  key={v.identity}
                  data-channel={v.watch?.channel ?? 0}
                  data-id={v.id}
                  data-generation={String(v.frame?.generation ?? "")}
                  data-state={status}
                  data-selected={v === selected}
                  data-transfer={v.payloadBytes ?? v.job?.bytes ?? 0}
                >
                  <td>
                    <button
                      className="sp-link"
                      aria-pressed={v === selected}
                      title={v.name + " · " + v.identity}
                      onClick={() => focusWatch(v.watch?.channel)}
                    >
                      <Activity className="sp-icon" />
                      <strong className="truncate">{v.name}</strong>
                    </button>
                    <small>
                      {primaryName(v.watch)} · {sourceText(v.paths)}
                    </small>
                  </td>
                  <td title={v.project}>
                    <span className="truncate">{v.project}</span>
                  </td>
                  <td>
                    <span
                      className="task-status"
                      data-tone={reason ? "bad" : v.paused ? "check" : "normal"}
                      title={reason || v.notice}
                    >
                      {status}
                    </span>
                  </td>
                  <td
                    title={chains
                      .map(
                        (c, i) =>
                          "C" +
                          (v.slots[i] ?? c.chain) +
                          " · " +
                          c.complete +
                          " complete, " +
                          c.retained +
                          " retained",
                      )
                      .join("\n")}
                  >
                    {chains.length ? (
                      <>
                        <b>{pretty(Number(chains[0].complete))}</b> records
                        {chains.length > 1 ? " · C" + (v.slots[0] ?? 1) : ""}
                      </>
                    ) : (
                      "—"
                    )}
                  </td>
                  <td>{elapsed != null ? duration(elapsed) : "—"}</td>
                  <td>
                    <div className="sp-row">
                      {reason || v.stopped ? (
                        <button
                          className="sp-neutral-btn"
                          aria-label={"Reconnect " + v.name}
                          title="Restart with a fresh file snapshot"
                          onClick={() => reconnect(v)}
                        >
                          <RefreshCw className="sp-icon" />
                        </button>
                      ) : (
                        v.job?.status !== "ready" && <PauseButton view={v} icon />
                      )}
                      {!v.stopped && (v.watch || (v.id != null && v.job?.status !== "ready")) && (
                        <button
                          className="sp-neutral-btn"
                          aria-label={"Stop " + v.name}
                          title={"Stop " + v.name}
                          disabled={v.watch?.exporting}
                          onClick={() => cancel(v)}
                        >
                          <Square className="sp-icon" />
                        </button>
                      )}
                    </div>
                  </td>
                </tr>
              )
            })}
            {!visible.length && (
              <tr>
                <td colSpan={6} className="sp-muted">
                  {views.length ? "No matching tasks" : "Add a task or import files to start monitoring."}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      <span className="sp-hint">
        The project watcher follows this view. Pinned tasks continue across projects on this connection.{" "}
        {pinned} of 2 pinned.
      </span>
    </article>
  )
}

export function Live({ details }: { details: () => void }) {
  const task = useTask()
  const { w, job, result, notice, paused, reading, received, error, pending, host } = useApp()
  const { items, focus, save } = useFollowers()
  const [target, cancel] = useState<CancelTarget>()
  const [adding, show] = useState(false)
  const [now, clock] = useState(Date.now)
  const [parameter, select] = useState("")
  useEffect(() => {
    const id = setInterval(() => clock(Date.now()), 1000)
    return () => clearInterval(id)
  }, [])
  const views = Object.values(items).map(toView)
  const slots = useMemo(
    () => w[w.monitorKind].map((s, i) => (s.enabled ? (s.slot ?? i + 1) : 0)).filter(Boolean),
    [w.logs, w.trees, w.monitorKind],
  )
  if (task?.inputs.length) {
    views.unshift({
      slots,
      name: w.monitorKind === "trees" ? "Monitor trees" : "Monitor chains",
      project: w.name,
      paths: task.inputs,
      job,
      frame: rows(result?.data)[0],
      id: job?.id,
      identity: "project / " + (job?.id ?? "starting"),
      error,
      notice,
      delay: Number(task.options["interval-ms"] ?? 1000),
      received,
      payloadBytes: result?.payload_bytes,
      paused,
      reading,
      stopped: !pending && !error && !job && !!notice,
    })
  }
  const selected = views.find((v) => v.watch?.channel === focus) ?? views[0]
  const frame = selected?.frame
  const chains = rows(frame?.chains)
  const parameters = rows(frame?.parameters)
  const current = parameters.find((p) => p.column === parameter) ?? parameters[0]
  const { status, reason } = selected ? tick(selected, now) : { status: "Waiting for data", reason: "" }
  const primary = selected && !selected.watch
  const timing = selected?.received && frame ? " · Updated " + formatTime(selected.received) : ""
  const origin = selected ? (host ? "SSH" : "Local") + " · " + sourceText(selected.paths) : ""
  return (
    <section className="sp-page" id="live" aria-labelledby="liveHeading">
      <div className="sp-page-head">
        <div className="sp-row live-title">
          <h1 id="liveHeading">Live monitor</h1>
          <div
            className="live-meta"
            data-generation={frame?.generation == null ? undefined : String(frame.generation)}
          >
            <span className="task-status" data-tone={reason ? "bad" : selected?.paused ? "check" : "normal"}>
              {status}
              {timing}
            </span>
            <span className="sp-hint truncate" title={origin}>
              {origin}
              {selected?.notice ? " · " + selected.notice : ""}
            </span>
          </div>
        </div>
        <div className="sp-actions">
          {parameters.length > 1 ? (
            <Pick
              label="Displayed parameter"
              items={parameters.map((p) => [String(p.column), parameterName(String(p.column))])}
              value={String(current?.column)}
              choose={select}
            />
          ) : (
            current && (
              <span className="sp-pill truncate" title={String(current.column)}>
                {parameterName(String(current.column))}
              </span>
            )
          )}
          {selected &&
            (reason || selected.stopped ? (
              <button className="sp-btn" onClick={() => reconnect(selected)}>
                <RefreshCw className="sp-icon" />
                Reconnect
              </button>
            ) : (
              selected.job?.status !== "ready" && <PauseButton view={selected} />
            ))}
          {primary ? (
            <>
              <button className="sp-btn" onClick={details}>
                <Table2 className="sp-icon" />
                Details
              </button>
              {w.monitorKind === "logs" && (
                <button className="sp-btn" data-weight="primary" onClick={() => navigate("Traces")}>
                  <AudioLines className="sp-icon" />
                  View traces
                </button>
              )}
            </>
          ) : (
            <button
              className="sp-btn"
              onClick={() => {
                focusWatch()
                void chooseFiles()
              }}
            >
              <FilePlus2 className="sp-icon" />
              Import files
            </button>
          )}
        </div>
      </div>
      {reason && (
        <div className="live-warning" role="alert">
          {reason}
        </div>
      )}
      {selected ? (
        <div className="sp-live-grid">
          <Progress view={selected} chains={chains} key={selected.identity} />
          <Trend parameter={current} slots={selected.slots} />
          <Trend parameter={current} slots={selected.slots} rhat />
        </div>
      ) : (
        <div className="sp-card empty-input live-empty">
          <ChartNoAxesCombined size={38} />
          <h2>Follow a run</h2>
          <p className="sp-muted">Open local or server logs and trees. Only completed records count.</p>
          <div className="sp-actions">
            <button className="sp-btn" data-weight="primary" onClick={() => void chooseFiles()}>
              Choose files
            </button>
            <button className="sp-btn" onClick={() => update({ modal: "paths", forcedKind: undefined })}>
              Enter paths
            </button>
          </div>
        </div>
      )}
      <Tasks views={views} selected={selected} now={now} cancel={cancel} add={() => show(true)} />
      {target && <ConfirmStop target={target} close={() => cancel(undefined)} />}
      {adding && <AddWatch close={() => show(false)} />}
      {save && items[save] && <SaveWatch item={items[save]} />}
    </section>
  )
}
