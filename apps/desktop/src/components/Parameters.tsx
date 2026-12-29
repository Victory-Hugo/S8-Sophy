import { useEffect, useRef, useState, type KeyboardEvent } from "react"
import { Check, Search, X } from "lucide-react"
import { Input } from "./ui/input"
import { change, useApp, useToolView } from "@/lib/store"
import { action, amendOption } from "@/lib/workspace"
import { useColumns } from "@/lib/hooks"
import { ColumnStatus } from "./ColumnStatus"
import { t } from "@/lib/i18n"
import { number } from "@/lib/format"
import { IconButton, Stepper } from "./Common"

export function Parameters() {
  const [search, setSearch] = useToolView("parameterSearch", "")
  const [offset, setOffset] = useToolView("parameterOffset", 0)
  const query = useColumns(search, offset)
  const { names, total, pageSize, delphy, loading, token, status } = query
  const queued = useRef<{ token: symbol; multiple: boolean } | null>(null)
  const w = useApp((s) => s.w)
  const tag = w.options[action(w)]?.tag
  const all = w.screen === "Estimates" && w.useAll
  const selected = all || tag ? [] : w.selected
  const [manual, setManual] = useState("")
  useEffect(() => {
    if (status === "ready" && offset > 0 && offset >= total) setOffset(0)
  }, [status, offset, total])
  useEffect(() => {
    if (loading || !queued.current) return
    const pending = queued.current
    queued.current = null
    if (pending.token === token && names.length) choose(names[0], pending.multiple)
  }, [loading, names, token])
  function select(columns: string[]) {
    if (!columns.length) return
    change({
      selected: columns,
      ...(all ? { useAll: false } : {}),
      ...(tag ? { options: amendOption(w, action(w), "tag", "") } : {}),
    })
  }
  function keydown(e: KeyboardEvent<HTMLElement>) {
    if (e.target instanceof HTMLTextAreaElement) return
    if (e.target instanceof HTMLInputElement && e.target.inputMode === "numeric") return
    if (e.key === "Escape" && search) {
      filter("")
      return
    }
    const list = [...e.currentTarget.querySelectorAll<HTMLButtonElement>(".param-name")]
    const index = list.findIndex((button) => button === e.target)
    if (e.key === "Enter" && (index >= 0 || e.target instanceof HTMLInputElement)) {
      e.preventDefault()
      if (loading) queued.current = { token, multiple: e.shiftKey }
      else if (names.length) choose(names[Math.max(index, 0)], e.shiftKey)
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
    select(next)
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
      <div className="param-list" data-testid="parameters" aria-busy={loading}>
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
        <ColumnStatus query={query} />
        {status === "ready" && names.length === 0 && search && <p className="hint">No matching parameters</p>}
        {!loading && names.length === 0 && !search && (
          <form
            className="manual-columns"
            onSubmit={(e) => {
              e.preventDefault()
              const params = manual.split(/\r?\n/).filter(Boolean)
              select(params)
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
        jumpLabel="Parameter page"
        page={Math.floor(offset / pageSize)}
        pages={Math.ceil(total / pageSize)}
        setPage={(p) => setOffset(p * pageSize)}
      />
      {delphy && (
        <span className="detected" title="Recognised from the first active log header">
          Delphy log
        </span>
      )}
      {tag && <p className="hint">Choosing a parameter clears the active tag filter.</p>}
      <div className="rail-footer">
        <span>{tag ? "Tag filter" : all ? "All parameters" : selected.length + " selected"}</span>
        {selected.length > 1 && (
          <button className="link" onClick={() => select([selected[0]])}>
            Keep first
          </button>
        )}
      </div>
    </aside>
  )
}
