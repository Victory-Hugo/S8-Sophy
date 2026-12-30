import { DropdownMenu as Menu } from "radix-ui"
import { ChartNoAxesCombined, ChevronDown, Clock3, Filter, FolderOpen, Plus, X } from "lucide-react"
import { additions, analysisLabels, standalone, temporalTitle, type AnalysisCommand } from "@/lib/analysis"
import { change, update, useApp } from "@/lib/store"
import { action } from "@/lib/workspace"
import "./analysis.css"

export function AnalysisMenu({ onOpen }: { onOpen: () => void }) {
  const screen = useApp((s) => s.w.screen)
  const enabled = useApp((s) => !!s.catalog && !s.manual && s.w.logs.some((log) => log.enabled))
  const filter = useApp((s) => (action(s.w) === "trace" ? s.w.options.trace?.filter : undefined))
  const grid = useApp((s) => (s.w.screen === "Temporal" ? s.w : s.tools.Temporal?.w))
  const hasGrid = !!grid
  const tracer = screen !== "Temporal" && screen !== "Demography"
  const canAdd = useApp(
    (s) =>
      !!s.catalog &&
      !s.manual &&
      (s.w.screen === "Temporal" ? s.w : s.tools.Temporal?.w)?.logs.some((log) => log.enabled),
  )
  function item(id: AnalysisCommand, disabled: boolean, add = false) {
    const Icon = add
      ? Plus
      : id === "conditional"
        ? Filter
        : id === "createTemporal"
          ? Clock3
          : ChartNoAxesCombined
    return (
      <Menu.Item
        data-analysis={id}
        key={id}
        disabled={disabled}
        onSelect={() => {
          // Show the time grid's own log set even if Tracer has been switched
          // to a different file since creation. Never silently swap its inputs.
          if (add && screen !== "Temporal") change({ screen: "Temporal" })
          update({ modal: id })
        }}
      >
        <Icon size={15} aria-hidden />
        {analysisLabels[id]}…
        {id === "conditional" && filter && <span className="analysis-dot" aria-label="Filter active" />}
      </Menu.Item>
    )
  }
  return (
    <Menu.Root
      modal={false}
      onOpenChange={(open) => {
        if (open) onOpen()
      }}
    >
      <Menu.Trigger asChild>
        <button
          className="sp-btn analysis-trigger"
          aria-label="Analysis"
          data-filter={!!filter}
          title={
            filter
              ? "Posterior filter · " + filter
              : "Reconstruction, temporal analysis and posterior filters"
          }
        >
          Analysis
          {filter && <span className="analysis-dot" aria-label="Filter active" />}
          <ChevronDown className="sp-icon sp-caret" />
        </button>
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content
          className="analysis-menu"
          aria-label="Analysis"
          sideOffset={6}
          align="start"
          collisionPadding={8}
        >
          {!enabled && <Menu.Label>Open a trace log to start an analysis.</Menu.Label>}
          {standalone.map((id) => item(id, !enabled))}
          <Menu.Separator />
          {item("createTemporal", !enabled || hasGrid)}
          {grid && screen !== "Temporal" && (
            <Menu.Item data-analysis="openTemporal" onSelect={() => change({ screen: "Temporal" })}>
              <FolderOpen size={15} aria-hidden />
              <span className="truncate">Open · {temporalTitle(grid)}</span>
            </Menu.Item>
          )}
          {additions.map((id) => item(id, !canAdd, true))}
          {screen === "Temporal" && (
            <Menu.Item data-analysis="closeTemporal" onSelect={() => update({ modal: "closeTemporal" })}>
              <X size={15} aria-hidden /> Close Temporal Analysis…
            </Menu.Item>
          )}
          {tracer && (
            <>
              <Menu.Separator />
              {item("conditional", !enabled)}
            </>
          )}
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  )
}
