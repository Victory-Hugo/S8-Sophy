import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog"
import { t } from "@/lib/i18n"
import { update } from "@/lib/store"

const keys = [
  ["Ctrl + I", "Add files for review"],
  ["Ctrl + F", "Search parameters"],
  ["↑  ↓", "Move between parameters"],
  ["Enter", "Select a parameter"],
  ["Shift + Enter", "Toggle a parameter checkbox"],
  ["←  →", "Inspect chart points"],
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
            Review the file types and chain order before importing. Keep tree files in the same order as their
            logs.
          </DialogDescription>
        </DialogHeader>
        <div className="guide">
          <div>
            <h3>Trace analysis</h3>
            <p>
              Select a parameter to compare chains. Use All chains to isolate one. Hover over a trace or
              Detail row to highlight its density curve.
            </p>
            <p>
              A burn-in preset replaces individual settings on enabled chains. Select Custom or per chain to
              adjust one file. Open Detail for estimates and Sampling for retained states.
            </p>
            <p>
              Drag a divider or focus it and use the arrow keys. Double-click or press Enter to reset it.
              Reset layout in View settings restores all three.
            </p>
            <h3>Live monitor</h3>
            <p>
              Pause updates freezes the displayed snapshot while sampling continues. Add task pins up to two
              additional monitors. For the current project, Details opens chain status and history options.
              View traces returns to log traces.
            </p>
            <h3>Reading results</h3>
            <p>
              A dash marks an unavailable value. Check Methods and diagnostics for warnings. Plots show
              bounded previews. Export JSON for full-precision results.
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
          </div>
        </div>
      </DialogContent>
    </Dialog>
  )
}
