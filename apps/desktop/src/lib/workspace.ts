import type { Action, Burnin, Catalog, Compat, InputFormat, Options, Task } from "./engine"

export const screens = [
  "Dashboard",
  "Traces",
  "Estimates",
  "Distributions",
  "Diagnostics",
  "Demography",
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

export function amendOption(w: Workspace, a: Action, key: string, value: string) {
  const options = { ...w.options[a] }
  if (value.length) options[key] = value
  else delete options[key]
  return { ...w.options, [a]: options }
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
