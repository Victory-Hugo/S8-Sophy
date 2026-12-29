import { rpc } from "./engine"
import { update } from "./store"

export async function rememberProject(source: { path: string } | { id: string }) {
  try {
    await rpc("recent_remember", source)
  } catch {
    update({ notice: "Project loaded, but recent history is unavailable" })
  }
}
