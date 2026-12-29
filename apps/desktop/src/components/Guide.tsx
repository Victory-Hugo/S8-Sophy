import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog"
import { t } from "@/lib/i18n"
import { update } from "@/lib/store"

const keys = [
  ["Ctrl + I", "Add files for review"],
  ["Ctrl + F", "Search parameters"],
  ["↑  ↓", "Select the next or previous trace"],
  ["Shift + ↑  ↓", "Extend the trace selection"],
  ["Shift + click", "Select a range"],
  ["Ctrl + click", "Add or remove a selection"],
  ["Ctrl + A", "Select all filtered traces"],
  ["←  →", "Move between Tracer tabs"],
  ["Esc", "Close a plot or cancel a drag"],
  ["Ctrl + R", "Refresh the current analysis"],
  ["Ctrl + ,", "Open all analysis options"],
  ["Ctrl + J", "Inspect or replay a CLI request"],
  ["Ctrl + N", "New project"],
  ["Ctrl + O", "Open project"],
  ["Ctrl + S", "Save project as"],
  ["?", "Workspace guide"],
]
export function Guide() {
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v) update({ modal: null })
      }}
    >
      <DialogContent className="wide-modal">
        <DialogHeader>
          <DialogTitle>{t("help")}</DialogTitle>
          <DialogDescription>
            Click the Sophy logo for Home. Expand the sidebar to see tool names. Check file types and chain
            order before importing. Keep paired logs and trees in the same order.
          </DialogDescription>
        </DialogHeader>
        <div className="guide">
          <div>
            <h3>LogCombiner</h3>
            <p>
              Choose Log Files or Tree Files. Check the files to include and edit Burn-in in each row.
              Shift-click file names and use Fill down to copy the first selected row’s burn-in. Choose a
              resampling interval and output file, then Run to review the export.
            </p>
            <h3>Tracer</h3>
            <p>
              Select chains in Trace Files or choose Combined. Click a Burn-in value to edit a single chain.
              Choose Custom or per chain… for sample or state cutoffs. In Traces, drag across parameter names
              and release to update the analysis. Estimates opens first. Use Detail for more statistics.
            </p>
            <p>
              Compare distributions in Marginal Density. Select two or more parameters for Joint-Marginal. In
              Trace, overlay chains or view separate rows. Drag over states to zoom and double-click to reset.
              Advanced opens Diagnostics and Distributions.
            </p>
            <h3>TreeAnnotator</h3>
            <p>
              Set the posterior probability limit, target tree type and node heights. User target tree
              requires a target file separate from the posterior trees. For a known fixed topology, enable
              Fixed topology under Advanced to verify it during processing.
            </p>
            <h3>LogAnalyzer</h3>
            <p>
              Choose a full report, a BEAST X short report or one line per file. Select parameters to narrow
              the output. Advanced includes options for combined and independent reports.
            </p>
            <h3>Live Monitor</h3>
            <p>
              Use Pause updates to freeze the display while sampling continues. Add task pins up to two
              additional monitors. Details opens chain status and history options.
            </p>
          </div>
          <div>
            <h3>{t("keyboard")}</h3>
            {keys.map(([key, label]) => (
              <div key={key} className="row">
                <kbd>{key}</kbd>
                <span>{label}</span>
              </div>
            ))}
            <p>On macOS, Command also works for Ctrl shortcuts.</p>
            <h3>Layout</h3>
            <p>
              Drag a divider or focus it and use the arrow keys. Open View settings and choose Reset layout to
              restore panel sizes.
            </p>
            <h3>Reading results</h3>
            <p>
              A dash marks an unavailable value. Check Methods and diagnostics for warnings. Plots show
              bounded previews. Export JSON for full-precision results.
            </p>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  )
}
