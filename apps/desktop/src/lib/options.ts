import type { Action, Catalog, Options, Spec } from "./engine"
import type { Workspace } from "./workspace"
import { action } from "./workspace"

export const roles = {
  constant: "n0",
  exponential: "n0 rate",
  "exponential-doubling": "n0 doubling",
  logistic: "n0 rate shape",
  "logistic-doubling": "n0 doubling shape",
  expansion: "n0 proportion rate",
  "expansion-doubling": "n0 proportion doubling",
  "constant-exponential": "n0 transition rate",
  "constant-logistic": "n0 ancestral rate shape",
  "constant-exponential-constant-size": "n0 ancestral transition duration",
  "constant-exponential-constant-rate": "n0 rate transition duration",
  "exponential-exponential": "n0 rate transition ancestral-rate",
  "exponential-logistic": "n0 rate shape transition logistic-rate",
  "boom-bust": "n0 rate spike spike-time",
  "two-epoch": "n0 rate n2 rate2 transition",
  "three-epoch": "n0 rate rate2 rate3 transition transition2",
}
export const models = [
  ...Object.keys(roles),
  "skyline",
  "skyride",
  "skygrid",
  "lineages",
  "time-density",
  "temporal",
]
export const plots: Record<string, string> = {
  estimates: "Estimates",
  interval: "Intervals",
  density: "Density",
  kde: "KDE",
  histogram: "Histogram",
  violin: "Violin",
  box: "Box plot",
  bar: "Frequencies",
  joint: "Joint distribution",
  scatter: "Scatter",
  bubble: "Bubble",
  group: "Grouped",
  correlation: "Correlation matrix",
  trace: "Multiple traces",
}
export const chartPanels = [...Object.keys(plots), "acf", "diagnostics"]
export const choices: Record<string, string[]> = {
  model: models,
  panel: chartPanels,
  missing: ["drop", "error"],
  direction: ["auto", "calendar", "backward"],
  pairing: ["strict", "intersect"],
  change: ["stepwise", "linear", "exponential"],
  center: ["mean", "median"],
  metric: ["ess", "rhat", "rhat_rank", "rhat_folded", "ess_bulk", "ess_tail", "ess_mean", "mcse_mean"],
  style: ["line", "points", "cross"],
  "group-by": ["trace", "file", "both"],
  "group-style": ["box", "violin", "interval"],
  legend: ["none", "top", "top-right", "right", "bottom-right", "bottom", "bottom-left", "left", "top-left"],
  topology: ["mcc", "mscc", "hipstr", "mrhipstr", "majority", "target"],
  heights: ["mean", "median", "keep", "ca"],
  "max-height": ["lower", "median", "mean", "upper"],
}

const history = new Set(
  "model overlay map root-height max-height age-of-youngest direction time-range bins trees pairing populations skyline-populations skyride-populations skygrid-populations groups cutoff change growth-rate density-column absolute-dates center solid-interval".split(
    " ",
  ),
)
const treeTrace = new Set(
  "reference tree-summary compact-clades low-memory fixed-topology no-sa clade-report services version-file matrix block-size clade-sources".split(
    " ",
  ),
)
const tabular = new Set(
  "short std-err ess hpd marginal seed oneline prefix fields tag rename combined independent lags".split(" "),
)

// The Rust catalog intentionally shares definitions between sibling operations.
// Restrict the editor to fields used by this action. New fields remain visible.
export function supports(a: Action, key: string) {
  switch (a) {
    case "annotate":
      return !["matrix", "block-size", "clade-sources"].includes(key)
    case "treetrace":
      return treeTrace.has(key)
    case "demography":
      return !tabular.has(key) && !["panel", "column-batch"].includes(key)
    case "analyse":
    case "trace":
      return !history.has(key) || key === "bins"
    default:
      return true
  }
}
export function inputSpecs(catalog: Catalog, a: Action) {
  return catalog.actions[a].filter(
    (s) =>
      supports(a, s.name) &&
      !["workspace", "workspace-index", "workspace-range", "workspace-columns", "pool-marginals"].includes(
        s.name,
      ) &&
      !catalog.outputs.includes(s.name) &&
      !(
        (a === "trace" && s.name === "panel") ||
        (a === "combine" && ["trees", "preview"].includes(s.name)) ||
        (a === "monitor" && s.name === "follow")
      ),
  )
}
export function outputSpecs(catalog: Catalog, a: Action) {
  return catalog.actions[a].filter((s) => catalog.outputs.includes(s.name) && supports(a, s.name))
}
export function quickSpecs(w: Workspace): string[] {
  switch (w.screen) {
    case "Traces":
      return ["display-burnin", "style", "group-by", "types", "rename", "missing"]
    case "Estimates":
      return ["combined", "independent", "column-batch", "types", "rename", "marginal"]
    case "Distributions":
      return ["relative", "group-style", "bandwidth", "types", "group-by", "sample-only"]
    case "Diagnostics":
      return w.diagnosticPanel === "acf"
        ? ["lags", "runtime-seconds", "runtime-source"]
        : ["metric", "diagnostic-step", "runtime-seconds", "runtime-source"]
    case "Demography":
      return [
        "model",
        "overlay",
        "map",
        "root-height",
        "max-height",
        "bins",
        "age-of-youngest",
        "direction",
        "center",
        "time-range",
        "trees",
        "pairing",
      ]
    case "Trees":
      return w.treeAction === "annotate"
        ? [
            "topology",
            "heights",
            "target",
            "fixed-topology",
            "low-memory",
            "external",
            "compact-clades",
            "limit-frequency",
            "hpd-intervals",
            "services",
          ]
        : ["reference", "block-size", "fixed-topology", "compact-clades", "low-memory"]
    case "Combine":
      return [
        "discover",
        "particle-dir",
        "particles",
        "renumber",
        "renumber-step",
        "keep-states",
        "resample",
        "include-every",
        "scale",
        "lossless",
        "split-restarts",
      ]
    case "Monitor":
      return [
        "interval-ms",
        "curve-every",
        "preview-points",
        "trees",
        "intersection",
        "common-prefix",
        "elapsed-seconds",
      ]
    default:
      return []
  }
}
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
export function quick(catalog: Catalog, w: Workspace) {
  const specs = inputSpecs(catalog, action(w))
  return quickSpecs(w)
    .map((name) => specs.find((s) => s.name === name))
    .filter((item): item is Spec => !!item)
}
export function title(name: string) {
  const text = name
    .replaceAll("-", " ")
    .replace(/\b(ess|tsv|pdf|svg|sa|hpd|kde|fx|gui|mscc|mcc)\b/g, (s) => s.toUpperCase())
  return text[0].toUpperCase() + text.slice(1)
}
