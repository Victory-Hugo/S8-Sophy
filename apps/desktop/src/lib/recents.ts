import { rpc } from "./engine"
export async function rememberProject(source: { path: string; id?: string } | { id: string }) {
  try {
    await rpc("recent_remember", source)
    return ""
  } catch {
    return "The project is open, but recent history could not be updated."
  }
}
