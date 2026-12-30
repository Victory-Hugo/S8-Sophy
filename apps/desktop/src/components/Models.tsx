import { useEffect, useState } from "react"
import { ArrowLeft } from "lucide-react"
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
import { Stepper } from "./Common"
import { Entry } from "./Options"
import { useColumns } from "@/lib/hooks"
import { ColumnStatus } from "./ColumnStatus"
import { change, update, useApp } from "@/lib/store"
import { setField, title } from "@/lib/options"
import {
  bindRole,
  binding,
  historyFields,
  historyModels,
  modelOptions,
  modelRoles,
  selectedModels,
} from "@/lib/history"
import type { Options } from "@/lib/engine"

export function ColumnPicker({
  active,
  choose,
  onSkygridHints,
}: {
  active: string
  choose: (name: string) => void
  onSkygridHints?: (hints: Options) => void
}) {
  const [search, setSearch] = useState("")
  const [offset, setOffset] = useState(0)
  const query = useColumns(search, offset, false)
  const { names, total, pageSize, status } = query
  useEffect(() => {
    if (query.skygrid) onSkygridHints?.(query.skygrid)
  }, [query.skygrid, onSkygridHints])
  useEffect(() => {
    if (status === "ready" && offset > 0 && offset >= total) setOffset(0)
  }, [status, offset, total])
  return (
    <div className="model-picker">
      <h3 className="section-title">Log columns · {total}</h3>
      <Input
        type="search"
        value={search}
        aria-label="Find model columns"
        onChange={(e) => {
          setOffset(0)
          setSearch(e.target.value)
        }}
        placeholder="Find a column"
      />
      <div className="row accent">
        <ArrowLeft size={14} /> Use for {active}
      </div>
      <div className="param-list">
        {names.map((name) => (
          <button className="param-name" key={name} title={name} onClick={() => choose(name)}>
            {name}
          </button>
        ))}
        <ColumnStatus query={query} />
        {!names.length && status === "ready" && <p className="hint">No matching columns</p>}
      </div>
      <Stepper
        page={Math.floor(offset / pageSize)}
        pages={Math.ceil(total / pageSize)}
        setPage={(n) => setOffset(pageSize * n)}
      />
    </div>
  )
}

const direct = [
  "root-height",
  "density-column",
  "cutoff",
  "skyline-populations",
  "groups",
  "skyride-populations",
  "skygrid-populations",
]

export function ModelDialog() {
  const { w, catalog } = useApp()
  const [draft, setDraft] = useState<Options>(w.options.demography ?? {})
  const [names, setNames] = useState(() => selectedModels(draft))
  const [temporal, setTemporal] = useState(draft.model === "temporal")
  const [target, setTarget] = useState("")
  const fields = historyFields(names)
  const roles = modelRoles(names, w.compat)
  const params = [...roles, "root-height", ...fields.filter((key) => direct.includes(key))]
  const active = params.includes(target) ? target : params[0]
  const { options, removed } = modelOptions(draft, names, temporal)
  const close = () => update({ modal: null })
  function toggle(name: string) {
    setNames(names.includes(name) ? names.filter((item) => item !== name) : [...names, name])
  }
  function edit(key: string, value: string) {
    setDraft((prev) => (direct.includes(key) ? setField(prev, key, value) : bindRole(prev, key, value)))
  }
  function apply() {
    if (options.model === "skygrid" && draft.model !== "skygrid") options["solid-interval"] = "true"
    change({ options: { ...w.options, demography: options } })
    close()
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
    >
      <DialogContent className="model-modal">
        <DialogHeader>
          <DialogTitle>Demographic models</DialogTitle>
          <DialogDescription>
            Select curves in display order. Choose a binding, then click a column from the first active log.
          </DialogDescription>
        </DialogHeader>
        <div className="model-editor">
          <div className="model-names">
            <div className="row">
              <h3 className="section-title">Models · {names.length}</h3>
              <div className="spacer" />
              <button className="link" onClick={() => setNames([])}>
                Clear
              </button>
            </div>
            {historyModels.map((name) => (
              <label className="row" key={name}>
                <input
                  type="checkbox"
                  aria-label={name}
                  checked={names.includes(name)}
                  onChange={() => toggle(name)}
                />
                <span>{name}</span>
                {names.includes(name) && <span className="accent">{names.indexOf(name) + 1}</span>}
              </label>
            ))}
          </div>
          <div className="model-fields">
            <h3 className="section-title">Bindings</h3>
            <p className="hint">
              Leave optional fields blank for automatic matching. Roles accept column names, exp(C), log(C),
              neg(C) and const:N.
            </p>
            {params.map((key) => (
              <label className="stack" data-active={active === key} key={key}>
                {direct.includes(key) ? title(key) : key}
                <Input
                  aria-label={"Bind " + key}
                  placeholder={key === "density-column" ? "Required" : "Automatic"}
                  value={direct.includes(key) ? (draft[key] ?? "") : binding(draft, key)}
                  onFocus={() => setTarget(key)}
                  onChange={(e) => edit(key, e.target.value)}
                />
              </label>
            ))}
            {fields
              .filter((key) => !direct.includes(key))
              .map((key) => {
                const spec = catalog!.actions.demography.find((s) => s.name === key)
                return (
                  spec && (
                    <Entry
                      spec={spec}
                      key={key}
                      value={draft[key] ?? ""}
                      set={(value) => setDraft((prev) => setField(prev, key, value))}
                    />
                  )
                )
              })}
            {fields.includes("trees") && (
              <p className="hint">Supply one posterior tree file per enabled log, in chain order.</p>
            )}
          </div>
          <ColumnPicker active={active} choose={(name) => edit(active, name)} />
        </div>
        {removed.length > 0 && (
          <div className="warning">Applying removes incompatible options ({removed.join(", ")}).</div>
        )}
        <DialogFooter>
          <label className="row mr-auto">
            <input
              type="checkbox"
              checked={temporal}
              disabled={w.screen === "Temporal"}
              onChange={(e) => setTemporal(e.target.checked)}
            />
            Temporal overlay on a shared time grid
          </label>
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button disabled={!names.length} onClick={apply}>
            Apply models
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
