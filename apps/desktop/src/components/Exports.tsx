import {useState} from "react"
import {Check, ClipboardCopy, Download, LoaderCircle} from "lucide-react"
import {Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle} from "./ui/dialog"
import {Button} from "./ui/button"
import {Field} from "./Common"
import {DialogError, PathField} from "./Options"
import {isRow, type Options, type Task} from "@/lib/engine"
import {outputSpecs, setField, title} from "@/lib/options"
import {get, retry, run, stop, update, useApp} from "@/lib/store"
import {useTask} from "@/lib/hooks"

const extensions: Options = {
  pdf: "pdf", svg: "svg", "tree-summary": "json", "tree-output": "tree", "snapshot-config": "json",
}
function suggested(t: Task, format: Task["format"], preview: boolean) {
  if (t.action === "combine" && !preview) return t.options.trees ? "merged.trees" : "merged.log"
  const ext = format === "native" ? t.action === "annotate" ? "tree" : "txt" : format
  return t.action + "." + ext
}
function close() { update({modal: null}) }

export function ExportDialog() {
  const task = useTask()!
  const {catalog, host, pending, job, mode, result, error} = useApp()
  const live = job?.status === "watching" && isRow(result?.data) && typeof result.data.generation === "number"
  const [format, setFormat] = useState<Task["format"]>(task.action === "combine" ? "native" : "json")
  const [output, setOutput] = useState("")
  const [preview, setPreview] = useState(false)
  const [paths, setPaths] = useState<Options>({})
  const [started, setStarted] = useState(false)
  const exporting = pending && mode === "export"
  const written = started && mode === "export" && job?.status === "written"
  const specs = outputSpecs(catalog!, task.action)
  const combine = task.action === "combine"
  const monitor = task.action === "monitor"
  const current = live && monitor
  const progress = job?.progress
  const invalid = !output && (current || Object.keys(paths).length === 0)
  function submit() {
    const tx: Task = {...task, format, output: output || null, options: {...task.options, ...paths}}
    if (combine && preview) tx.options.preview = "true"
    if (monitor && !current && tx.options.snapshots) tx.options.follow = "true"
    setStarted(true)
    if (current && isRow(result.data)) {
      run(tx, "export", {id: job.id, output, generation: Number(result.data.generation)})
    } else run(tx, "export")
  }
  function finish() {
    if (exporting) return
    close()
    if (started && (monitor || (get().result?.pages ?? 0) > 1)) retry()
  }
  return <Dialog open onOpenChange={open => {if (!open) finish()}}>
    <DialogContent className="wide-modal" showCloseButton={!exporting}>
      <DialogHeader>
        <DialogTitle>Export {task.action} results</DialogTitle>
        <DialogDescription>{host ? "Writes to " + host + ". " : "Writes locally. "}
          Existing files are protected. Statistics and scientific figures are produced by Rust.</DialogDescription>
      </DialogHeader>
      {exporting ? <div className="row"><LoaderCircle className="animate-spin" size={18}/>
        {progress?.stage || "Exporting"} {progress && progress.done}{progress?.total ? " / " + progress.total : ""}
      </div> : written ? <div className="stack">
        <p className="row"><Check className="accent" size={16}/>Export complete</p>
        {[output, ...Object.values(paths)].filter(Boolean).map(v => <code key={v} className="wrap">{v}</code>)}
      </div> : <div className="output-list">
        {current && <p className="hint">Save the displayed generation and its exact chain cutoffs to JSON. Monitoring restarts when this dialog closes.</p>}
        {combine && <label className="row"><input type="checkbox" checked={preview}
          onChange={e => {setPreview(e.target.checked); setFormat(e.target.checked ? "json" : "native")}}/>
          Export the selection report instead of merged samples</label>}
        {!current && (!combine || preview) && <Field label="Primary format">
          <select aria-label="Primary format" value={format} onChange={e => setFormat(e.target.value as Task["format"])}>
            <option value="json">JSON</option><option value="tsv">Tab-separated table</option>
            {!monitor && !combine && <option value="native">{task.action === "annotate" ? "Annotated NEXUS tree" : "Native report"}</option>}
          </select>
        </Field>}
        <div className="field"><span>{current ? "Snapshot" : "Primary output"}</span>
          <PathField label="Primary output" output suggested={suggested(task, format, preview)} value={output} set={setOutput}/>
        </div>
        {specs.length > 0 && !current && <>
          <div className="section-title">Additional outputs</div>
          {specs.map(s => <div key={s.name} className="field" title={s.help}>
            <span>{title(s.name)}</span>
            <PathField label={title(s.name)} output value={paths[s.name] ?? ""}
              suggested={s.name + "." + (extensions[s.name] || "tsv")}
              set={v => setPaths(d => setField(d, s.name, v))}/>
          </div>)}
          <p className="hint">Choose any one or more paths. Leave other fields empty. Append .gz for compressed output.</p>
        </>}
      </div>}
      <DialogError message={started ? error : ""}/>
      <DialogFooter>
        {exporting ? <Button variant="outline" onClick={() => stop(false)}>Cancel export</Button>
          : written ? <Button onClick={finish}>Done</Button> : <>
            <Button variant="outline" onClick={finish}>Cancel</Button>
            <Button disabled={invalid} onClick={submit}><Download/>Write files</Button>
          </>}
      </DialogFooter>
    </DialogContent>
  </Dialog>
}
export function taskJson(task: Task) {
  // The RPC accepts strings for i128 anchors that cannot be represented safely
  // by JavaScript numbers. A CLI config carries the exact numeric literal.
  return JSON.stringify(task, null, 2).replace(/^( +"states": )"(-?\d+)"$/gm, "$1$2")
}
export function CommandDialog() {
  const task = useTask()!
  const {w, result} = useApp()
  const [copy, setCopy] = useState("")
  const t = {...task, options: {...task.options}}
  if (t.action === "combine") t.options.preview = "true"
  if (t.action === "monitor" && w.follow) {
    if (isRow(result?.data) && Array.isArray(result.data.cutoffs)) {
      t.options.cutoffs = JSON.stringify(result.data.cutoffs)
      delete t.options.follow
      delete t.options.snapshots
    } else t.options.follow = "true"
  }
  if (t.options.panel || t.action === "demography") t.options["preview-width"] ??= "1200"
  const json = taskJson(t)
  async function copyText() {
    try {
      await navigator.clipboard.writeText(json)
      setCopy("Copied to clipboard")
    } catch {setCopy("Select and copy the text directly.")}
  }
  return <Dialog open onOpenChange={v => {if (!v) close()}}>
    <DialogContent className="wide-modal">
      <DialogHeader>
        <DialogTitle>Reproduce in the CLI</DialogTitle>
        <DialogDescription>Save this request as task.json on the compute host and run the command below. The request includes input paths.</DialogDescription>
      </DialogHeader>
      <code>sophy {t.action} --config task.json</code>
      <textarea aria-label="CLI request" rows={15} value={json} readOnly onFocus={e => e.target.select()}/>
      <DialogFooter>
        <span className="hint mr-auto">{copy}</span>
        <Button variant="outline" onClick={copyText}><ClipboardCopy/>Copy JSON</Button>
        <Button onClick={close}>Done</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
}
