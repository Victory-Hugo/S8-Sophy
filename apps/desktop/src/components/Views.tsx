import { useEffect, useState } from "react"
import { ChartSpline, FileImage, Minus, Pause, Play, Plus, Waypoints } from "lucide-react"
import { IconButton } from "./Common"
import { Button } from "./ui/button"
import { change, update, useApp } from "@/lib/store"
import { plots } from "@/lib/options"
import { action, type Kind, type TreeAction } from "@/lib/workspace"

// Untrusted annotation text in a scientific figure must never enter the DOM
// as markup. The browser treats an image source as a script-free document.
export function Figure({ svg }: { svg: string }) {
  const [url, setUrl] = useState("")
  const [zoom, setZoom] = useState(1)
  useEffect(() => {
    const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml;charset=utf-8" }))
    setUrl(url)
    return () => URL.revokeObjectURL(url)
  }, [svg])
  return (
    <>
      <div className="figure" data-testid="publication">
        {url && <img alt="Rust vector figure" src={url} style={{ width: zoom * 100 + "%" }} />}
      </div>
      <div className="figure-footer row">
        <span>Publication preview</span>
        <div className="spacer" />
        <IconButton
          label="Zoom out"
          disabled={zoom === 0.5}
          size="icon-xs"
          onClick={() => setZoom(zoom - 0.25)}
        >
          <Minus />
        </IconButton>
        <Button variant="ghost" size="xs" onClick={() => setZoom(1)}>
          {zoom * 100}%
        </Button>
        <IconButton label="Zoom in" disabled={zoom >= 5} size="icon-xs" onClick={() => setZoom(zoom + 0.25)}>
          <Plus />
        </IconButton>
      </div>
    </>
  )
}
export function PlotMode() {
  const { w, publication } = useApp()
  if (!["trace", "demography", "analyse"].includes(action(w))) return null
  return (
    <IconButton
      label={publication ? "Interactive result" : "Publication preview"}
      aria-pressed={publication}
      onClick={() => update({ publication: !publication })}
    >
      {publication ? <ChartSpline /> : <FileImage />}
    </IconButton>
  )
}
export function ViewSelect() {
  const { w, paused, job, reading } = useApp()
  switch (w.screen) {
    case "Demography":
      return (
        <>
          <Button size="xs" variant="outline" onClick={() => update({ modal: "models" })}>
            <Waypoints /> Choose models
          </Button>
          <strong className="truncate">{w.options.demography?.model || "constant"}</strong>
        </>
      )
    case "Trees":
      return (
        <select
          className="view"
          aria-label="Tree analysis"
          value={w.treeAction}
          onChange={(e) => change({ treeAction: e.target.value as TreeAction })}
        >
          <option value="annotate">Tree annotation</option>
          <option value="treetrace">Topology diagnostics</option>
        </select>
      )
    case "Combine":
      return (
        <select
          className="view"
          data-option="trees"
          aria-label="Combine type"
          value={w.combineKind}
          onChange={(e) => change({ combineKind: e.target.value as Kind })}
        >
          <option value="logs">Log files</option>
          <option value="trees">Tree files</option>
        </select>
      )
    case "Distributions":
      return (
        <select
          className="view"
          data-option="panel"
          aria-label="Distribution"
          value={w.distribution}
          onChange={(e) => {
            const distribution = e.target.value
            change({ distribution })
            update({
              publication: [
                "estimates",
                "interval",
                "bubble",
                "joint",
                "group",
                "correlation",
                "violin",
                "box",
                "bar",
              ].includes(distribution),
            })
          }}
        >
          {Object.entries(plots).map(([k, name]) => (
            <option key={k} value={k}>
              {name}
            </option>
          ))}
        </select>
      )
    case "Diagnostics":
      return (
        <select
          className="view"
          aria-label="Diagnostics"
          value={w.diagnosticPanel}
          onChange={(e) => change({ diagnosticPanel: e.target.value as typeof w.diagnosticPanel })}
        >
          <option value="acf">Autocorrelation</option>
          <option value="diagnostics">Convergence</option>
        </select>
      )
    case "Monitor":
      return (
        <>
          <select
            className="view"
            data-option="follow"
            aria-label="Monitor mode"
            value={w.follow ? "live" : "snapshot"}
            onChange={(e) => change({ follow: e.target.value === "live" })}
          >
            <option value="live">Live monitor</option>
            <option value="snapshot">Single snapshot</option>
          </select>
          {w.follow && (
            <Button
              size="xs"
              variant="outline"
              disabled={reading || job?.status !== "watching"}
              onClick={() => update({ paused: !paused })}
            >
              {paused ? (
                <>
                  <Play />
                  Resume
                </>
              ) : (
                <>
                  <Pause />
                  Pause
                </>
              )}
            </Button>
          )}
        </>
      )
    default:
      return (
        <strong className="truncate">
          {w.screen === "Estimates" && w.useAll ? "All parameters" : w.selected.join(", ") || w.screen}
        </strong>
      )
  }
}
