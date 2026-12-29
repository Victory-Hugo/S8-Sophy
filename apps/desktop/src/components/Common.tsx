import { useState, type ComponentProps, type ReactNode } from "react"
import { ChevronLeft, ChevronRight, X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip"
import { number } from "@/lib/format"
import { initialize, readPage, retry, update, useApp } from "@/lib/store"

export function IconButton({ label, children, ...props }: { label: string } & ComponentProps<typeof Button>) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button variant="ghost" size="icon-sm" aria-label={label} {...props}>
          {children}
        </Button>
      </TooltipTrigger>
      <TooltipContent sideOffset={5}>{label}</TooltipContent>
    </Tooltip>
  )
}
export function Field({
  label,
  children,
  ...props
}: { label: string; children: ReactNode } & ComponentProps<"label">) {
  return (
    <label className="field" {...props}>
      <span>{label}</span>
      {children}
    </label>
  )
}
export function Stepper({
  page,
  pages,
  setPage,
  jumpLabel,
}: {
  page: number
  pages: number
  setPage: (p: number) => void
  jumpLabel?: string
}) {
  const [draft, setDraft] = useState<string | null>(null)
  if (pages < 2) return null
  const invalid = draft != null && (!/^\d+$/.test(draft) || Number(draft) < 1 || Number(draft) > pages)
  return (
    <div className="stepper">
      <IconButton label="Previous page" size="icon-xs" disabled={!page} onClick={() => setPage(page - 1)}>
        <ChevronLeft />
      </IconButton>
      {jumpLabel && pages > 2 ? (
        <label className="page-jump">
          <input
            aria-label={jumpLabel}
            aria-invalid={invalid}
            inputMode="numeric"
            title={"Jump to page 1–" + pages + " with Enter"}
            style={{ width: Math.max(3, String(pages).length + 1) + "ch" }}
            value={draft ?? String(page + 1)}
            onChange={(e) => setDraft(e.target.value)}
            onFocus={(e) => e.target.select()}
            onBlur={() => setDraft(null)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !invalid && draft) {
                e.preventDefault()
                setPage(Number(draft) - 1)
                e.currentTarget.blur()
              } else if (e.key === "Escape") {
                e.stopPropagation()
                e.currentTarget.blur()
              }
            }}
          />
          <span>/ {number.format(pages)}</span>
        </label>
      ) : (
        <span>
          {number.format(page + 1)} / {number.format(pages)}
        </span>
      )}
      <IconButton
        label="Next page"
        size="icon-xs"
        disabled={page + 1 >= pages}
        onClick={() => setPage(page + 1)}
      >
        <ChevronRight />
      </IconButton>
    </div>
  )
}
export function Pager() {
  const page = useApp((s) => s.page)
  const pages = useApp((s) => s.result?.pages ?? 0)
  return <Stepper page={page} pages={pages} jumpLabel="Result page" setPage={(p) => void readPage(p)} />
}
export function ErrorBar() {
  const error = useApp((s) => s.error)
  const ready = useApp((s) => !!s.catalog)
  if (!error) return null
  return (
    <div className="alert" role="alert">
      <span>{error}</span>
      <Button variant="outline" size="xs" onClick={ready ? retry : initialize}>
        Retry
      </Button>
      <IconButton label="Dismiss" size="icon-xs" onClick={() => update({ error: "" })}>
        <X />
      </IconButton>
    </div>
  )
}
