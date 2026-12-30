import { z } from "zod"
import { actions, type Catalog } from "./engine"
import type { ToolStates } from "./store"
import { screens, type Workspace } from "./workspace"
import { layersOf } from "./temporal"

// Projects are user-provided documents, never scripts or automatic exports.
// Keep their schema independent of view components and reject unknown commands.
const anchor = z.union([z.int(), z.string().regex(/^-?\d+$/)])
const burn = z.union([
  z.strictObject({ percent: z.int().min(0).max(100) }),
  z.strictObject({ samples: z.int().nonnegative() }),
  z.strictObject({ states: anchor }),
])
const source = z.strictObject({
  slot: z.int().positive().optional(),
  path: z.string().min(1),
  enabled: z.boolean(),
  burnin: burn.optional(),
})
const workspace = z.strictObject({
  detail: z.boolean().optional(),
  tracerTab: z.enum(["estimates", "marginal", "joint", "trace"]).optional(),
  tracerOffset: z.int().nonnegative().optional(),
  tracerCombined: z.boolean().optional(),
  tracerCleared: z.boolean().optional(),
  tracerLayout: z.record(z.string(), z.union([z.number(), z.string(), z.boolean()])).optional(),
  tracerRange: z.tuple([z.string().regex(/^-?\d+$/), z.string().regex(/^-?\d+$/)]).optional(),
  toolOutput: z.string().optional(),
  toolLayout: z.record(z.string(), z.union([z.string(), z.boolean(), z.number()])).optional(),
  version: z.literal(1),
  name: z.string(),
  screen: z.enum(screens),
  theme: z.enum(["light", "dark", "system"]),
  logs: z.array(source),
  trees: z.array(source),
  selected: z.array(z.string().min(1)),
  burnin: burn.nullable(),
  thin: z.int().positive(),
  compat: z.enum(["sophy", "tracer", "beastx", "beast2"]),
  format: z.enum(["auto", "delphy", "beastx", "beast2"]),
  options: z.partialRecord(z.enum(actions), z.record(z.string(), z.string())),
  resources: z.strictObject({
    threads: z.int().positive().max(1024).optional(),
    temp_dir: z.string().optional(),
    memory_limit: z.int().min(65536).optional(),
    temp_limit: z.int().nonnegative().optional(),
  }),
  treeAction: z.enum(["annotate", "treetrace"]),
  combineKind: z.enum(["logs", "trees"]),
  monitorKind: z.enum(["logs", "trees"]).default("logs"),
  distribution: z.string().min(1),
  diagnosticPanel: z.enum(["acf", "diagnostics"]),
  useAll: z.boolean(),
  combineAll: z.boolean(),
  follow: z.boolean(),
})
const layoutSchema = z.strictObject({
  nav: z.boolean(),
  rail: z.boolean(),
  inspector: z.boolean(),
  publication: z.boolean(),
})
const pane = z.strictObject({
  w: workspace,
  inspector: z.boolean(),
  rail: z.boolean(),
  publication: z.boolean(),
})
const schema = z.strictObject({
  host: z.string(),
  workspace,
  layout: layoutSchema.optional(),
  tools: z.partialRecord(z.enum(screens), pane).optional(),
})
export function openProject(
  document: unknown,
  catalog: Catalog,
  host: string,
): { w: Workspace; layout?: z.infer<typeof layoutSchema>; tools?: ToolStates } {
  const result = schema.safeParse(document)
  if (!result.success) {
    const issue = result.error.issues[0]
    throw Error("Invalid project at " + issue.path.join(".") + " · " + issue.message)
  }
  if (result.data.host !== host) {
    throw Error(
      result.data.host
        ? "Connect to the project's SSH host first: " + result.data.host
        : "Disconnect SSH before opening a local project.",
    )
  }
  const { workspace: w, layout, tools } = result.data
  for (const state of [w, ...Object.values(tools ?? {}).map((p) => p.w)]) validateWorkspace(state, catalog)
  return tools ? { w, layout, tools } : { w, layout }
}
function validateWorkspace(w: Workspace, catalog: Catalog) {
  if (w.screen === "Temporal") {
    const options = w.options.demography
    if (options?.model !== "temporal") throw Error("Invalid temporal analysis")
    layersOf(options)
  }
  for (const action of actions) {
    const specs = catalog.actions[action]
    for (const [key, value] of Object.entries(w.options[action] ?? {})) {
      const spec = specs.find((s) => s.name === key)
      if (!spec || catalog.outputs.includes(key)) throw Error("Invalid project option: " + key)
      if (!spec.value && !["true", "false"].includes(value)) throw Error("Invalid flag: " + key)
    }
  }
  for (const sources of [w.logs, w.trees]) {
    const assigned = sources.map((s, i) => s.slot ?? i + 1)
    if (new Set(assigned).size !== assigned.length) throw Error("Duplicate chain ID")
    if (new Set(sources.map((s) => s.path)).size !== sources.length) throw Error("Duplicate project input")
  }
}
