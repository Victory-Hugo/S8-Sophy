import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog"
import { t } from "@/lib/i18n"
import { update } from "@/lib/store"

const keys = [
  ["Ctrl + I", "Add posterior files"],
  ["Ctrl + F", "Search parameters"],
  ["↑  ↓", "Move between parameters"],
  ["Enter", "Select a parameter"],
  ["Shift + Enter", "Extend selection"],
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
            Import one file per chain. Keep matching tree files in the same order as their logs.
          </DialogDescription>
        </DialogHeader>
        <div className="guide">
          <div>
            <h3>Reading results</h3>
            <p>
              Click a parameter name to plot it. Use its checkbox to compare multiple parameters. Chain
              numbers follow the enabled file order.
            </p>
            <p>
              Adjust burn-in globally or beside a file. Use the slider below the chart to zoom. Click a legend
              item to hide its series.
            </p>
            <p>
              Hover over a cell for its full value or open the row to inspect exact fields. A dash means the
              result is unavailable. Check warnings and diagnostic details.
            </p>
            <p>
              The interactive view uses bounded previews. The publication view and Export use the original
              Rust calculations.
            </p>
            <p>
              Type a page number and press Enter to jump through large results. Pin tree nodes from different
              pages to compare them within one analysis.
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
            <p>On macOS, use Command instead of Ctrl.</p>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  )
}
