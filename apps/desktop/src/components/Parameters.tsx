import { useState, type KeyboardEvent } from "react"
import { Check, Search, X } from "lucide-react"
import { Input } from "./ui/input"
import { change, useApp } from "@/lib/store"
import { useColumns } from "@/lib/hooks"
import { t } from "@/lib/i18n"
import { number } from "@/lib/format"
import { IconButton, Stepper } from "./Common"

export function Parameters() {
  const [search, setSearch] = useState("")
  const [offset, setOffset] = useState(0)
  const { names, total, pageSize, delphy } = useColumns(search, offset)
  const selected = useApp((s) => s.w.selected)
  const [manual, setManual] = useState("")
  function keydown(e: KeyboardEvent<HTMLElement>) {
    if (e.target instanceof HTMLTextAreaElement) return
    if (e.key === "Escape" && search) {
      filter("")
      return
    }
    const list = [...e.currentTarget.querySelectorAll<HTMLButtonElement>(".param-name")]
    const index = list.findIndex((button) => button === e.target)
    if (e.key === "Enter" && (index >= 0 || e.target instanceof HTMLInputElement)) {
      e.preventDefault()
      if (names.length) choose(names[Math.max(index, 0)], e.shiftKey)
      return
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return
    e.preventDefault()
    const next = e.key === "ArrowDown" ? index + 1 : index < 0 ? list.length - 1 : index - 1
    list[next]?.focus()
  }
  function filter(text: string) {
    setOffset(0)
    setSearch(text)
  }
  function choose(name: string, multiple: boolean) {
    const next = !multiple
      ? [name]
      : selected.includes(name)
        ? selected.filter((s) => s !== name)
        : [...selected, name]
    if (next.length) change({ selected: next })
  }
  return (
    <aside className="parameters" aria-label="Parameter list" onKeyDown={keydown}>
      <div className="section-title">
        {t("parameters")} <span className="subtle">{number.format(total)}</span>
      </div>
      <div className="search">
        <Search size={14} />
        <Input
          type="search"
          placeholder={t("search")}
          aria-label={t("search")}
          value={search}
          onChange={(e) => filter(e.target.value)}
        />
        {search && (
          <IconButton label="Clear filter" size="icon-xs" onClick={() => filter("")}>
            <X />
          </IconButton>
        )}
      </div>
      <div className="param-list" data-testid="parameters">
        {names.map((name) => (
          <div key={name} className="param-row" data-selected={selected.includes(name)}>
            <button
              className="tick"
              role="checkbox"
              aria-label={"Include " + name}
              aria-checked={selected.includes(name)}
              onClick={() => choose(name, true)}
            >
              {selected.includes(name) && <Check size={12} strokeWidth={3} />}
            </button>
            <button
              className="param-name"
              title={name}
              onClick={(e) => choose(name, e.shiftKey || e.metaKey || e.ctrlKey)}
            >
              {name}
            </button>
          </div>
        ))}
        {names.length === 0 && search && <p className="hint">No matching parameters</p>}
        {names.length === 0 && !search && (
          <form
            className="manual-columns"
            onSubmit={(e) => {
              e.preventDefault()
              const params = manual.split(/\r?\n/).filter(Boolean)
              if (params.length) change({ selected: params })
            }}
          >
            <label className="stack">
              Enter parameter names
              <textarea
                rows={4}
                value={manual}
                onChange={(e) => setManual(e.target.value)}
                placeholder="One per line"
              />
            </label>
            <button className="link" type="submit">
              Apply names
            </button>
          </form>
        )}
      </div>
      <Stepper
        page={Math.floor(offset / pageSize)}
        pages={Math.ceil(total / pageSize)}
        setPage={(p) => setOffset(p * pageSize)}
      />
      {delphy && (
        <span className="detected" title="Recognised from the first active log header">
          Delphy log
        </span>
      )}
      <div className="rail-footer">
        <span>{selected.length} selected</span>
        {selected.length > 1 && (
          <button className="link" onClick={() => change({ selected: [selected[0]] })}>
            Keep first
          </button>
        )}
      </div>
    </aside>
  )
}
