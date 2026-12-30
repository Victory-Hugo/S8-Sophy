import { useState, type ReactNode } from "react"
import { Clock3, Plus } from "lucide-react"
import {
  additions,
  addsCurve,
  analysisLabels,
  emptyTemporal,
  gridError,
  gridFields,
  historyTarget,
  modelFor,
  modelNames,
  reconstructionOptions,
  sourceOptions,
  temporalTitle,
  withGrid,
  type GridFields,
  type Reconstruction,
} from "@/lib/analysis"
import { bindRole, binding, historyFields, modelRoles, selectedModels } from "@/lib/history"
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

function sourceCaption(w: Workspace) {
  const logs = w.logs.filter((s) => s.enabled)
  const files = logs.length === 1 ? fileName(logs[0].path) : logs.length + " chains · separate curves"
  const profile = w.compat === "tracer" ? "Tracer 1.7.2" : "Sophy"
  return [files, profile, sourceOptions(w).filter && "Filtered posterior"].filter(Boolean).join(" · ")
}

function GridEditor({
  grid,
  set,
  required = false,
}: {
  grid: GridFields
  set: (next: GridFields) => void
  required?: boolean
}) {
  function entry(key: keyof GridFields, name: string, placeholder: string) {
    return (
      <label className="stack">
        {name}
        <Input
          aria-label={name}
          placeholder={placeholder}
          value={grid[key]}
          onChange={(e) => set({ ...grid, [key]: e.target.value })}
        />
      </label>
    )
  }
  return (
    <div className="time-grid-editor">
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
      {entry("min", "Minimum time", required ? "Required" : "Automatic")}
      {entry("max", "Maximum time", required ? "Required" : "Automatic")}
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

function ReconstructionDialog({ command }: { command: Reconstruction }) {
  const w = useApp((s) => s.w)
  const catalog = useApp((s) => s.catalog)!
  const append = addsCurve(command)
  const demographic = command === "demographic" || command === "appendDemographic"
  const previous = append || w.screen === "Demography" ? w.options.demography : undefined
  const [draft, setDraft] = useState(() => previous ?? sourceOptions(w))
  const [model, setModel] = useState(() => modelFor(command, draft))
  const [grid, setGrid] = useState(() => gridFields(draft))
  const [target, setTarget] = useState("")
  const [asPrefix, setAsPrefix] = useState(true)
  const roles = modelRoles([model], w.compat)
  const fields = historyFields([model])
  const params = [...roles, ...fields.filter((key) => key in labels), ...(!append ? ["root-height"] : [])]
  const active = params.includes(target) ? target : params[0]
  const current = append ? selectedModels(draft) : []
  const editing = current.includes(model)
  const paired = fields.includes("trees")
  const problem =
    (!append && gridError(grid, false)) ||
    (paired && !draft.trees?.trim() && "Choose a posterior tree file for each chain.") ||
    (model === "time-density" && !draft["density-column"]?.trim() && "Choose a time trace.") ||
    ""
  function edit(key: string, value: string) {
    setDraft((prev) => (roles.includes(key) ? bindRole(prev, key, value) : setField(prev, key, value)))
  }
  function pick(value: string) {
    if (asPrefix && series.includes(active)) {
      // A numbered prefix asks Rust to resolve and validate the whole series.
      const prefix = value.replace(/[._]?\[?\d+\]?$/, "")
      edit(active, prefix || value)
    } else edit(active, value)
  }
  function apply() {
    const options = reconstructionOptions(append ? draft : withGrid(draft, grid), model, append)
    change(historyTarget(w, options))
    update({ modal: null, publication: false, error: "" })
  }
  function option(key: string) {
    const spec = catalog.actions.demography.find((s) => s.name === key)
    return spec && <Entry key={key} spec={spec} value={draft[key] ?? ""} set={(value) => edit(key, value)} />
  }
  return (
    <Frame
      className="model-modal analysis-dialog"
      heading={analysisLabels[command]}
      description={sourceCaption(w) + (append ? " · " + temporalTitle(w) : "")}
      submit={append ? (editing ? "Update curve" : "Add curve") : "Reconstruct"}
      apply={apply}
      problem={problem}
    >
      <div className="model-editor reconstruction-editor">
        <div className="model-fields">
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
              <p className="hint">Choose one posterior tree file for each enabled log, in chain order.</p>
            </>
          )}
          {fields.includes("change") && option("change")}
          <h3 className="section-title">Trace bindings</h3>
          {params.map((key) => (
            <label className="stack" key={key} data-active={key === active}>
              {labels[key] || title(key)}
              <Input
                aria-label={"Bind " + key}
                placeholder={
                  key === "density-column"
                    ? "Choose a column"
                    : series.includes(key)
                      ? "Automatic · numbered prefix or column list"
                      : "Automatic"
                }
                value={roles.includes(key) ? binding(draft, key) : (draft[key] ?? "")}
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
              {option("max-height")}
              <GridEditor grid={grid} set={setGrid} />
            </>
          ) : (
            <>
              <p className="hint">
                Shared grid · {draft["time-range"]} · {draft.bins} bins
              </p>
              {current.length > 0 && (
                <p className="hint">
                  Current curves · {current.join(", ")}.{" "}
                  {editing
                    ? "This model is already present. Applying updates its bindings."
                    : "Bindings with the same role are shared across models."}
                </p>
              )}
            </>
          )}
        </div>
        <ColumnPicker active={labels[active] ?? active} choose={pick} />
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
  const w = useApp((s) => s.w)
  return (
    <>
      <button className="sp-btn" onClick={() => update({ modal: "editTemporal" })}>
        <Clock3 className="sp-icon" />
        Time axis
      </button>
      {!emptyTemporal(w) && (
        <button className="sp-btn" onClick={() => update({ modal: "models" })}>
          Manage curves
        </button>
      )}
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
