import { useState } from "react"
import { Check, ClipboardCopy, Download, LoaderCircle } from "lucide-react"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog"
import { Button } from "./ui/button"
import { readRequest, taskJson } from "@/lib/request"
import { Field, Pager } from "./Common"
import { DialogError, PathField } from "./Options"
import { isRow, type Task } from "@/lib/engine"
import { chooseOutput, exportPaths, initialFormat, selectedOutputs } from "@/lib/exportPaths"
import { outputSpecs, title } from "@/lib/options"
import { get, retry, run, showPreview, stop, update, useApp } from "@/lib/store"
import { useTask } from "@/lib/hooks"
import { figureForExport } from "@/lib/figureView"

function close() {
  update({ modal: null })
}

export function ExportDialog() {
  const task = useTask()!
  const { catalog, host, pending, job, mode, result, error, w } = useApp()
  const [view] = useState(() => figureForExport(w, task, get().publication))
  const [source] = useState(() => ({ key: get().previewKey, stable: get().snapshotKey }))
  const [frame] = useState(() =>
    mode === "watch" && job && isRow(result?.data) && typeof result.data.generation === "number"
      ? { id: job.id, generation: result.data.generation }
      : undefined,
  )
  const [pinned] = useState(() =>
    task.options.workspace === "true" && job?.status === "ready" && !get().publication ? job.id : undefined,
  )
  const initialOutput = ["combine", "annotate", "analyse"].includes(task.action) ? w.toolOutput : undefined
  const [format, setFormat] = useState(() => initialFormat(task, initialOutput))
  const [preview, setPreview] = useState(false)
  const [started, setStarted] = useState(false)
  const exporting = pending && mode === "export"
  const written = started && mode === "export" && job?.status === "written"
  const specs = outputSpecs(catalog!, task.action)
  const combine = task.action === "combine"
  const monitor = task.action === "monitor"
  const current = !!frame && monitor
  const tab = w.screen === "Traces" ? (w.tracerTab ?? "estimates") : undefined
  const { defaults, hint } = exportPaths(task, format, current ? [] : specs, preview, tab)
  const [choices, setChoices] = useState(() =>
    chooseOutput({ checked: {}, edits: {} }, "primary", initialOutput || current),
  )
  const { output, paths } = selectedOutputs(defaults, choices)
  const figure = !!(paths.svg || paths.pdf)
  const progress = job?.progress
  const invalid =
    (figure && view.empty) ||
    ((current || pinned != null) && started) ||
    (!output && (current || Object.keys(paths).length === 0))
  function outputField(name: string, label: string, help?: string) {
    function choose(value: string | boolean) {
      setChoices((state) => chooseOutput(state, name, value))
    }
    return (
      <div key={name} className="field" data-option={name === "primary" ? undefined : name} title={help}>
        <label className="row">
          <input
            type="checkbox"
            aria-label={"Write " + label}
            checked={!!choices.checked[name]}
            onChange={(event) => choose(event.target.checked)}
          />
          {current ? "Snapshot" : label}
        </label>
        <PathField
          label={label}
          output
          suggested={defaults[name]}
          value={choices.edits[name] ?? defaults[name]}
          set={choose}
        />
      </div>
    )
  }
  function submit() {
    const extras = figure ? { ...view.options, ...paths } : paths
    const tx: Task = { ...task, format, output: output || null, options: { ...task.options, ...extras } }
    if (combine && preview) tx.options.preview = "true"
    if (monitor && !current && tx.options.snapshots) tx.options.follow = "true"
    setStarted(true)
    if (current) {
      run(tx, "export", { ...frame, output })
    } else if (pinned != null) run(tx, "export", { id: pinned, extras })
    else run(tx, "export")
  }
  function finish() {
    if (exporting) return
    close()
    if (!started) return
    // Export jobs have status "written", not a readable page. Restore the
    // cached display so another export or style edit can start immediately.
    if (
      pinned == null &&
      !monitor &&
      source.key &&
      source.stable &&
      get().result?.pages === 1 &&
      showPreview(source.key, source.stable)
    ) {
      if (written) update({ notice: "Export complete" })
    } else retry()
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) finish()
      }}
    >
      <DialogContent className="wide-modal" showCloseButton={!exporting}>
        <DialogHeader>
          <DialogTitle>Export {task.action} results</DialogTitle>
          <DialogDescription>
            {host ? "Writes to " + host + ". " : "Writes locally. "}
            Existing files are protected. Statistics and scientific figures are produced by Rust.
          </DialogDescription>
        </DialogHeader>
        {exporting ? (
          <div className="row">
            <LoaderCircle className="animate-spin" size={18} />
            {progress?.stage || "Exporting"} {progress && progress.done}
            {progress?.total ? " / " + progress.total : ""}
          </div>
        ) : written ? (
          <div className="stack">
            <p className="row">
              <Check className="accent" size={16} />
              Export complete
            </p>
            {[output, ...Object.values(paths)].filter(Boolean).map((v) => (
              <code key={v} className="wrap">
                {v}
              </code>
            ))}
          </div>
        ) : (
          <div className="output-list">
            <p className="hint">{hint} Only checked files are written. Editing a path checks it.</p>
            {figure && view.empty && (
              <p role="alert">Show at least one series in the legend to export a figure.</p>
            )}
            {figure && view.options["plot-layout"] === "parameter" && (
              <p className="hint">Separate scales · one square plot per parameter.</p>
            )}
            {pinned != null && (
              <p className="hint">
                {started
                  ? "Close to refresh this snapshot before retrying."
                  : "JSON saves the exact trace snapshot. Figures and other formats require unchanged inputs."}
              </p>
            )}
            {current && (
              <p className="hint">
                {started
                  ? "Close this dialog to restart monitoring and select a new snapshot."
                  : "Save generation " +
                    frame.generation +
                    " and its exact chain cutoffs to JSON. Monitoring restarts after export."}
              </p>
            )}
            {combine && (
              <label className="row">
                <input
                  type="checkbox"
                  data-option="preview"
                  checked={preview}
                  onChange={(e) => {
                    setPreview(e.target.checked)
                    setFormat(e.target.checked ? "json" : "native")
                  }}
                />
                Export the selection report instead of merged samples
              </label>
            )}
            {!current && (!combine || preview) && (
              <Field label="Primary format">
                <select
                  aria-label="Primary format"
                  value={format}
                  onChange={(e) => setFormat(e.target.value as Task["format"])}
                >
                  <option value="json">JSON</option>
                  <option value="tsv">Tab-separated table</option>
                  {!monitor && !combine && (
                    <option value="native">
                      {task.action === "annotate" ? "Annotated NEXUS tree" : "Native report"}
                    </option>
                  )}
                </select>
              </Field>
            )}
            {outputField("primary", "Primary output")}
            {specs.length > 0 && !current && (
              <>
                <div className="section-title">Additional outputs</div>
                {specs.map((s) => outputField(s.name, title(s.name), s.help))}
                <p className="hint">Append .gz for compressed output.</p>
              </>
            )}
          </div>
        )}
        <DialogError message={started ? error : ""} />
        <DialogFooter>
          {exporting ? (
            <Button variant="outline" onClick={() => stop(false)}>
              Cancel export
            </Button>
          ) : written ? (
            <Button onClick={finish}>Done</Button>
          ) : (
            <>
              <Button variant="outline" onClick={finish}>
                Cancel
              </Button>
              <Button disabled={invalid} onClick={submit}>
                <Download />
                Write files
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
export function CommandDialog() {
  const task = useTask()!
  const { w, result, manual, pending, error, catalog, host, job } = useApp()
  const [copy, setCopy] = useState("")
  const t = { ...task, options: { ...task.options } }
  if (t.action === "combine") t.options.preview = "true"
  if (t.action === "monitor" && w.follow) {
    if (isRow(result?.data) && Array.isArray(result.data.cutoffs)) {
      t.options.cutoffs = JSON.stringify(result.data.cutoffs)
      delete t.options.follow
      delete t.options.snapshots
    } else t.options.follow = "true"
  }
  if (t.options.panel || t.action === "demography") t.options["preview-width"] ??= "1200"
  const [original] = useState(() => taskJson(t))
  const [source, setSource] = useState(original)
  const [parseError, setParseError] = useState("")
  const [view, setView] = useState(false)
  function submit() {
    try {
      const next = readRequest(source, catalog!)
      update({ manual: next, error: "", result: undefined, notice: "", job: undefined })
      setParseError("")
      setView(true)
    } catch (err) {
      setParseError(String(err))
    }
  }
  function finish() {
    if (manual) {
      stop()
      update({ manual: undefined, error: "", notice: "" })
    }
    close()
  }
  async function copyText() {
    try {
      await navigator.clipboard.writeText(source)
      setCopy("Copied to clipboard")
    } catch {
      setCopy("Select and copy the text directly.")
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v) finish()
      }}
    >
      <DialogContent className="wide-modal">
        <DialogHeader>
          <DialogTitle>CLI request</DialogTitle>
          <DialogDescription>
            Preview the current request or paste a saved JSON config. Runs {host ? "on " + host : "locally"}{" "}
            in read-only mode. File outputs and continuous monitoring are disabled for previews.
          </DialogDescription>
        </DialogHeader>
        {view ? (
          <>
            <div className="row">
              <span className="hint">
                {pending ? job?.progress?.stage || "Starting" : job?.status || "Preparing"}
              </span>
              <div className="spacer" />
              <Pager />
            </div>
            <pre data-testid="request-result" className="source-code detail">
              {result && (result.text ?? JSON.stringify(result.data, null, 2))}
            </pre>
            <DialogError message={error} />
          </>
        ) : (
          <>
            {source === original && <code>sophy {t.action} --config task.json</code>}
            <textarea
              aria-label="CLI request"
              data-testid="request-json"
              rows={15}
              spellCheck={false}
              value={source}
              onChange={(e) => {
                setSource(e.target.value)
                setCopy("")
                setParseError("")
              }}
            />
            <DialogError message={parseError} />
          </>
        )}
        <DialogFooter>
          {view ? (
            <>
              {pending && (
                <Button variant="outline" onClick={() => stop()}>
                  Cancel preview
                </Button>
              )}
              <Button variant="outline" onClick={() => setView(false)}>
                Edit request
              </Button>
            </>
          ) : (
            <>
              <span className="hint mr-auto">{copy}</span>
              <Button variant="outline" onClick={copyText}>
                <ClipboardCopy />
                Copy JSON
              </Button>
              {source !== original && (
                <Button variant="outline" onClick={() => setSource(original)}>
                  Reset
                </Button>
              )}
              <Button variant="outline" onClick={submit}>
                Preview request
              </Button>
            </>
          )}
          <Button onClick={finish}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
