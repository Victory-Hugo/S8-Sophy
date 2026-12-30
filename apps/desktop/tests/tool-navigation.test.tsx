import { renderToStaticMarkup } from "react-dom/server"
import { describe, expect, it, vi } from "vitest"
import { TooltipProvider } from "../src/components/ui/tooltip"
import { get } from "../src/lib/store"
import type { Catalog } from "../src/lib/engine"
import { Navigation, Toolbar, toolbarState, useAppearance } from "../src/ice/Shell"

vi.mock("../src/ui/panels.js", () => ({}))

function Chrome() {
  const appearance = useAppearance()
  return (
    <TooltipProvider>
      <Toolbar appearance={appearance} reset={() => {}} />
      <Navigation />
    </TooltipProvider>
  )
}

describe("Tool navigation", () => {
  it("exposes only tools on the rail, with Home on the logo and Settings last", () => {
    const html = renderToStaticMarkup(<Chrome />)
    const screens = [...html.matchAll(/data-screen="([^"]+)"[^>]*?aria-label="([^"]+)"/g)]
    expect(screens.map(([, screen, label]) => [screen, label])).toEqual([
      ["Dashboard", "Sophy home"],
      ["Combine", "LogCombiner"],
      ["Traces", "Tracer"],
      ["Trees", "TreeAnnotator"],
      ["Estimates", "LogAnalyzer"],
      ["Monitor", "Live Monitor"],
      ["Demography", "Demography"],
      ["Settings", "Settings"],
    ])
    expect(html.indexOf('data-screen="Dashboard"')).toBeLessThan(html.indexOf("<nav"))
    expect(html).toContain('aria-label="Expand sidebar"')
  })

  it("restores the expanded labels independently of project data", () => {
    vi.stubGlobal("localStorage", { getItem: (key: string) => (key === "sophy.ui.tool-names" ? "on" : null) })
    try {
      const html = renderToStaticMarkup(<Chrome />)
      expect(html).toContain('aria-label="Collapse sidebar"')
      expect(html).toContain("<span>TreeAnnotator</span>")
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it("enables table exports without a foreground job and requires two traces in Joint", () => {
    const base = get()
    const w = {
      ...base.w,
      screen: "Traces" as const,
      logs: [{ path: "one.log", enabled: true }],
      selected: ["a", "b"],
    }
    const state = { ...base, w, catalog: {} as Catalog }
    expect(toolbarState(state).ready).toBe(true)
    expect(toolbarState({ ...state, publication: true }).ready).toBe(true)
    expect(toolbarState({ ...state, w: { ...w, selected: ["a"] } }).ready).toBe(false)
    expect(toolbarState({ ...state, error: "error" }).ready).toBe(false)
    const finished = {
      ...state,
      job: { status: "ready" } as NonNullable<typeof state.job>,
      result: { data: [], text: null, offset: 0, pages: 1 },
    }
    expect(toolbarState({ ...finished, w: { ...w, tracerTab: "joint", selected: ["a"] } }).ready).toBe(false)
    expect(toolbarState({ ...finished, w: { ...w, tracerTab: "joint" } }).ready).toBe(true)
    const history = { ...finished, w: { ...w, screen: "Demography" as const } }
    expect(toolbarState(history).ready).toBe(true)
    expect(toolbarState({ ...history, pending: true }).ready).toBe(false)
    expect(toolbarState({ ...history, result: undefined }).ready).toBe(false)
  })
})
