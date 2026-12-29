import { memo } from "react"
import { PanelLeft, SlidersHorizontal } from "lucide-react"
import { change, update, useApp } from "@/lib/store"
import { action, kind, type TreeAction } from "@/lib/workspace"
import { toolNames } from "@/ice/Shell"
import { ToolInputs } from "./ToolInputs"
import { Advanced, AnalyzerSettings, CombinerSettings, ToolOutput, TreeSettings } from "./ToolSettings"
import { Parameters } from "./Parameters"
import { Results } from "./Results"
import "./ToolWorkspace.css"

interface Props {
  dark: boolean
}

const Preview = memo(Results)

function ToolPage({ dark }: Props) {
  const screen = useApp((s) => s.w.screen)
  const group = useApp((s) => kind(s.w))
  const treeAction = useApp((s) => s.w.treeAction)
  const advanced = useApp((s) => s.inspector)
  const rail = useApp((s) => s.rail)
  const enabled = useApp((s) => s.w[kind(s.w)].some((file) => file.enabled))
  const firstLog = useApp((s) => s.w.logs.find((file) => file.enabled)?.path)
  const services = useApp((s) => s.w.options[action(s.w)]?.services === "true")
  const manual = useApp((s) => !!s.manual)
  const combineAll = useApp((s) => s.w.combineAll)
  const analyzer = screen === "Estimates"
  const trees = screen === "Trees"
  const parameters = enabled && (analyzer || (screen === "Combine" && group === "logs" && !combineAll))
  const loaded = enabled || services
  return (
    <section className="sp-page scientific tool-page" data-tool={screen} aria-labelledby="tool-name">
      <div className="sp-page-head">
        <h1 id="tool-name">{toolNames[screen]}</h1>
        <div className="sp-actions">
          {trees && (
            <select
              className="view"
              aria-label="Tree analysis"
              value={treeAction}
              onChange={(e) => change({ treeAction: e.target.value as TreeAction })}
            >
              <option value="annotate">Tree annotation</option>
              <option value="treetrace">Topology diagnostics</option>
            </select>
          )}
          {parameters && (
            <button
              className="sp-btn"
              aria-label="Toggle parameters"
              aria-pressed={rail}
              onClick={() => update({ rail: !rail })}
            >
              <PanelLeft className="sp-icon" /> Parameters
            </button>
          )}
          <button
            className="sp-btn"
            aria-label="Advanced"
            aria-expanded={advanced}
            onClick={() => update({ inspector: !advanced })}
          >
            <SlidersHorizontal className="sp-icon" /> Advanced
          </button>
        </div>
      </div>
      <div className="tool-body" data-loaded={loaded}>
        <section className="sp-card tool-editor" aria-label={toolNames[screen] + " settings"}>
          {trees ? <TreeSettings /> : analyzer ? <AnalyzerSettings /> : <CombinerSettings />}
          <ToolInputs key={group} group={group} />
          {parameters && rail && (
            <div className="param-container">
              <Parameters key={firstLog} />
            </div>
          )}
          <ToolOutput loaded={loaded} />
        </section>
        {loaded && (
          <section className="work sp-card" aria-label="Results">
            {!manual && <Preview key={trees ? treeAction : screen} dark={dark} />}
          </section>
        )}
      </div>
      {advanced && <Advanced />}
    </section>
  )
}

export const ToolWorkspace = memo(ToolPage)
export const ToolAnalyzer = memo(ToolPage)
