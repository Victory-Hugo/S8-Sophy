import { useRef, useState, type ReactNode } from "react"
import { Settings2, X } from "lucide-react"
import { quick } from "@/lib/options"
import { change, get, update, useApp } from "@/lib/store"
import { action, type Kind, type Workspace } from "@/lib/workspace"
import { Button } from "./ui/button"
import { Input } from "./ui/input"
import { Entry, PathField } from "./Options"
import { Burn, MethodSettings, Thinning } from "./Inspector"
import { numberingPatch, resamplePatch, toolOptions, treeChoices } from "./ToolModel"

function edit(name: string, value: string) {
  change({ options: toolOptions(get().w, { [name]: value }) })
}

function Row({ label, children, option }: { label: string; children: ReactNode; option?: string }) {
  return (
    <div className="tool-field" data-option={option}>
      <span>{label}</span>
      {children}
    </div>
  )
}

// A path pasted or typed by hand is committed once. Partial file names must
// not trigger repeated previews or expose previous results under a new name.
function ToolPath({
  label,
  value,
  set,
  suggested,
  disabled,
  option,
}: {
  label: string
  value: string
  set: (value: string) => void
  suggested?: string
  disabled?: boolean
  option?: string
}) {
  const [draft, setDraft] = useState<string>()
  const field = useRef<HTMLFieldSetElement>(null)
  const host = useApp((s) => s.host)
  return (
    <Row label={label} option={option}>
      <fieldset
        disabled={disabled}
        ref={field}
        onBlur={(event) => {
          if (event.target instanceof HTMLInputElement && draft !== undefined) {
            if (draft !== value) set(draft)
            setDraft(undefined)
          }
        }}
        onKeyDown={(event) => {
          if (!(event.target instanceof HTMLInputElement)) return
          if (event.key === "Enter") event.target.blur()
          if (event.key === "Escape") {
            event.stopPropagation()
            setDraft(undefined)
          }
        }}
      >
        <PathField
          label={label}
          value={draft ?? value}
          suggested={suggested}
          output={!!suggested}
          set={(path) => {
            if (!field.current || get().host !== host) return
            if (
              document.activeElement instanceof HTMLInputElement &&
              field.current.contains(document.activeElement)
            )
              setDraft(path)
            else set(path)
          }}
        />
      </fieldset>
    </Row>
  )
}

function Flag({ option, checked, children }: { option: string; checked: boolean; children: ReactNode }) {
  return (
    <label className="row" data-option={option}>
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => edit(option, e.target.checked ? "true" : "")}
      />
      {children}
    </label>
  )
}

function DefaultBurn() {
  const value = useApp((s) => s.w.burnin)
  return (
    <Row label="Burn-in">
      <Burn compact value={value} set={(burnin) => change({ burnin })} />
    </Row>
  )
}

export function CombinerSettings() {
  const w = useApp((s) => s.w)
  const o = w.options.combine ?? {}
  const renumber = o.renumber === "true" || !!o["renumber-step"] || o["fx-gui-renumber"] === "true"
  const strategy = o.resample ? "resample" : o["include-every"] ? "include-every" : ""
  const [empty, setEmpty] = useState(false)
  return (
    <div className="tool-fields">
      <Row label="File type" option="trees">
        <select
          aria-label="File type"
          value={w.combineKind}
          onChange={(e) => change({ combineKind: e.target.value as Kind })}
        >
          <option value="logs">Log Files</option>
          <option value="trees">Tree Files</option>
        </select>
      </Row>
      <DefaultBurn />
      <Flag option="decimal" checked={o.decimal === "true"}>
        Convert numbers from scientific to decimal notation
      </Flag>
      <label className="row" data-option="renumber">
        <input
          type="checkbox"
          checked={renumber}
          onChange={(e) => change(numberingPatch(w, e.target.checked))}
        />
        Renumber output states
        {o["renumber-step"] && <span className="sp-muted">Step {o["renumber-step"]}</span>}
        {o["fx-gui-renumber"] === "true" && <span className="sp-muted">BEAST 2 GUI</span>}
      </label>
      <Row label="Resample strategy">
        <div className="row tool-resample">
          <select
            aria-label="Resample strategy"
            value={strategy}
            onChange={(e) => change(resamplePatch(w, e.target.value))}
          >
            <option value="">No resampling</option>
            <option value="resample">Resample states at lower frequency</option>
            <option value="include-every">Include every Nth sample</option>
          </select>
          {strategy && (
            <Input
              data-option={strategy}
              type="text"
              inputMode="numeric"
              aria-label={
                strategy === "resample" ? "Resample interval in states" : "Include every Nth sample"
              }
              title={strategy === "resample" ? "State interval" : "Sample interval"}
              aria-invalid={!/^\d+$/.test(o[strategy]) || !/[1-9]/.test(o[strategy])}
              value={empty ? "" : o[strategy]}
              onBlur={() => setEmpty(false)}
              onChange={(e) => {
                setEmpty(!e.target.value)
                if (e.target.value) edit(strategy, e.target.value)
              }}
            />
          )}
        </div>
      </Row>
      {o.discover === "true" && (
        <p className="hint">
          Use directories containing {w.combineKind === "logs" ? "chain.log" : "chain.trees"} files. Exclude
          individual files before discovery.
        </p>
      )}
      {o["particle-dir"] && (
        <p className="hint">Enter the file name shared by particle0, particle1 and subsequent directories.</p>
      )}
    </div>
  )
}

export function TreeSettings() {
  const w = useApp((s) => s.w)
  const o = w.options[w.treeAction] ?? {}
  const { topology, height, targets, heights } = treeChoices(w)
  const target = topology === "target"
  const limit = o["limit-frequency"]
  return (
    <div className="tool-fields">
      <DefaultBurn />
      {w.treeAction === "annotate" ? (
        <>
          <Row label="Posterior probability limit" option="limit-frequency">
            <Input
              type="number"
              min="0"
              max="1"
              step="any"
              placeholder="0.0"
              aria-label="Posterior probability limit"
              title="Minimum posterior probability for trait summaries, from 0 to 1"
              aria-invalid={!!limit && !(Number(limit) >= 0 && Number(limit) <= 1)}
              value={limit ?? ""}
              onChange={(e) => edit("limit-frequency", e.target.value)}
            />
          </Row>
          <Row label="Target tree type" option="topology">
            <select
              aria-label="Target tree type"
              value={topology}
              onChange={(e) => {
                const next = e.target.value
                change({
                  options: toolOptions(
                    w,
                    next === "target" ? { topology: next } : { topology: next, target: "" },
                  ),
                })
              }}
            >
              {targets.map(([id, name]) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
              {!targets.some(([id]) => id === topology) && <option value={topology}>{topology}</option>}
            </select>
          </Row>
          <Row label="Node heights" option="heights">
            <select
              aria-label="Node heights"
              value={height}
              onChange={(e) => edit("heights", e.target.value)}
            >
              {heights.map(([id, name]) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
              {!heights.some(([id]) => id === height) && <option value={height}>{height}</option>}
            </select>
          </Row>
          <ToolPath
            label="Target tree file"
            option="target"
            disabled={!target}
            value={o.target ?? ""}
            set={(path) => edit("target", path)}
          />
          {target && !o.target && <p className="sp-warning">Choose a target tree to annotate.</p>}
        </>
      ) : (
        <ToolPath
          label="Reference tree"
          option="reference"
          value={o.reference ?? ""}
          set={(path) => edit("reference", path)}
        />
      )}
      <Flag option="low-memory" checked={o["low-memory"] === "true"}>
        Low memory
      </Flag>
    </div>
  )
}

export function AnalyzerSettings() {
  const w = useApp((s) => s.w)
  const o = w.options.analyse ?? {}
  const report = o.short === "true" ? "short" : o.oneline === "true" ? "oneline" : ""
  const wide = o.combined !== "true" && o.independent !== "true"
  return (
    <div className="tool-fields">
      <DefaultBurn />
      <Row label="Report">
        <select
          aria-label="Report"
          value={report}
          onChange={(e) =>
            change({
              options: toolOptions(w, {
                short: e.target.value === "short" ? "true" : "",
                oneline: e.target.value === "oneline" ? "true" : "",
              }),
            })
          }
        >
          <option value="">Full report</option>
          <option value="short" disabled={!wide || w.compat === "beast2"}>
            Short report (BEAST X)
          </option>
          <option value="oneline" disabled={!wide || w.compat === "beastx"}>
            One line per file (BEAST 2)
          </option>
        </select>
      </Row>
      {report === "short" && (
        <div className="tool-flags">
          <Flag option="std-err" checked={o["std-err"] === "true"}>
            Standard error
          </Flag>
          <Flag option="hpd" checked={o.hpd === "true"}>
            95% HPD
          </Flag>
          <Flag option="ess" checked={o.ess === "true"}>
            ESS
          </Flag>
        </div>
      )}
      <label className="row">
        <input
          type="checkbox"
          checked={w.useAll && !o.tag}
          onChange={(e) => change({ useAll: e.target.checked, options: toolOptions(w, { tag: "" }) })}
        />
        All parameters
      </label>
    </div>
  )
}

const mainFields = new Set([
  "trees",
  "topology",
  "heights",
  "target",
  "limit-frequency",
  "reference",
  "low-memory",
  "renumber",
  "resample",
  "include-every",
  "hpd-intervals",
])

export function Advanced() {
  const w = useApp((s) => s.w)
  const catalog = useApp((s) => s.catalog)
  const a = action(w)
  const o = w.options[a] ?? {}
  const resampling = a === "combine" && !!(o.resample || o["include-every"])
  const shortcuts = catalog ? quick(catalog, w).filter((s) => !mainFields.has(s.name)) : []
  return (
    <div className="sp-card properties floating tool-advanced">
      <div className="sp-row sp-between">
        <strong>Advanced</strong>
        <button
          className="sp-neutral-btn"
          aria-label="Close properties"
          onClick={() => update({ inspector: false })}
        >
          <X className="sp-icon" />
        </button>
      </div>
      <aside className="inspector" aria-label="Analysis properties" data-testid="inspector">
        <MethodSettings />
        <section className="section">
          <Thinning disabled={resampling} />
          {resampling && <p className="hint">Choose No resampling to enable thinning.</p>}
          {a === "combine" && w.combineKind === "logs" && (
            <label className="row">
              <input
                type="checkbox"
                checked={w.combineAll}
                onChange={(e) => {
                  change({ combineAll: e.target.checked })
                  if (!e.target.checked) update({ rail: true })
                }}
              />
              All columns
            </label>
          )}
          {a === "annotate" && (
            <>
              <label className="stack" data-option="hpd-intervals">
                Height HPD intervals
                <Input
                  list="tool-hpd"
                  value={o["hpd-intervals"] ?? ""}
                  placeholder="0.95"
                  onChange={(e) => edit("hpd-intervals", e.target.value)}
                />
                <datalist id="tool-hpd">
                  <option value="0.95" />
                  <option value="0.95,0.99" />
                  <option value="0.5,0.95,0.99" />
                </datalist>
              </label>
              <Flag option="kde" checked={o.kde === "true"}>
                Include heights density curve
              </Flag>
            </>
          )}
        </section>
        <section className="section shortcuts">
          <div className="section-title">
            Options
            <Button
              size="xs"
              variant="outline"
              disabled={!catalog}
              onClick={() => update({ modal: "options" })}
            >
              <Settings2 /> All options
            </Button>
          </div>
          {shortcuts.map((spec) => (
            <div key={spec.name}>
              <Entry spec={spec} value={o[spec.name] ?? ""} set={(value) => edit(spec.name, value)} />
              {spec.name === "fixed-topology" && (
                <p className="hint">Check every retained tree against a single topology.</p>
              )}
              {spec.name === "external" && <p className="hint">Use disk for exact MCC or MSCC selection.</p>}
            </div>
          ))}
        </section>
      </aside>
    </div>
  )
}

function suggested(w: Workspace) {
  if (w.screen === "Combine") return w.combineKind === "logs" ? "merged.log" : "merged.trees"
  if (w.screen === "Trees") return "annotated.tree"
  const o = w.options.analyse ?? {}
  return o.combined === "true" || o.fields ? "analysis.tsv" : "analysis.txt"
}

export function ToolOutput({ loaded }: { loaded: boolean }) {
  const w = useApp((s) => s.w)
  const blocked = useApp((s) => !s.catalog || !!s.manual || s.reading || !!s.error)
  const o = w.options[action(w)] ?? {}
  const review = action(w) === "treetrace" || o.services === "true"
  const missingTarget =
    action(w) === "annotate" && !review && treeChoices(w).topology === "target" && !o.target
  return (
    <div className="tool-output">
      {!review && (
        <ToolPath
          label="Output file"
          value={w.toolOutput ?? ""}
          suggested={suggested(w)}
          set={(toolOutput) => change({ toolOutput })}
        />
      )}
      <button
        className="sp-btn"
        data-weight="primary"
        aria-label={review ? "Export results" : "Run"}
        disabled={!loaded || blocked || missingTarget}
        title="Review output paths and format before writing"
        onClick={() => update({ modal: "export" })}
      >
        {review ? "Export results" : "Run"}
      </button>
    </div>
  )
}
