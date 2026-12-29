import {useState} from "react"
import {Check, Search, X} from "lucide-react"
import {Input} from "./ui/input"
import {change, useApp} from "@/lib/store"
import {useColumns} from "@/lib/hooks"
import {number} from "@/lib/format"
import {IconButton, Stepper} from "./Common"

export function Parameters() {
  const [search, setSearch] = useState("")
  const [offset, setOffset] = useState(0)
  const {names, total, pageSize} = useColumns(search, offset)
  const selected = useApp(s => s.w.selected)
  function filter(text: string) { setOffset(0); setSearch(text) }
  function choose(name: string, multiple: boolean) {
    const next = !multiple ? [name] : selected.includes(name)
      ? selected.filter(s => s !== name) : [...selected, name]
    if (next.length) change({selected: next})
  }
  return <aside className="parameters" aria-label="Parameter list">
    <div className="section-title">Parameters <span className="subtle">{number.format(total)}</span></div>
    <div className="search">
      <Search size={14}/>
      <Input type="search" placeholder="Filter parameters" aria-label="Filter parameters" value={search} onChange={e => filter(e.target.value)}/>
      {search && <IconButton label="Clear filter" size="icon-xs" onClick={() => filter("")}><X/></IconButton>}
    </div>
    <div className="param-list" data-testid="parameters">
      {names.map(name => <div key={name} className="param-row" data-selected={selected.includes(name)}>
        <button className="tick" role="checkbox" aria-label={"Include " + name} aria-checked={selected.includes(name)} onClick={() => choose(name, true)}>
          {selected.includes(name) && <Check size={12} strokeWidth={3}/>}
        </button>
        <button className="param-name" title={name} onClick={e => choose(name, e.shiftKey || e.metaKey || e.ctrlKey)}>{name}</button>
      </div>)}
      {names.length === 0 && search && <p className="hint">No matching parameters</p>}
    </div>
    <Stepper page={Math.floor(offset / pageSize)} pages={Math.ceil(total / pageSize)} setPage={p => setOffset(p * pageSize)}/>
    <div className="rail-footer"><span>{selected.length} selected</span>
      {selected.length > 1 && <button className="link" onClick={() => change({selected: [selected[0]]})}>Keep first</button>}
    </div>
  </aside>
}
