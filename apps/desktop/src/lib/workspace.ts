import type { Action, Burnin, Catalog, Compat, InputFormat, Options, Task } from "./engine"

export const screens = [
  "Dashboard",
  "Traces",
  "Estimates",
  "Distributions",
  "Diagnostics",
  "Demography",
  "Temporal",
  "Trees",
  "Combine",
  "Monitor",
  "Settings",
] as const
export type Screen = (typeof screens)[number]
export type Kind = "logs" | "trees"
export type Theme = "system" | "light" | "dark"
export type TreeAction = "annotate" | "treetrace"
export type Resources = Pick<Task, "threads" | "memory_limit" | "temp_dir" | "temp_limit">
export interface Source {
  slot?: number
  path: string
  enabled: boolean
  burnin?: Burnin
}
export interface Workspace {
  detail?: boolean
  tracerTab?: "estimates" | "marginal" | "joint" | "trace"
  tracerOffset?: number
  tracerCombined?: boolean
  tracerCleared?: boolean
  tracerLayout?: Record<string, number | string | boolean>
  tracerRange?: [string, string]
  toolOutput?: string
  toolLayout?: Record<string, string | number | boolean>
  version: 1
  name: string
  screen: Screen
  theme: Theme
  logs: Source[]
  trees: Source[]
  selected: string[]
  burnin: Burnin | null
  thin: number
  compat: Compat
  format: InputFormat
  options: Partial<Record<Action, Options>>
  resources: Partial<Resources>
  treeAction: TreeAction
  combineKind: Kind
  monitorKind: Kind
  distribution: string
  diagnosticPanel: string
  useAll: boolean
  combineAll: boolean
  follow: boolean
}
export const initial: Workspace = {
  version: 1,
  name: "Untitled project",
  screen: "Dashboard",
  theme: "system",
  logs: [],
  trees: [],
  selected: [],
  burnin: { percent: 10 },
  thin: 1,
  compat: "sophy",
  format: "auto",
  options: {},
  resources: {},
  treeAction: "annotate",
  combineKind: "logs",
  monitorKind: "logs",
  distribution: "density",
  diagnosticPanel: "acf",
  useAll: true,
  combineAll: true,
  follow: true,
}

export const names: Record<Compat, string> = {
  sophy: "Sophy",
  tracer: "Tracer 1.7.2",
  beastx: "BEAST X 10.6",
  beast2: "BEAST 2.7.8",
}
export function fileName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() || path
}
export function guessKind(path: string): Kind {
  return /\.(trees?|tre|nwk|newick|nex(us)?)(\.gz)?$/i.test(path) ? "trees" : "logs"
}
export function action(w: Workspace): Action {
  switch (w.screen) {
    case "Trees":
      return w.treeAction
    case "Combine":
      return "combine"
    case "Monitor":
      return "monitor"
    case "Demography":
    case "Temporal":
      return "demography"
    case "Traces":
    case "Diagnostics":
    case "Distributions":
      return "trace"
    default:
      return "analyse"
  }
}
export function kind(w: Workspace): Kind {
  return w.screen === "Trees"
    ? "trees"
    : w.screen === "Combine"
      ? w.combineKind
      : w.screen === "Monitor"
        ? w.monitorKind
        : "logs"
}
export function panel(w: Workspace) {
  return w.screen === "Traces"
    ? "trace"
    : w.screen === "Distributions"
      ? w.distribution
      : w.screen === "Diagnostics"
        ? w.diagnosticPanel
        : undefined
}

export const needsInterval = (w: Workspace) =>
  w.screen === "Diagnostics" && w.diagnosticPanel === "diagnostics" && !w.options.trace?.["diagnostic-step"]

export function setField(values: Options, key: string, value: string) {
  const next = { ...values }
  if (!value) {
    delete next[key]
    return next
  }
  for (const group of [
    ["display-burnin", "hide-burnin"],
    ["full-points", "sample-only"],
    ["short", "oneline"],
    ["independent", "combined"],
    ["independent", "common-prefix"],
    ["renumber", "renumber-step", "keep-states", "fx-gui-renumber"],
    ["resample", "include-every"],
    ["discover", "particle-dir"],
    ["hpd2d", "no-hpd2d"],
    ["mapping", "audit"],
    ["fixed-topology", "external"],
  ]) {
    if (group.includes(key)) for (const other of group) delete next[other]
  }
  if (key === "discover") delete next.particles
  next[key] = value
  return next
}
export function amendOption(w: Workspace, a: Action, key: string, value: string) {
  return { ...w.options, [a]: setField(w.options[a] ?? {}, key, value) }
}

// Preserve the ordered, enabled chain list and translate per-file overrides to
// its one-based identities. Empty columns mean "all" only where the engine accepts it.
export function makeTask(w: Workspace, catalog: Catalog): Task {
  const a = action(w)
  const source = w[kind(w)].filter((s) => s.enabled)
  const options = { ...w.options[a] }
  for (const key of catalog.outputs) delete options[key]
  const plot = panel(w)
  if (plot) options.panel = plot
  delete options.workspace
  delete options["workspace-index"]
  delete options["workspace-range"]
  delete options["workspace-columns"]
  delete options["pool-marginals"]
  delete options["plot-slots"]
  delete options["plot-columns"]
  if (a === "monitor" && w.monitorKind === "logs" && !options["curve-every"] && !options["curve-points"])
    options["curve-points"] = "32"
  if (a === "combine") {
    if (w.combineKind === "trees") options.trees = "true"
    else delete options.trees
  }
  const chain_burnin: Task["chain_burnin"] = {}
  source.forEach((s, i) => {
    if (s.burnin) chain_burnin[String(i + 1)] = s.burnin
  })
  if (a === "monitor" && w.monitorKind === "trees") {
    delete options.trees
    delete options.intersection
  }
  const selected =
    a === "trace" ||
    (a === "analyse" && !w.useAll) ||
    (a === "monitor" && w.monitorKind === "logs") ||
    (a === "combine" && w.combineKind === "logs" && !w.combineAll)
  return {
    ...catalog.defaults,
    ...w.resources,
    version: 1,
    action: a,
    compat: w.compat,
    inputs: source.map((s) => s.path),
    input_format: w.format,
    chain_burnin,
    burnin: w.burnin,
    thin: w.thin,
    columns: selected && !options.tag ? w.selected : [],
    output: null,
    format: "json",
    options,
  }
}

// Header discovery follows the engine's directory resolution, independently
// of the displayed burn-in, selected parameters and statistical options.
export function columnTask(task: Task): Task {
  const keys = task.action === "combine" ? ["discover", "particle-dir", "particles"] : ["recursive"]
  const options: Options = {}
  for (const key of keys) if (task.options[key]) options[key] = task.options[key]
  return { ...task, options, columns: [], burnin: null, chain_burnin: {}, thin: 1 }
}

// One logical selection follows the user across the four tabs. The renderer
// asks only for the current plot page and never reduces the statistical input.
export function tracerTask(w: Workspace, source: Task, plotWidth: number, publication = false): Task {
  const tab = w.tracerTab ?? "estimates"
  const diagnostic = tab === "joint"
  const compare = tab === "estimates" && w.selected.length > 1
  const slice = diagnostic ? 16 : 8
  const offset = Math.max(0, Math.min(w.tracerOffset ?? 0, w.selected.length - (diagnostic ? 3 : 1)))
  const task = {
    ...source,
    options: { ...source.options },
    columns: compare || publication ? w.selected : w.selected.slice(offset, offset + slice),
  }
  const { options, columns } = task
  for (const key of [
    "tag",
    "combined",
    "independent",
    "short",
    "oneline",
    "marginal",
    "fields",
    "diagnostic-step",
    "column-batch",
  ])
    delete options[key]
  if (options.rename) {
    const active = new Set(columns)
    const entries = options.rename.split(",").filter((item) => active.has(item.split("=")[0]))
    if (entries.length && !(columns.length > 1 && tab === "trace")) options.rename = entries.join(",")
    else delete options.rename
  }
  options.panel =
    tab === "marginal"
      ? ["density", "histogram", "violin", "box"].includes(w.distribution)
        ? w.distribution
        : "density"
      : diagnostic
        ? columns.length > 2
          ? "correlation"
          : "joint"
        : compare
          ? "estimates"
          : tab === "estimates"
            ? "density"
            : "trace"
  if (tab === "estimates" && !compare) options["numeric-kde"] = "true"
  if (tab === "trace" && options["hide-burnin"] !== "true") options["display-burnin"] = "true"
  // Bind the ink to the original chain number, not its position in a filtered request.
  const byFile =
    w.tracerCombined === false &&
    (options["group-by"] === "file" || (!options["group-by"] && w.selected.length === 1))
  if (
    task.inputs.length &&
    (tab === "trace" ||
      (tab === "estimates" && !compare) ||
      (tab === "marginal" && byFile) ||
      (compare && w.tracerCombined === false))
  ) {
    options["plot-slots"] = w.logs.flatMap((s, i) => (s.enabled ? [s.slot ?? i + 1] : [])).join(",")
  }
  // A paged series keeps its position in the colour scale of the full
  // published selection, even when the final page contains just one trace.
  if (tab === "marginal" && w.selected.length > 0 && !options["plot-slots"])
    options["plot-columns"] = (publication ? 1 : offset + 1) + "/" + w.selected.length
  if (tab === "marginal" || compare) {
    if (
      w.tracerCombined !== false &&
      task.inputs.length > 1 &&
      ["density", "histogram", "violin", "box", "kde", "estimates", "interval"].includes(options.panel)
    )
      options["pool-marginals"] = "true"
  } else if (diagnostic) {
    if (columns.length === 2) options.style ??= "points"
    options.independent = "true"
    delete options["common-prefix"]
  } else if (!publication) {
    options.workspace = "true"
    if (columns.length > 1) options["workspace-columns"] = "true"
    if (tab === "trace" && w.tracerRange) options["workspace-range"] = w.tracerRange.join("..")
    // Estimates displays the full posterior density but no trace plot. Retain
    // a minimal trace envelope in its JSON snapshot. Trace re-buckets in Rust.
    const width = tab === "trace" ? Math.round(plotWidth) : 4
    options["preview-width"] = String(
      Math.max(
        4,
        Math.min(2048, width, Math.floor(45000 / Math.max(1, task.inputs.length * columns.length))),
      ),
    )
  }
  return task
}
