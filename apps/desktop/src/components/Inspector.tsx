import { useState } from "react"
import { ArrowDown, ArrowUp, FolderOpen, ListPlus, Plus, SlidersHorizontal, Trash2 } from "lucide-react"
import { open } from "@tauri-apps/plugin-dialog"
import { t } from "@/lib/i18n"
import { Shortcuts } from "./Options"
import { Input } from "./ui/input"
import { Field, IconButton } from "./Common"
import { addFiles, change, editSource, failure, get, setOption, update, useApp } from "@/lib/store"
import { action, amendOption, fileName, kind, names, type Kind } from "@/lib/workspace"
import { chooseFiles } from "@/lib/hooks"
import type { Burnin, Compat, InputFormat } from "@/lib/engine"

function Burn({
  value,
  set,
  chain,
}: {
  value: Burnin | null
  set: (burn: Burnin | null) => void
  chain?: boolean
}) {
  const [stateText, setStateText] = useState<string>()
  const [unit, n] = value ? Object.entries(value)[0] : ["", 0]
  const update = (key: string, val: number | string) => {
    if (key === "states") {
      if (/^-?\d+$/.test(String(val))) set({ states: String(val) })
      return
    }
    val = Number(val)
    if (!Number.isSafeInteger(val) || val < 0 || (key === "percent" && val > 100)) return
    set(key ? ({ [key]: val } as Burnin) : null)
  }
  return (
    <div className="burn">
      <div className="row">
        <select
          aria-label="Burn-in unit"
          value={unit}
          onChange={(e) => {
            setStateText(undefined)
            update(e.target.value, e.target.value === "percent" ? 10 : 0)
          }}
        >
          <option value="">{chain ? "Inherit global" : "Engine default"}</option>
          <option value="percent">Percent</option>
          <option value="samples">Samples</option>
          <option value="states">State</option>
        </select>
        {unit && (
          <Input
            type={unit === "states" ? "text" : "number"}
            className="number"
            aria-label={chain ? "Chain burn-in" : "Burn-in"}
            data-testid={chain ? "chain-burn-in" : "burn-in"}
            value={unit === "states" ? (stateText ?? n) : n}
            min={unit === "states" ? undefined : 0}
            max={unit === "percent" ? 100 : undefined}
            onBlur={() => setStateText(undefined)}
            onChange={(e) => {
              if (unit === "states" && /^-?\d*$/.test(e.target.value)) setStateText(e.target.value)
              update(unit, e.target.value)
            }}
          />
        )}
      </div>
      {unit === "percent" && (
        <div className="range">
          <input
            type="range"
            aria-label="Burn-in percent"
            min="0"
            max="100"
            step="1"
            value={n}
            onChange={(e) => update(unit, +e.target.value)}
          />
          <span>{n}%</span>
        </div>
      )}
    </div>
  )
}

export function Sources({ group }: { group: Kind }) {
  const w = useApp((s) => s.w)
  const host = useApp((s) => s.host)
  const items = w[group]
  const a = action(w)
  const folder =
    a === "combine" ? "discover" : ["trace", "analyse", "demography"].includes(a) ? "recursive" : ""
  async function directory() {
    try {
      const path = await open({ directory: true, multiple: false, title: "Choose a log or chain directory" })
      if (!path || get().host || get().modal) return
      change({ options: amendOption(w, a, folder, "true") })
      addFiles([path], group)
    } catch (err) {
      failure(err)
    }
  }
  function move(i: number, delta: number) {
    const next = [...items]
    const j = i + delta
    const old = next[i]
    next[i] = next[j]
    next[j] = old
    change({ [group]: next })
  }
  const [edit, setEdit] = useState("")
  return (
    <section className="section">
      <div className="section-title">
        {t(group === "logs" ? "chains" : "treeFiles")}
        <div className="spacer" />
        {folder && !host && (
          <IconButton label="Add directory" size="icon-xs" onClick={directory}>
            <FolderOpen />
          </IconButton>
        )}
        <IconButton
          label="Enter file paths"
          size="icon-xs"
          onClick={() => update({ modal: "paths", forcedKind: group })}
        >
          <ListPlus />
        </IconButton>
        <IconButton
          label={group === "logs" ? "Add log chains" : "Add tree files"}
          size="icon-xs"
          onClick={() => chooseFiles(group)}
        >
          <Plus />
        </IconButton>
      </div>
      <div className="sources">
        {items.map((s, i) => (
          <div key={s.path}>
            <div className="source">
              <label className="row" title={s.path}>
                <input
                  type="checkbox"
                  checked={s.enabled}
                  onChange={(e) => editSource(group, i, { enabled: e.target.checked })}
                />
                <span className="truncate">{fileName(s.path)}</span>
              </label>
              <IconButton
                label={s.burnin ? "Edit chain override" : "Override chain burn-in"}
                className={s.burnin && "accent"}
                size="icon-xs"
                onClick={() => setEdit(edit === s.path ? "" : s.path)}
              >
                <SlidersHorizontal />
              </IconButton>
              <IconButton
                label={"Remove " + fileName(s.path)}
                size="icon-xs"
                onClick={() => editSource(group, i)}
              >
                <Trash2 />
              </IconButton>
            </div>
            {edit === s.path && (
              <div className="override">
                <div className="row">
                  <span>Chain override</span>
                  <div className="spacer" />
                  <IconButton size="icon-xs" label="Move earlier" disabled={!i} onClick={() => move(i, -1)}>
                    <ArrowUp />
                  </IconButton>
                  <IconButton
                    size="icon-xs"
                    label="Move later"
                    disabled={i === items.length - 1}
                    onClick={() => move(i, 1)}
                  >
                    <ArrowDown />
                  </IconButton>
                </div>
                <Burn
                  value={s.burnin ?? null}
                  chain
                  set={(b) => editSource(group, i, { burnin: b ?? undefined })}
                />
                {group === "logs" && w.options[a]?.trees && (
                  <p className="hint">Keep paired tree paths in the same order.</p>
                )}
              </div>
            )}
          </div>
        ))}
        {!items.length && <p className="hint">No files loaded</p>}
        {a === "combine" && w.options.combine?.discover === "true" && (
          <p className="hint">
            Use directories containing {group === "logs" ? "chain.log" : "chain.trees"} files. Disable
            individual files before discovery.
          </p>
        )}
        {a === "combine" && w.options.combine?.["particle-dir"] && (
          <p className="hint">
            Enter only a file name shared by particle0, particle1 and subsequent particle directories.
          </p>
        )}
      </div>
    </section>
  )
}
export function Inspector() {
  const w = useApp((s) => s.w)
  const a = action(w)
  const options = w.options[a] ?? {}
  return (
    <aside className="inspector" aria-label="Analysis properties" data-testid="inspector">
      {(a === "monitor" || a === "combine") && (
        <div className="section">
          <Field label="Source type">
            <select
              value={kind(w)}
              onChange={(e) => change({ [a === "combine" ? "combineKind" : "monitorKind"]: e.target.value })}
            >
              <option value="logs">Logs</option>
              <option value="trees">Trees</option>
            </select>
          </Field>
        </div>
      )}
      <Sources group={kind(w)} />
      <section className="section">
        <div className="section-title">{t("burn")}</div>
        <Burn value={w.burnin} set={(burnin) => change({ burnin })} />
        <Field label={t("thin")}>
          <Input
            type="number"
            aria-label={t("thin")}
            min="1"
            value={w.thin}
            onChange={(e) =>
              Number.isSafeInteger(+e.target.value) && change({ thin: Math.max(1, +e.target.value) })
            }
          />
        </Field>
      </section>
      <section className="section">
        <div className="section-title">Analysis</div>
        <Field label={t("method")}>
          <select
            aria-label="Compatibility"
            value={w.compat}
            onChange={(e) => change({ compat: e.target.value as Compat })}
          >
            {Object.entries(names).map(([value, label]) => (
              <option
                value={value}
                key={value}
                disabled={
                  a === "demography"
                    ? !["sophy", "tracer"].includes(value)
                    : ["annotate", "treetrace", "combine"].includes(a) && value === "tracer"
                }
              >
                {label}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Input">
          <select
            aria-label="Input format"
            value={w.format}
            onChange={(e) => change({ format: e.target.value as InputFormat })}
          >
            <option value="auto">Auto-detect</option>
            <option value="delphy">Delphy</option>
            <option value="beastx">BEAST X</option>
            <option value="beast2">BEAST 2</option>
          </select>
        </Field>
        {["trace", "analyse"].includes(a) && (
          <>
            <label className="row">
              <input
                type="checkbox"
                checked={options["common-prefix"] === "true"}
                onChange={(e) => setOption("common-prefix", e.target.checked ? "true" : "")}
              />
              Use equal chain prefixes
            </label>
            <label className="stack">
              Posterior filter
              <Input
                value={options.filter ?? ""}
                placeholder="column=min..max"
                onChange={(e) => setOption("filter", e.target.value)}
              />
            </label>
          </>
        )}
      </section>
      <Shortcuts />
    </aside>
  )
}
