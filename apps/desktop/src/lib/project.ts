import { z } from "zod"
import { actions, type Catalog } from "./engine"
import { screens, type Workspace } from "./workspace"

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
const layout = z.strictObject({
  nav: z.boolean(),
  rail: z.boolean(),
  inspector: z.boolean(),
  publication: z.boolean(),
})
const schema = z.strictObject({ host: z.string(), workspace, layout: layout.optional() })
export function openProject(
  document: unknown,
  catalog: Catalog,
  host: string,
): { w: Workspace; layout?: z.infer<typeof layout> } {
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
  const w = result.data.workspace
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
  return { w, layout: result.data.layout }
}
