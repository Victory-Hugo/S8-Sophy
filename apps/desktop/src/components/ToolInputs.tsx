import { memo, useCallback, useMemo, useRef, useState, type KeyboardEvent } from "react"
import { ArrowDown, ArrowUp, FolderOpen, ListPlus, Minus, Plus, RefreshCw } from "lucide-react"
import { chooseFiles } from "@/lib/hooks"
import { change, editSource, get, retry, update, useApp } from "@/lib/store"
import { fileName, type Kind, type Source } from "@/lib/workspace"
import type { Burnin } from "@/lib/engine"
import { Burn, chooseDirectory } from "./Inspector"
import { fillBurnin, orderedSources, removeSources, selectionRange } from "./ToolModel"

interface RowProps {
  source: Source
  group: Kind
  index: number
  selected: boolean
  duplicate: boolean
  inherited: Burnin | null
  select: (index: number, extend: boolean, toggle: boolean) => void
}

const InputFile = memo(function InputFile({
  source,
  index,
  group,
  selected,
  duplicate,
  inherited,
  select,
}: RowProps) {
  const name = fileName(source.path)
  return (
    <tr data-selected={selected} data-enabled={source.enabled}>
      <td>
        <div className="tool-file">
          <input
            type="checkbox"
            checked={source.enabled}
            aria-label={"Include " + name}
            title={source.enabled ? "Exclude this file" : "Include this file"}
            onChange={(e) => editSource(group, index, { enabled: e.target.checked })}
          />
          <button
            data-file={index}
            aria-pressed={selected}
            title={source.path}
            onClick={(e) => select(index, e.shiftKey, e.ctrlKey || e.metaKey)}
          >
            <span className="sp-ellipsis">
              <bdi>{name}</bdi>
            </span>
            {duplicate && <small>{source.path}</small>}
          </button>
        </div>
      </td>
      <td>
        <Burn
          compact
          chain
          inherited={inherited}
          value={source.burnin ?? null}
          set={(b) => editSource(group, index, { burnin: b ?? undefined })}
        />
      </td>
    </tr>
  )
})

export const ToolInputs = memo(function ToolInputs({ group }: { group: Kind }) {
  const items = useApp((s) => s.w[group])
  const inherited = useApp((s) => s.w.burnin)
  const remote = useApp((s) => !!s.host)
  const screen = useApp((s) => s.w.screen)
  const directory = screen === "Combine" ? "discover" : screen === "Estimates" ? "recursive" : ""
  const [marked, setMarked] = useState(() => new Set<string>())
  const anchor = useRef("")
  const selected = useMemo(
    () => new Set(items.map((s) => s.path).filter((p) => marked.has(p))),
    [marked, items],
  )
  const enabled = items.filter((s) => s.enabled).length
  const index = selected.size === 1 ? items.findIndex((item) => selected.has(item.path)) : -1
  const names = useMemo(() => {
    const counts = new Map<string, number>()
    for (const item of items) {
      const name = fileName(item.path)
      counts.set(name, (counts.get(name) ?? 0) + 1)
    }
    return counts
  }, [items])

  const select = useCallback(
    (i: number, extend: boolean, toggle: boolean) => {
      const path = items[i].path
      if (extend && anchor.current) setMarked(new Set(selectionRange(items, anchor.current, i)))
      else {
        anchor.current = path
        setMarked((old) => {
          if (!toggle) return new Set([path])
          const next = new Set(old)
          if (next.has(path)) next.delete(path)
          else next.add(path)
          return next
        })
      }
    },
    [items],
  )

  function remove() {
    if (!selected.size) return
    change(removeSources(get().w, group, selected))
    update({ error: "" })
    anchor.current = ""
    setMarked(new Set())
  }

  function keyDown(event: KeyboardEvent<HTMLTableElement>) {
    const target = event.target
    if (!(target instanceof HTMLButtonElement) || target.dataset.file === undefined) return
    const i = Number(target.dataset.file)
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
      event.preventDefault()
      anchor.current = items[i].path
      setMarked(new Set(items.map((s) => s.path)))
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault()
      const next = i + (event.key === "ArrowUp" ? -1 : 1)
      if (next < 0 || next >= items.length) return
      if (!anchor.current) anchor.current = items[i].path
      select(next, event.shiftKey, false)
      event.currentTarget.querySelector<HTMLButtonElement>('[data-file="' + next + '"]')?.focus()
    } else if (event.key === "Delete") {
      event.preventDefault()
      remove()
    }
  }

  return (
    <section className="tool-inputs">
      <div className="sp-row sp-between">
        <h2>{screen === "Trees" ? "Input tree files" : "Input files"}</h2>
        <span className="sp-muted">
          {enabled} of {items.length} included
        </span>
      </div>
      <div className="tool-file-list">
        <table aria-label="Input files" aria-describedby="tool-selection-help" onKeyDown={keyDown}>
          <caption className="sp-a11y" id="tool-selection-help">
            Use checkboxes to include files. Select names with Shift or Ctrl to edit multiple files. On macOS,
            use Command.
          </caption>
          <thead>
            <tr>
              <th scope="col">File</th>
              <th scope="col">Burn-in</th>
            </tr>
          </thead>
          <tbody>
            {items.map((source, i) => (
              <InputFile
                key={source.path}
                group={group}
                source={source}
                index={i}
                selected={selected.has(source.path)}
                duplicate={(names.get(fileName(source.path)) ?? 0) > 1}
                inherited={inherited}
                select={select}
              />
            ))}
          </tbody>
        </table>
        {!items.length && (
          <button className="tool-drop" onClick={() => void chooseFiles(group)}>
            <FolderOpen className="sp-icon" />
            {remote
              ? "Enter server paths"
              : group === "logs"
                ? "Drop log files here or browse"
                : "Drop tree files here or browse"}
          </button>
        )}
      </div>
      <div className="tool-file-actions">
        <button
          className="sp-btn"
          title={remote ? "Add server paths" : "Choose files"}
          aria-label={group === "logs" ? "Add log chains" : "Add tree files"}
          onClick={() => void chooseFiles(group)}
        >
          <Plus className="sp-icon" />
          Add
        </button>
        <button
          className="sp-icon-btn"
          title="Remove selected files"
          aria-label="Remove selected files"
          disabled={!selected.size}
          onClick={remove}
        >
          <Minus className="sp-icon" />
        </button>
        {screen === "Combine" && (
          <button
            className="sp-btn"
            disabled={selected.size < 2}
            title="Select file names with Shift or Ctrl. Copy burn-in from the first selected file."
            onClick={() => change({ [group]: fillBurnin(items, selected) })}
          >
            Fill down
          </button>
        )}
        <div className="spacer" />
        {[-1, 1].map((delta) => {
          const Icon = delta < 0 ? ArrowUp : ArrowDown
          const label = delta < 0 ? "Move earlier" : "Move later"
          return (
            <button
              key={delta}
              className="sp-icon-btn"
              title={label}
              aria-label={label}
              disabled={index < 0 || index + delta < 0 || index + delta >= items.length}
              onClick={() => change({ [group]: orderedSources(items, index, delta) })}
            >
              <Icon className="sp-icon" />
            </button>
          )
        })}
        <button
          className="sp-icon-btn"
          title="Reload inputs"
          aria-label="Reload inputs"
          disabled={!enabled}
          onClick={retry}
        >
          <RefreshCw className="sp-icon" />
        </button>
        {directory && !remote && (
          <button
            className="sp-icon-btn"
            title="Add directory"
            aria-label="Add directory"
            onClick={() => void chooseDirectory(group, directory)}
          >
            <FolderOpen className="sp-icon" />
          </button>
        )}
        {!remote && (
          <button
            className="sp-icon-btn"
            title="Enter file paths"
            aria-label="Enter file paths"
            onClick={() => update({ modal: "paths", forcedKind: group })}
          >
            <ListPlus className="sp-icon" />
          </button>
        )}
      </div>
    </section>
  )
})
