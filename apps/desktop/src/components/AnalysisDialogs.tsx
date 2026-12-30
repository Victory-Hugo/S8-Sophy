import { useCallback, useState, type ReactNode } from "react"
import { ArrowUp, ArrowDown, Clock3, Pencil, Plus, Trash2, X } from "lucide-react"
import {
  additions,
  activeGrid,
  addsCurve,
  analysisLabels,
  gridError,
  gridFields,
  historyTarget,
  modelFor,
  modelNames,
  skygridMethod,
  sourceOptions,
  temporalTitle,
  withGrid,
  type GridFields,
  type Reconstruction,
} from "@/lib/analysis"
import { bindRole, binding, historyFields, modelOptions, modelRoles } from "@/lib/history"
import {
  applyLayer,
  layerCommand,
  layerName,
  layersOf,
  layerTitles,
  sharedOptions,
  withLayers,
} from "@/lib/temporal"
import type { Options } from "@/lib/engine"
import { IconButton } from "./Common"
import { change, get, update, useApp, type Modal } from "@/lib/store"
import { fileName, setField, type Workspace } from "@/lib/workspace"
import { title } from "@/lib/options"
import { Button } from "./ui/button"
import { Input } from "./ui/input"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog"
import { ColumnPicker } from "./Models"
import { ConditionalDialog } from "./ConditionalDialog"
import { Entry } from "./Options"

const close = () => update({ modal: null })

function Frame({
  heading,
  description,
  children,
  submit,
  apply,
  problem,
  className,
}: {
  heading: string
  description: string
  children?: ReactNode
  submit: string
  apply: () => void
  problem?: string
  className?: string
}) {
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent className={className}>
        <DialogHeader>
          <DialogTitle>{heading}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        {children}
        <DialogFooter>
          {problem && (
            <span className="mr-auto hint self-center" role="status">
              {problem}
            </span>
          )}
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button disabled={!!problem} onClick={apply}>
            {submit}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function sourceCaption(w: Workspace, method = w.compat) {
  const logs = w.logs.filter((s) => s.enabled)
  const files = logs.length === 1 ? fileName(logs[0].path) : logs.length + " chains · separate curves"
  const profile = method === "tracer" ? "Tracer 1.7.2" : "Sophy"
  return [files, profile, sourceOptions(w).filter && "Filtered posterior"].filter(Boolean).join(" · ")
}

function GridEditor({
  grid,
  set,
  required = false,
  manual,
  setManual,
  knots = false,
}: {
  grid: GridFields
  set: (next: GridFields) => void
  required?: boolean
  manual?: boolean
  setManual?: (manual: boolean) => void
  knots?: boolean
}) {
  function entry(key: keyof GridFields, name: string, placeholder: string) {
    const disabled = manual === false && (key === "min" || key === "max")
    return (
      <label className="stack">
        {name}
        <Input
          aria-label={name}
          disabled={disabled}
          placeholder={placeholder}
          value={disabled ? "" : grid[key]}
          onChange={(e) => set({ ...grid, [key]: e.target.value })}
        />
      </label>
    )
  }
  return (
    <div className="time-grid-editor">
      {knots ? (
        <label className="stack">
          Time grid
          <Input aria-label="Time grid" readOnly value="SkyGrid knots from log" />
        </label>
      ) : (
        <label className="stack">
          Number of bins
          <Input
            aria-label="Number of bins"
            type="number"
            value={grid.bins}
            min={2}
            max={2000}
            onChange={(e) => set({ ...grid, bins: e.target.value })}
          />
        </label>
      )}
      <label className="stack">
        Time direction
        <select
          aria-label="Time direction"
          value={grid.direction}
          onChange={(e) => set({ ...grid, direction: e.target.value })}
        >
          <option value="">Automatic</option>
          <option value="backward">Time before present</option>
          <option value="calendar">Calendar time</option>
        </select>
      </label>
      {setManual && (
        <label className="row col-span-full">
          <input type="checkbox" checked={manual} onChange={(e) => setManual(e.target.checked)} />
          Use manual range for bins
        </label>
      )}
      {entry("min", "Minimum time", required || manual ? "Required" : "Automatic")}
      {entry("max", "Maximum time", required || manual ? "Required" : "Automatic")}
      {entry("youngest", "Age of youngest tip", "0")}
      <p className="hint self-end">
        Enter decimal time or YYYY-MM-DD. A positive youngest age selects calendar time in automatic mode.
      </p>
    </div>
  )
}

function TimeDialog({ edit }: { edit: boolean }) {
  const w = useApp((s) => s.w)
  const options = edit ? (w.options.demography ?? {}) : sourceOptions(w)
  const [name, setName] = useState(edit ? temporalTitle(w) : "Temporal Analysis")
  const [grid, setGrid] = useState(() => gridFields(options))
  function apply() {
    const next = withGrid({ ...options, model: "temporal" }, grid)
    const label = name.trim() || "Temporal Analysis"
    if (edit)
      change({
        options: { ...w.options, demography: next },
        toolLayout: { ...w.toolLayout, "Temporal.title": label },
      })
    else change(historyTarget(w, next, label))
    update({ modal: null, publication: false })
  }
  return (
    <Frame
      heading={edit ? "Edit Temporal Analysis" : analysisLabels.createTemporal}
      description={sourceCaption(w) + " · All curves share this time axis."}
      submit={edit ? "Update time axis" : "Create analysis"}
      apply={apply}
      problem={gridError(grid, true)}
    >
      <label className="stack">
        Title
        <Input aria-label="Title" maxLength={100} value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <GridEditor grid={grid} set={setGrid} required />
    </Frame>
  )
}

const labels: Record<string, string> = {
  n0: "Population size",
  rate: "Growth rate",
  doubling: "Doubling time",
  shape: "Logistic shape",
  proportion: "Ancestral proportion",
  ancestral: "Ancestral size",
  transition: "Transition time",
  transition2: "Second transition time",
  "ancestral-rate": "Ancestral growth rate",
  "logistic-rate": "Logistic growth rate",
  spike: "Spike factor",
  "spike-time": "Spike time",
  duration: "Growth epoch",
  n2: "Second population size",
  rate2: "Second growth rate",
  rate3: "Third growth rate",
  "density-column": "Time trace",
  "skyline-populations": "Population size",
  "skyride-populations": "Log population size",
  "skygrid-populations": "Log population size",
  groups: "Group size",
  cutoff: "Grid height",
  "root-height": "Root height",
}
const series = ["skyline-populations", "skyride-populations", "skygrid-populations", "groups"]

const heights = {
  lower: "Lower 95% HPD",
  median: "Median",
  mean: "Mean",
  upper: "Upper 95% HPD",
}

function ReconstructionDialog({
  command,
  editIndex,
  managed,
}: {
  command: Reconstruction
  editIndex?: number
  managed?: Options
}) {
  const w = useApp((s) => s.w)
  const catalog = useApp((s) => s.catalog)!
  const append = addsCurve(command)
  const skygrid = command === "skygrid"
  const [method, setMethod] = useState<"sophy" | "tracer">(() => skygridMethod(w))
  const knots = skygrid && method === "tracer"
  const demographic = command === "demographic" || command === "appendDemographic"
  const previous =
    managed ?? (append || w.screen === "Demography" ? w.options.demography : undefined) ?? sourceOptions(w)
  const current = append ? layersOf(previous) : []
  const layer = editIndex == null ? undefined : current[editIndex]
  const [draft, setDraft] = useState<Options>(() => {
    if (append) return { ...sharedOptions(previous), ...layer }
    // An unrelated curve's height or manual range isn't a SkyGrid preference.
    if (skygrid && previous.model && previous.model !== "skygrid") return sourceOptions(w)
    if (skygrid && previous.populations) {
      const { populations, ...rest } = previous
      return { "skygrid-populations": populations, ...rest }
    }
    return previous
  })
  const [model, setModel] = useState(() => layer?.model ?? modelFor(command, draft))
  const [fixed, setFixed] = useState(
    () => !!draft["max-height"] && !Object.prototype.hasOwnProperty.call(heights, draft["max-height"]),
  )
  const [grid, setGrid] = useState(() => gridFields(draft, skygrid))
  const [manual, setManual] = useState(() => !!draft["time-range"])
  const axis = activeGrid(knots ? { ...grid, bins: "100" } : grid, skygrid ? manual : undefined)
  // Hints describe the first header. Leave automatic values out of the
  // request so Rust can bind each chain independently, even across aliases.
  const [hints, setHints] = useState<Options>({})
  const receiveHints = useCallback((next: Options) => {
    setHints((previous) => ({ ...next, ...previous }))
  }, [])
  const [target, setTarget] = useState("")
  const [asPrefix, setAsPrefix] = useState(true)
  const roles = modelRoles([model], w.compat)
  const fields = historyFields([model])
  const params = [...roles, ...fields.filter((key) => key in labels), ...(!append ? ["root-height"] : [])]
  const active = params.includes(target) ? target : params[0]
  const paired = fields.includes("trees")
  const problem =
    (!append && gridError(axis, skygrid && manual)) ||
    (!append &&
      fixed &&
      !(Number.isFinite(Number(draft["max-height"])) && Number(draft["max-height"]) > 0) &&
      "Enter a positive fixed height.") ||
    (paired && !draft.trees?.trim() && "Choose a posterior tree file for each chain.") ||
    (model === "time-density" && !draft["density-column"]?.trim() && "Choose a time trace.") ||
    ""
  function edit(key: string, value: string) {
    // Do not repopulate a cleared binding after a delayed or repeated query.
    if (skygrid && params.includes(key)) setHints((prev) => ({ ...prev, [key]: "" }))
    setDraft((prev) => (roles.includes(key) ? bindRole(prev, key, value) : setField(prev, key, value)))
  }
  function boundValue(key: string) {
    return roles.includes(key) ? binding(draft, key) : draft[key]
  }
  function pick(value: string) {
    if (asPrefix && series.includes(active)) {
      // A numbered prefix asks Rust to resolve and validate the whole series.
      const prefix = value.replace(/[._]?\[?\d+\]?$/, "")
      edit(active, prefix || value)
    } else edit(active, value)
  }
  function apply() {
    const options = append
      ? applyLayer(previous, draft, model, editIndex)
      : modelOptions(withGrid(draft, axis), [model], false).options
    if (knots) delete options.bins
    if (skygrid && previous.model !== "skygrid") options["solid-interval"] = "true"
    change(historyTarget(w, options, undefined, skygrid ? method : undefined))
    update({ modal: null, publication: false, error: "" })
  }
  function option(key: string) {
    const spec = catalog.actions.demography.find((s) => s.name === key)
    return spec && <Entry key={key} spec={spec} value={draft[key] ?? ""} set={(value) => edit(key, value)} />
  }
  return (
    <Frame
      className="model-modal analysis-dialog"
      heading={layer ? "Edit " + layerName(layer.model) : analysisLabels[command]}
      description={
        sourceCaption(w, skygrid ? method : w.compat) +
        (append ? " · " + temporalTitle(w) : skygrid ? " · Only use logs from a SkyGrid model." : "")
      }
      submit={append ? (layer ? "Update curve" : "Add curve") : "Reconstruct"}
      apply={apply}
      problem={problem}
    >
      <div className="model-editor reconstruction-editor">
        <div className="model-fields" data-skygrid={skygrid}>
          {skygrid && (
            <label className="stack">
              Reconstruction method
              <select
                aria-label="Reconstruction method"
                value={method}
                onChange={(e) => setMethod(e.target.value === "tracer" ? "tracer" : "sophy")}
              >
                <option value="tracer">Tracer 1.7.2 · grid knots, log-scale summaries</option>
                <option value="sophy">Sophy · equal bins, population-scale summaries</option>
              </select>
            </label>
          )}
          {demographic && (
            <label className="stack">
              Demographic model
              <select
                aria-label="Demographic model"
                value={model}
                onChange={(e) => {
                  setModel(e.target.value)
                  setTarget("")
                }}
              >
                {Object.entries(modelNames).map(([key, label]) => (
                  <option key={key} value={key}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
          )}
          {paired && (
            <>
              {option("trees")}
              <p className="hint">
                Choose one posterior tree file for each enabled log, in chain order.{" "}
                {append && "All Skyline curves use the same paired trees."}
              </p>
            </>
          )}
          {fields.includes("change") && option("change")}
          <h3 className="section-title">Trace bindings</h3>
          {params.map((key) => (
            <label className="stack" key={key} data-active={key === active}>
              <span>
                {labels[key] || title(key)}
                {!boundValue(key) && hints[key] && (
                  <span
                    className="binding-origin"
                    title="Detected from the first log. Each chain is resolved independently."
                  >
                    Auto
                  </span>
                )}
              </span>
              <Input
                aria-label={"Bind " + key}
                placeholder={
                  key === "density-column"
                    ? "Choose a column"
                    : series.includes(key)
                      ? "Automatic · numbered prefix or column list"
                      : "Automatic"
                }
                value={boundValue(key) ?? hints[key] ?? ""}
                onFocus={() => setTarget(key)}
                onChange={(e) => edit(key, e.target.value)}
              />
            </label>
          ))}
          {params.some((k) => series.includes(k)) && (
            <label className="row">
              <input type="checkbox" checked={asPrefix} onChange={(e) => setAsPrefix(e.target.checked)} />
              Use all numbered columns when picking a series
            </label>
          )}
          {fields
            .filter(
              (k) =>
                !["change", "trees"].includes(k) &&
                !(k in labels) &&
                !(k === "absolute-dates" && w.compat === "tracer"),
            )
            .map(option)}
          {!append ? (
            <>
              <h3 className="section-title">Time axis</h3>
              <label className="stack">
                Maximum time from root height
                <select
                  aria-label="Maximum time from root height"
                  value={fixed ? "fixed" : (draft["max-height"] ?? (skygrid ? "upper" : ""))}
                  onChange={(e) => {
                    setFixed(e.target.value === "fixed")
                    edit("max-height", e.target.value === "fixed" ? "" : e.target.value)
                  }}
                >
                  {!skygrid && <option value="">Automatic</option>}
                  {Object.entries(heights).map(([key, label]) => (
                    <option key={key} value={key}>
                      {label}
                    </option>
                  ))}
                  <option value="fixed">Fixed height…</option>
                </select>
              </label>
              {fixed && (
                <label className="stack">
                  Fixed height
                  <Input
                    aria-label="Fixed height"
                    type="number"
                    value={draft["max-height"] ?? ""}
                    onChange={(e) => edit("max-height", e.target.value)}
                  />
                </label>
              )}
              <GridEditor
                grid={grid}
                set={setGrid}
                knots={knots}
                manual={skygrid ? manual : undefined}
                setManual={skygrid ? setManual : undefined}
              />
            </>
          ) : (
            <>
              <p className="hint">
                Shared grid · {draft["time-range"]} · {draft.bins} bins
              </p>
              {current.length > 0 && (
                <p className="hint">Current curves · {layerTitles(current).join(", ")}</p>
              )}
            </>
          )}
        </div>
        <ColumnPicker
          active={labels[active] ?? active}
          choose={pick}
          onSkygridHints={skygrid ? receiveHints : undefined}
        />
      </div>
    </Frame>
  )
}

function ManageCurves() {
  const w = useApp((s) => s.w)
  const options = w.options.demography!
  const [layers, setLayers] = useState(() => layersOf(options))
  const [index, setIndex] = useState<number>()
  const result = withLayers(options, layers)
  function move(i: number, by: number) {
    const next = layers.slice()
    next.splice(i + by, 0, ...next.splice(i, 1))
    setLayers(next)
  }
  function apply() {
    change(historyTarget(w, result))
    update({ modal: null, error: "", publication: false })
  }
  if (index != null)
    return (
      <ReconstructionDialog command={layerCommand(layers[index].model)} editIndex={index} managed={result} />
    )
  const titles = layerTitles(layers)
  return (
    <Frame
      className="wide-modal"
      heading="Manage curves"
      description={temporalTitle(w) + " · Edit a trace binding or change the order of the curves."}
      submit="Apply changes"
      apply={apply}
    >
      <div className="temporal-list">
        {layers.map((layer, i) => (
          <div className="row" key={titles[i]}>
            <div className="spacer">
              <strong>
                {titles[i]} · {layerName(layer.model)}
              </strong>
              <div className="hint">
                {Object.entries(layer)
                  .filter(([k]) => k !== "model")
                  .map(([k, v]) => (k === "map" ? v : title(k) + " = " + v))
                  .join(" · ") || "Automatic"}
              </div>
            </div>
            <IconButton label={"Edit curve " + (i + 1)} onClick={() => setIndex(i)}>
              <Pencil />
            </IconButton>
            <IconButton label={"Move curve " + (i + 1) + " up"} disabled={!i} onClick={() => move(i, -1)}>
              <ArrowUp />
            </IconButton>
            <IconButton
              label={"Move curve " + (i + 1) + " down"}
              disabled={i === layers.length - 1}
              onClick={() => move(i, 1)}
            >
              <ArrowDown />
            </IconButton>
            <IconButton
              label={"Remove curve " + (i + 1)}
              onClick={() => setLayers(layers.filter((_, j) => j !== i))}
            >
              <Trash2 />
            </IconButton>
          </div>
        ))}
        {!layers.length && <p>Applying removes all curves. You can add new curves to the same time axis.</p>}
      </div>
    </Frame>
  )
}

function closeSession() {
  const target = get().tools.Traces ? "Traces" : "Demography"
  change({ screen: target })
  const tools = { ...get().tools }
  delete tools.Temporal
  update({ tools, modal: null })
}

export function AnalysisDialogs({ modal }: { modal: Modal }) {
  if (modal === "manageTemporal") return <ManageCurves />
  if (modal === "closeTemporal")
    return (
      <Frame
        heading="Close Temporal Analysis"
        description="Remove this time grid and its curves from the workspace? The original files will remain unchanged."
        apply={closeSession}
        submit="Close analysis"
      />
    )
  if (modal === "editTemporal" || modal === "createTemporal")
    return <TimeDialog edit={modal === "editTemporal"} />
  if (modal === "conditional") return <ConditionalDialog close={close} />
  if (modal && Object.prototype.hasOwnProperty.call(analysisLabels, modal))
    return <ReconstructionDialog key={modal} command={modal as Reconstruction} />
  return null
}

export function TemporalActions() {
  return (
    <>
      <button className="sp-btn" onClick={() => update({ modal: "editTemporal" })}>
        <Clock3 className="sp-icon" />
        Time axis
      </button>
      <button
        className="sp-icon-btn"
        title="Close Temporal Analysis"
        aria-label="Close Temporal Analysis"
        onClick={() => update({ modal: "closeTemporal" })}
      >
        <X className="sp-icon" />
      </button>
    </>
  )
}
export function TemporalStart() {
  const w = useApp((s) => s.w)
  return (
    <section className="temporal-start">
      <Clock3 size={32} />
      <h2>Add a curve to this time axis</h2>
      <p>
        {w.options.demography?.["time-range"]} · {w.options.demography?.bins} bins
      </p>
      {additions.map((id) => (
        <button className="sp-btn" key={id} onClick={() => update({ modal: id })}>
          <Plus className="sp-icon" />
          {analysisLabels[id]}…
        </button>
      ))}
      <p>Use Analysis in the top bar to add more curves.</p>
    </section>
  )
}
