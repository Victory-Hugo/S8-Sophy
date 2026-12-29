import { renderToStaticMarkup } from "react-dom/server"
import { describe, expect, it, vi } from "vitest"
import { TooltipProvider } from "../src/components/ui/tooltip"
import { Navigation, Toolbar, useAppearance } from "../src/ice/Shell"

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
})
