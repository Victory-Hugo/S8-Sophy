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
import { isRow, type Options, type Task } from "@/lib/engine"
import { outputSpecs, setField, title } from "@/lib/options"
import { get, retry, run, stop, update, useApp } from "@/lib/store"
import { useTask } from "@/lib/hooks"

const extensions: Options = {
  pdf: "pdf",
  svg: "svg",
  "tree-summary": "json",
  "tree-output": "tree",
  "snapshot-config": "json",
}
function suggested(t: Task, format: Task["format"], preview: boolean) {
  if (t.action === "combine" && !preview) return t.options.trees ? "merged.trees" : "merged.log"
  const ext = format === "native" ? (t.action === "annotate" ? "tree" : "txt") : format
  return t.action + "." + ext
}
function close() {
  update({ modal: null })
}

export function ExportDialog() {
  const task = useTask()!
  const { catalog, host, pending, job, mode, result, error } = useApp()
  const [frame] = useState(() =>
    mode === "watch" && job && isRow(result?.data) && typeof result.data.generation === "number"
      ? { id: job.id, generation: result.data.generation }
      : undefined,
  )
  const [pinned] = useState(() =>
    task.options.workspace === "true" && job?.status === "ready" && !get().publication ? job.id : undefined,
  )
  const initialOutput = ["combine", "annotate", "analyse"].includes(task.action)
    ? get().w.toolOutput
    : undefined
  const [format, setFormat] = useState<Task["format"]>(
    task.action === "combine"
      ? "native"
      : !initialOutput
        ? "json"
        : task.action === "analyse" && (task.options.combined === "true" || task.options.fields)
          ? "tsv"
          : "native",
  )
  const [output, setOutput] = useState(initialOutput ?? "")
  const [preview, setPreview] = useState(false)
  const [paths, setPaths] = useState<Options>({})
  const [started, setStarted] = useState(false)
  const exporting = pending && mode === "export"
  const written = started && mode === "export" && job?.status === "written"
  const specs = outputSpecs(catalog!, task.action)
  const combine = task.action === "combine"
  const monitor = task.action === "monitor"
  const current = !!frame && monitor
  const progress = job?.progress
  const invalid =
    ((current || pinned != null) && started) || (!output && (current || Object.keys(paths).length === 0))
  function submit() {
    const tx: Task = { ...task, format, output: output || null, options: { ...task.options, ...paths } }
    if (combine && preview) tx.options.preview = "true"
    if (monitor && !current && tx.options.snapshots) tx.options.follow = "true"
    setStarted(true)
    if (current) {
      run(tx, "export", { ...frame, output })
    } else if (pinned != null) run(tx, "export", { id: pinned, extras: paths })
    else run(tx, "export")
  }
  function finish() {
    if (exporting) return
    close()
    if (started && (pinned != null || monitor || !get().result || (get().result?.pages ?? 0) > 1)) retry()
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
            <div className="field">
              <span>{current ? "Snapshot" : "Primary output"}</span>
              <PathField
                label="Primary output"
                output
                suggested={suggested(task, format, preview)}
                value={output}
                set={setOutput}
              />
            </div>
            {specs.length > 0 && !current && (
              <>
                <div className="section-title">Additional outputs</div>
                {specs.map((s) => (
                  <div key={s.name} className="field" data-option={s.name} title={s.help}>
                    <span>{title(s.name)}</span>
                    <PathField
                      label={title(s.name)}
                      output
                      value={paths[s.name] ?? ""}
                      suggested={s.name + "." + (extensions[s.name] || "tsv")}
                      set={(v) => setPaths((d) => setField(d, s.name, v))}
                    />
                  </div>
                ))}
                <p className="hint">
                  Choose any one or more paths. Leave other fields empty. Append .gz for compressed output.
                </p>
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
