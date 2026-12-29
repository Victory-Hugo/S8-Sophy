import { Fragment, memo, useLayoutEffect, useRef, useState } from "react"
import { Check, Minus, Plus, RotateCcw, X } from "lucide-react"
import { chooseFiles } from "@/lib/hooks"
import type { Burnin } from "@/lib/engine"
import { change, get, retry, useApp } from "@/lib/store"
import { fileName, type Source } from "@/lib/workspace"
import { chainColor } from "./traceAxis"
import { burnText, pretty } from "./traceModel"
import { fileStates, tableFocus, usePanelScroll } from "./TraceLayout"
import type { ChainIndex } from "./traceIndex"
import { beginSelection, type Modifiers } from "./traceSelection"

function BurnEditor({ source, slot, close }: { source: Source; slot: number; close: () => void }) {
  const initial = source.burnin ?? get().w.burnin
  const [mode, setMode] = useState(initial ? Object.keys(initial)[0] : "")
  const [text, setText] = useState(String(initial ? Object.values(initial)[0] : 0))
  const valid =
    !mode ||
    (mode === "states"
      ? /^-?\d+$/.test(text)
      : /^\d+$/.test(text) && Number.isSafeInteger(+text) && (mode !== "percent" || +text <= 100))
  const input = useRef<HTMLInputElement>(null)
  useLayoutEffect(() => {
    input.current?.select()
  }, [mode])
  function save() {
    if (!valid) return
    const burnin: Burnin | undefined =
      mode === "states"
        ? { states: text }
        : mode === "samples"
          ? { samples: +text }
          : mode === "percent"
            ? { percent: +text }
            : undefined
    change({ logs: get().w.logs.map((item) => (item.path === source.path ? { ...item, burnin } : item)) })
    close()
  }
  return (
    <form
      className="tracer-file-editor"
      onSubmit={(e) => {
        e.preventDefault()
        save()
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault()
          e.stopPropagation()
          close()
        }
      }}
    >
      <span>Chain {slot}</span>
      <select
        className="sp-field"
        value={mode}
        aria-label={"Chain " + slot + " burn-in unit"}
        onChange={(e) => setMode(e.target.value)}
      >
        <option value="">Inherit global</option>
        <option value="states">State</option>
        <option value="percent">Percent</option>
        <option value="samples">Samples</option>
      </select>
      {mode && (
        <input
          ref={input}
          className="sp-field"
          type="text"
          inputMode="numeric"
          value={text}
          aria-invalid={!valid}
          aria-label={"Chain " + slot + " burn-in"}
          onChange={(e) => setText(e.target.value.trim())}
          title={
            mode === "percent"
              ? "Integer percentage from 0 to 100"
              : mode === "states"
                ? "First state to retain"
                : "Number of samples to remove"
          }
        />
      )}
      <button
        className="sp-neutral-btn"
        type="submit"
        disabled={!valid}
        aria-label="Apply burn-in"
        title="Apply (Enter)"
      >
        <Check className="sp-icon" />
      </button>
      <button
        className="sp-neutral-btn"
        type="button"
        aria-label="Cancel burn-in"
        title="Cancel (Esc)"
        onClick={close}
      >
        <X className="sp-icon" />
      </button>
    </form>
  )
}

interface FileInfo {
  state: string
  samples: number
}
export const TraceFiles = memo(function TraceFiles({ chains }: { chains?: ChainIndex[] }) {
  const logs = useApp((s) => s.w.logs)
  const combined = useApp((s) => s.w.tracerCombined !== false)
  const burnin = useApp((s) => s.w.burnin)
  const host = useApp((s) => s.host)
  const reload = useApp((s) => s.reload)
  const [editing, edit] = useState<string>()
  const { ref, onScroll } = usePanelScroll("files", !!logs.length)
  const anchor = useRef<string | undefined>(tableFocus.file)
  const active = logs.filter((s) => s.enabled)
  const pooled = combined && active.length > 1
  const states = useRef({ host, reload, byPath: fileStates })
  const known = states.current
  const byPath = new Map<string, FileInfo>()
  if (known.host === host) {
    for (const { path, enabled } of logs) {
      if (enabled && known.reload !== reload) continue
      const info = known.byPath.get(path)
      if (info) byPath.set(path, info)
    }
  }
  if (chains && chains.length === active.length) {
    for (const chain of chains) {
      const file = active[chain.chain - 1]
      if (file) byPath.set(file.path, { state: chain.raw_last_state, samples: chain.raw_count })
    }
  }
  useLayoutEffect(() => {
    states.current = { host, reload, byPath }
    fileStates.clear()
    for (const [path, info] of byPath) fileStates.set(path, info)
  })
  function activate(paths: string[], together: boolean) {
    if (!paths.length) return
    const enabled = new Set(paths)
    change({
      logs: logs.map((file) => ({ ...file, enabled: enabled.has(file.path) })),
      tracerCombined: together,
      tracerRange: undefined,
    })
  }
  function select(i: number, keys: Modifiers) {
    const paths = logs.map((s) => s.path)
    const selection = beginSelection(
      paths,
      i,
      anchor.current ?? active[0]?.path,
      new Set(active.map((s) => s.path)),
      keys,
    )
    anchor.current = tableFocus.file = paths[selection.start]
    activate(selection.commit(i), false)
  }
  function remove() {
    const rest = logs.map((file, i) => ({ ...file, slot: file.slot ?? i + 1 })).filter((s) => !s.enabled)
    if (rest.length) rest[0].enabled = true
    anchor.current = tableFocus.file = undefined
    edit(undefined)
    change({ logs: rest, tracerRange: undefined, ...(!rest.length ? { selected: [] } : {}) })
  }
  return (
    <section id="tracer-files" aria-label="Trace Files">
      <div className="sp-row sp-between">
        <h2>Trace Files</h2>
        <div className="sp-row">
          <button
            className="sp-neutral-btn"
            aria-label="Add trace files"
            title="Add trace files"
            onClick={() => void chooseFiles("logs")}
          >
            <Plus className="sp-icon" />
          </button>
          <button
            className="sp-neutral-btn"
            aria-label="Remove selected trace files"
            disabled={!active.length || pooled}
            title={pooled ? "Select individual files to remove" : "Remove selected files from the workspace"}
            onClick={remove}
          >
            <Minus className="sp-icon" />
          </button>
          <button
            className="ice-text-button"
            disabled={!active.length}
            title="Reload active trace files"
            onClick={retry}
          >
            <RotateCcw className="sp-icon" />
            Reload
          </button>
        </div>
      </div>
      <div className="tracer-file-scroll" ref={ref} onScroll={onScroll}>
        <table className="tracer-files-table">
          <thead>
            <tr>
              <th scope="col">Trace File</th>
              <th scope="col" title="Last MCMC state">
                States
              </th>
              <th scope="col" title="Click a value to edit its unit and threshold">
                Burn-in
              </th>
            </tr>
          </thead>
          <tbody>
            {!logs.length && (
              <tr>
                <td colSpan={3} className="sp-muted">
                  No files loaded
                </td>
              </tr>
            )}
            {logs.map((s, i) => {
              const slot = s.slot ?? i + 1
              const file = fileName(s.path)
              const info = byPath.get(s.path)
              const burn = burnText(s.burnin ?? burnin)
              return (
                <Fragment key={s.path}>
                  <tr
                    data-trace-file={slot}
                    data-included={s.enabled}
                    data-active={s.enabled && !pooled}
                    onClick={(e) => {
                      if (!(e.target as Element).closest("button")) select(i, e)
                    }}
                  >
                    <td>
                      <button
                        type="button"
                        aria-pressed={s.enabled && !pooled}
                        title={"Chain " + slot + " · " + file}
                        onClick={(e) => select(i, e)}
                        onKeyDown={(e) => {
                          if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
                            e.preventDefault()
                            activate(
                              logs.map((v) => v.path),
                              false,
                            )
                            return
                          }
                          const next = e.key === "ArrowUp" ? i - 1 : e.key === "ArrowDown" ? i + 1 : -1
                          if (next < 0 || next >= logs.length) return
                          e.preventDefault()
                          ref.current
                            ?.querySelectorAll<HTMLButtonElement>("tr[data-trace-file] td:first-child button")
                            [next]?.focus()
                          select(next, e)
                        }}
                      >
                        <span className="sp-dot" style={{ backgroundColor: chainColor(slot) }} />
                        <span className="sp-ellipsis">{file}</span>
                      </button>
                    </td>
                    <td
                      title={
                        info
                          ? info.state + " · " + pretty(info.samples) + " samples"
                          : "Select file to read its state"
                      }
                    >
                      {info?.state || "—"}
                    </td>
                    <td>
                      <button
                        className="sp-ellipsis"
                        aria-label={"Edit burn-in for chain " + slot}
                        title={burn + (s.burnin ? " · File override" : " · Global setting")}
                        aria-expanded={editing === s.path}
                        data-override={!!s.burnin}
                        onClick={() => edit(editing === s.path ? undefined : s.path)}
                      >
                        {burn}
                      </button>
                    </td>
                  </tr>
                  {editing === s.path && (
                    <tr>
                      <td colSpan={3}>
                        <BurnEditor source={s} slot={slot} close={() => edit(undefined)} />
                      </td>
                    </tr>
                  )}
                </Fragment>
              )
            })}
            {logs.length > 1 && (
              <tr data-active={pooled} className="tracer-combined">
                <td colSpan={3}>
                  <button
                    type="button"
                    aria-pressed={pooled}
                    title="Combine all trace files"
                    onClick={() =>
                      activate(
                        logs.map((v) => v.path),
                        true,
                      )
                    }
                  >
                    Combined <span>{pooled ? active.length : logs.length} chains</span>
                  </button>
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
})
