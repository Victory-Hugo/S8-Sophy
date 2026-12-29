import { setField } from "@/lib/options"
import { action, type Kind, type Source, type Workspace } from "@/lib/workspace"
import type { Burnin, Options } from "@/lib/engine"

// These helpers translate form choices to the existing Rust request vocabulary.
// Keep state numbers as strings so values wider than a JavaScript integer survive.
export function burnValue(unit: string, text: string): Burnin | undefined {
  if (unit === "states") return /^-?\d+$/.test(text) ? { states: text } : undefined
  if (!/^\d+$/.test(text) || !Number.isSafeInteger(Number(text))) return
  const n = Number(text)
  if (unit === "percent" && n <= 100) return { percent: n }
  if (unit === "samples") return { samples: n }
}

export function toolOptions(w: Workspace, edits: Options) {
  const key = action(w)
  let next = w.options[key] ?? {}
  for (const [name, value] of Object.entries(edits)) next = setField(next, name, value)
  return { ...w.options, [key]: next }
}

export function resamplePatch(w: Workspace, strategy: string): Partial<Workspace> {
  const previous = w.options.combine ?? {}
  const edits: Options = { resample: "", "include-every": "" }
  if (strategy) edits[strategy] = previous[strategy] || "1"
  if (strategy !== "resample") edits["resample-start"] = ""
  else edits["thin-offset"] = ""
  return { thin: 1, options: toolOptions(w, edits) }
}

export function numberingPatch(w: Workspace, checked: boolean): Partial<Workspace> {
  const edits: Options = checked
    ? { renumber: "true" }
    : { renumber: "", "renumber-step": "", "fx-gui-renumber": "", "split-restarts": "" }
  return { options: toolOptions(w, edits) }
}

const targets: Record<string, string> = {
  mcc: "Maximum clade credibility tree",
  mscc: "Maximum sum of clade credibilities",
  hipstr: "HIPSTR",
  mrhipstr: "MrHIPSTR · Majority rule",
  majority: "Majority-rule consensus tree",
  target: "User target tree",
}
const heights: Record<string, string> = {
  mean: "Mean heights",
  median: "Median heights",
  keep: "Keep target heights",
  ca: "Common Ancestor heights",
}

function key(labels: Record<string, string>, value: string) {
  const lower = value.toLowerCase()
  return Object.keys(labels).find((k) => k === lower || labels[k].toLowerCase() === lower) ?? value
}

export function treeChoices(w: Workspace) {
  const o = w.options.annotate ?? {}
  const x = w.compat === "beastx"
  const fx = w.compat === "beast2"
  const topology = key(
    targets,
    o.topology?.toLowerCase() === "consensus"
      ? "majority"
      : o.topology || (o.target ? "target" : x ? "hipstr" : "mcc"),
  )
  const height = key(heights, o.heights?.toLowerCase() === "mrca" ? "ca" : o.heights || (fx ? "ca" : "mean"))
  const searched = ["mcc", "mscc", "target"]
  // The two dialogs present different method names and orders. Retain
  // explicit project overrides even when the profile has just changed.
  const targetOrder = x ? ["hipstr", "mrhipstr", "mcc", "majority", "target", "mscc"] : Object.keys(targets)
  const heightOrder = fx ? ["median", "ca", "mean", "keep"] : Object.keys(heights)
  return {
    topology,
    height,
    targets: targetOrder
      .filter((name) => {
        if (name === topology) return true
        if (x && name === "mscc") return false
        return searched.includes(name) || (!fx && height !== "keep" && o.external !== "true")
      })
      .map((name) => [name, targets[name]]),
    heights: heightOrder
      .filter((name) => name !== "keep" || height === "keep" || (!x && searched.includes(topology)))
      .map((name) => [name, x && name === "ca" ? "Clade MRCA mean heights" : heights[name]]),
  }
}

export function selectionRange(items: Source[], anchor: string, index: number) {
  const start = items.findIndex((s) => s.path === anchor)
  if (start < 0) return [items[index].path]
  return items.slice(Math.min(start, index), Math.max(start, index) + 1).map((s) => s.path)
}

// File highlights are independent of the inclusion checkboxes. Fill down
// starts at the topmost highlighted file, even for reverse selections.
export function fillBurnin(items: Source[], highlighted: Set<string>) {
  const first = items.find((item) => highlighted.has(item.path))
  if (!first) return items
  return items.map((s) => (highlighted.has(s.path) ? { ...s, burnin: first.burnin } : s))
}

export function orderedSources(items: Source[], index: number, delta: number) {
  const j = index + delta
  if (index < 0 || index >= items.length || j < 0 || j >= items.length) return items
  const next = items.map((s, i) => ({ ...s, slot: s.slot ?? i + 1 }))
  const old = next[index]
  next[index] = next[j]
  next[j] = old
  return next
}

export function removeSources(w: Workspace, group: Kind, selected: Set<string>): Partial<Workspace> {
  const next = w[group].map((s, i) => ({ ...s, slot: s.slot ?? i + 1 })).filter((s) => !selected.has(s.path))
  const wasFirst = w[group].find((s) => s.enabled)
  const clear = group === "logs" && wasFirst && selected.has(wasFirst.path)
  return { [group]: next, ...(clear ? { selected: [] } : {}) }
}
