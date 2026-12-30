import type { Options, Spec, Task } from "./engine"
import { setField, type Workspace } from "./workspace"

const extensions: Options = {
  pdf: "pdf",
  svg: "svg",
  "tree-summary": "json",
  "tree-output": "tree",
  "snapshot-config": "json",
}

export function initialFormat(task: Task, toolOutput?: string): Task["format"] {
  if (task.action === "combine") return "native"
  if (!toolOutput) return "json"
  if (task.action === "analyse" && (task.options.combined === "true" || task.options.fields)) return "tsv"
  return "native"
}

// Paths belong to the engine host. Preserve its prefix verbatim, including
// UNC shares, drive letters, relative components and mixed separators.
function destination(task: Task) {
  const source = task.inputs[0]
  if (!source || source === "-") return { prefix: "", hint: "Choose a destination for each file." }
  const { action, options } = task
  const particles = action === "combine" && options["particle-dir"]
  const discover = action === "combine" && options.discover === "true"
  // Recursive log inputs can contain both directories and individual files.
  const recursive = options.recursive === "true"
  const directory =
    discover || /[\\/]$/.test(source) || (recursive && !/\.(log|txt|p|tsv|csv)(\.gz)?$/i.test(source))
  const folder = particles || (directory ? source : "")
  const end = Math.max(source.lastIndexOf("/"), source.lastIndexOf("\\")) + 1
  const separator = /[\\/]$/.test(folder) ? "" : folder.includes("\\") ? "\\" : "/"
  const parent = folder ? folder + separator : source.slice(0, end)
  const name = directory ? "" : source.slice(end).replace(/\.gz$/i, "")
  const dot = name.lastIndexOf(".")
  const stem = dot > 0 ? name.slice(0, dot) : name
  // Reserve room for the model and output suffixes in a 255-byte file name.
  // encodeInto stops at a complete character, including for non-BMP names.
  const { read } = new TextEncoder().encodeInto(stem, new Uint8Array(160))
  const hint = particles
    ? "Suggested paths use the particle directory."
    : recursive
      ? "Check the suggested folder for recursive inputs."
      : directory
        ? "Suggested paths use the first included directory."
        : "Paths default to the first included file’s folder."
  return { prefix: parent + (stem ? stem.slice(0, read) + "." : ""), hint }
}

export function exportPaths(
  task: Task,
  format: Task["format"],
  specs: Pick<Spec, "name">[] = [],
  preview = false,
  tab?: Workspace["tracerTab"],
) {
  const { action, options } = task
  const { prefix, hint } = destination(task)
  const detail = action === "trace" ? tab || options.panel : action === "demography" ? options.model : ""
  // Option values may be user-entered. Never let them introduce path components.
  const suffix = detail && detail !== action && /^[a-z\d_-]{1,48}$/i.test(detail) ? "-" + detail : ""
  const base = prefix + action + suffix
  const ext = format === "native" ? (action === "annotate" ? "tree" : "txt") : format
  const primary =
    action === "combine" && !preview
      ? prefix + (options.trees === "true" ? "merged.trees" : "merged.log")
      : base + "." + ext
  const defaults: Options = { primary }
  for (const { name } of specs) {
    const extra = name === "pdf" || name === "svg" ? "" : "." + name
    defaults[name] = base + extra + "." + (extensions[name] || "tsv")
  }
  return { defaults, hint }
}

// Suggestions are never output requests. Keep path edits independent of
// checkboxes so toggling a file or changing format preserves custom names.
export interface ExportChoices {
  checked: Options
  edits: Options
}

export function chooseOutput(state: ExportChoices, name: string, choice: boolean | string): ExportChoices {
  const enabled = typeof choice === "string" ? !!choice.trim() : choice
  const checked = setField(state.checked, name, enabled ? "true" : "")
  let edits = state.edits
  if (typeof choice === "string") edits = { ...edits, [name]: choice }
  else if (enabled && !edits[name]?.trim()) edits = setField(edits, name, "")
  return { checked, edits }
}

export function selectedOutputs(defaults: Options, choices: ExportChoices) {
  const selected: Options = {}
  for (const [name, suggested] of Object.entries(defaults)) {
    if (choices.checked[name]) selected[name] = choices.edits[name] ?? suggested
  }
  const { primary: output = "", ...paths } = selected
  return { output, paths }
}
