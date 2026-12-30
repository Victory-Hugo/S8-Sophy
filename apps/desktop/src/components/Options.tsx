import { useId, useState } from "react"
import { open, save } from "@tauri-apps/plugin-dialog"
import { FolderOpen, Settings2, X } from "lucide-react"
import { Input } from "./ui/input"
import { Button } from "./ui/button"
import { Switch } from "./ui/switch"
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogTitle,
  DialogHeader,
  DialogDescription,
} from "./ui/dialog"
import { IconButton } from "./Common"
import { change, update, useApp } from "@/lib/store"
import { action } from "@/lib/workspace"
import { choices, inputSpecs, quick, roles, setField, title } from "@/lib/options"
import type { Options, Spec } from "@/lib/engine"
import { isTemporalControl } from "@/lib/temporal"

interface Control {
  label: string
  value: string
  set: (s: string) => void
}
type PathProps = Control & {
  output?: boolean
  multiple?: boolean
  directory?: boolean
  suggested?: string
  local?: boolean
}
export function PathField({ label, value, set, output, multiple, directory, suggested, local }: PathProps) {
  const remote = useApp((s) => !!s.host) && !local
  const [error, setError] = useState("")
  async function browse() {
    try {
      setError("")
      const path = output
        ? await save({ defaultPath: value || suggested, title: label })
        : await open({ multiple, directory, title: label })
      if (path) set(Array.isArray(path) ? path.join(",") : path)
    } catch (e) {
      setError(String(e))
    }
  }
  return (
    <div className="path">
      <div className="row">
        <Input
          aria-label={label}
          value={value}
          onChange={(e) => set(e.target.value)}
          title={value}
          placeholder={
            remote
              ? "Server path"
              : output
                ? suggested || "New output path"
                : multiple
                  ? "File paths, in chain order"
                  : directory
                    ? "Directory"
                    : "File path"
          }
        />
        {!remote && (
          <IconButton label={"Browse · " + label} onClick={browse}>
            <FolderOpen />
          </IconButton>
        )}
      </div>
      {error && <div className="invalid">{error}</div>}
    </div>
  )
}

export function Entry({
  spec,
  value,
  set,
  detail,
}: { spec: Spec; detail?: boolean } & Omit<Control, "label">) {
  const name = spec.name
  const id = useId()
  const opts = choices[name]
  const label = title(name)
  const trees = name === "trees" && !!spec.value
  const path = trees || ["TREE", "XML", "FILE", "DIR"].includes(spec.value)
  const custom = ["model", "max-height"].includes(name)
  const w = useApp((s) => s.w)
  const files = w.trees.filter((s) => s.enabled)
  const field = !spec.value ? (
    <Switch aria-label={label} checked={value === "true"} onCheckedChange={(v) => set(v ? "true" : "")} />
  ) : path ? (
    <PathField label={label} value={value} set={set} multiple={trees} directory={spec.value === "DIR"} />
  ) : opts && !custom ? (
    <select aria-label={label} value={value} onChange={(e) => set(e.target.value)}>
      <option value="">Default</option>
      {opts.map((key) => (
        <option key={key} value={key}>
          {key}
        </option>
      ))}
      {value && !opts.includes(value) && <option value={value}>{value}</option>}
    </select>
  ) : (
    <>
      <Input
        aria-label={label}
        list={opts ? id : undefined}
        placeholder={spec.value}
        value={value}
        onChange={(e) => set(e.target.value)}
      />
      {opts && (
        <datalist id={id}>
          {opts.map((d) => (
            <option key={d} value={d} />
          ))}
        </datalist>
      )}
    </>
  )
  return (
    <div className={"entry" + (!spec.value ? " flag" : "")} data-option={name} title={spec.help}>
      <div className="entry-label">{detail ? "--" + name : label}</div>
      <div className="entry-control">{field}</div>
      {trees && files.length > 0 && (
        <button
          className="link"
          onClick={() =>
            set(
              w.screen === "Monitor"
                ? JSON.stringify(files.map((s) => s.path))
                : files.map((s) => s.path).join(","),
            )
          }
        >
          Use {files.length} included project tree {files.length === 1 ? "file" : "files"}
        </button>
      )}
      {detail && <p className="hint">{spec.help}</p>}
    </div>
  )
}
export function Shortcuts() {
  const w = useApp((s) => s.w)
  const catalog = useApp((s) => s.catalog)
  if (!catalog) return null
  const a = action(w)
  const current = w.options[a] ?? {}
  const model = current.model || "constant"
  const args = Object.prototype.hasOwnProperty.call(roles, model) ? roles[model as keyof typeof roles] : ""
  return (
    <section className="section shortcuts">
      <div className="section-title">
        {title(a)}
        <Button size="xs" variant="outline" onClick={() => update({ modal: "options" })}>
          <Settings2 />
          All options
        </Button>
      </div>
      {w.screen === "Estimates" && (
        <label className="row">
          <input type="checkbox" checked={w.useAll} onChange={(e) => change({ useAll: e.target.checked })} />
          All parameters
        </label>
      )}
      {w.screen === "Combine" && w.combineKind === "logs" && (
        <label className="row">
          <input
            type="checkbox"
            checked={w.combineAll}
            onChange={(e) => change({ combineAll: e.target.checked })}
          />
          All columns
        </label>
      )}
      {quick(catalog, w).map((s) => (
        <div key={s.name}>
          <Entry
            spec={s}
            value={current[s.name] ?? ""}
            set={(v) => change({ options: { ...w.options, [a]: setField(current, s.name, v) } })}
          />
          {s.name === "map" && args && (
            <p className="hint">Bind {args.split(" ").join(", ")} with role=column.</p>
          )}
        </div>
      ))}
    </section>
  )
}
export function DialogError({ message }: { message: string }) {
  return message ? (
    <p role="alert" className="invalid">
      {message}
    </p>
  ) : null
}
export function OptionDialog() {
  const catalog = useApp((s) => s.catalog)!
  const w = useApp((s) => s.w)
  const a = action(w)
  const [draft, setDraft] = useState<Options>(w.options[a] ?? {})
  const [query, setQuery] = useState("")
  const [active, setActive] = useState(false)
  const temporal = w.screen === "Temporal"
  const specs = inputSpecs(catalog, a).filter((s) => !temporal || !isTemporalControl(s.name))
  const search = query.trim().toLowerCase().replace(/^--/, "")
  const matches = specs.filter(
    (s) => (!active || draft[s.name]) && (s.name + " " + s.help).toLowerCase().includes(search),
  )
  const close = () => update({ modal: null })
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v) close()
      }}
    >
      <DialogContent className="wide-modal">
        <DialogHeader>
          <DialogTitle>{title(a)} options</DialogTitle>
          <DialogDescription>
            {temporal
              ? "Use Time axis and Manage curves for the grid and individual trace bindings."
              : "Defaults and limits come from the active Rust engine. Use Export to choose output paths."}
          </DialogDescription>
        </DialogHeader>
        <div className="row">
          <Input
            type="search"
            placeholder="Find by option name or description"
            aria-label="Filter options"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <Button size="sm" variant="outline" aria-pressed={active} onClick={() => setActive(!active)}>
            Active ({specs.filter((s) => draft[s.name]).length})
          </Button>
        </div>
        <div className="options-list">
          {matches.map((s) => (
            <div className="option-row" key={s.name}>
              <Entry
                spec={s}
                value={draft[s.name] ?? ""}
                detail
                set={(v) => setDraft((d) => setField(d, s.name, v))}
              />
              <IconButton
                label={"Reset " + s.name}
                size="icon-xs"
                disabled={!draft[s.name]}
                onClick={() => setDraft((d) => setField(d, s.name, ""))}
              >
                <X />
              </IconButton>
            </div>
          ))}
          {!matches.length && <div className="center hint">No matching options</div>}
        </div>
        <DialogFooter>
          <Button
            variant="ghost"
            className="mr-auto"
            onClick={() =>
              setDraft(
                temporal
                  ? Object.fromEntries(Object.entries(draft).filter(([key]) => isTemporalControl(key)))
                  : {},
              )
            }
          >
            Reset all
          </Button>
          <Button variant="outline" onClick={close}>
            Cancel
          </Button>
          <Button
            onClick={() => {
              change({ options: { ...w.options, [a]: draft } })
              close()
            }}
          >
            Apply options
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
