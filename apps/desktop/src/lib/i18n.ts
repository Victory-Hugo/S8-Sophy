// Persist stable IDs, never translated text. An additional catalog can be
// registered below without changing any RPC fields, project keys or file names.
const english = {
  Dashboard: "Dashboard",
  Traces: "Traces",
  Estimates: "Estimates",
  Distributions: "Distributions",
  Diagnostics: "Diagnostics",
  Demography: "Demography",
  Temporal: "Temporal Analysis",
  Trees: "Trees",
  Combine: "Combine",
  Monitor: "Monitor",
  Settings: "Settings",
  workspace: "Posterior workspace",
  local: "Local engine",
  workspaces: "Workspaces",
  analysis: "Analysis",
  tools: "Tools",
  inspect: "Toggle properties",
  nav: "Toggle navigation",
  open: "Open project",
  save: "Save project as",
  request: "CLI request",
  reload: "Reload inputs",
  light: "Light theme",
  dark: "Dark theme",
  add: "Add files",
  export: "Export",
  search: "Filter parameters",
  parameters: "Parameters",
  chains: "Log chains",
  treeFiles: "Tree files",
  burn: "Burn-in",
  thin: "Thinning",
  format: "Input format",
  method: "Method",
  ready: "Ready",
  connecting: "Connecting",
  complete: "Complete",
  failed: "Review error",
  cancel: "Cancel",
  starting: "Starting",
  paused: "Paused view",
  following: "Following changes",
  keyboard: "Keyboard shortcuts",
  help: "Workspace guide",
  density: "Density",
  frequency: "Frequencies",
  trace: "Trace",
  tree: "Tree",
}
export type Message = keyof typeof english
type Catalog = Partial<Record<Message, string>>
const catalogs: Record<string, Catalog> = { "en-US": english }
export const locale = "en-US"
export function translator(messages: Catalog = {}) {
  return (id: Message) => messages[id] ?? english[id]
}
export const t = translator(catalogs[locale])
