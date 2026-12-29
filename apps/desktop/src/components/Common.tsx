import type { ComponentProps, ReactNode } from "react"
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
}: {
  page: number
  pages: number
  setPage: (p: number) => void
}) {
  if (pages < 2) return null
  return (
    <div className="stepper">
      <IconButton label="Previous page" size="icon-xs" disabled={!page} onClick={() => setPage(page - 1)}>
        <ChevronLeft />
      </IconButton>
      <span>
        {number.format(page + 1)} / {number.format(pages)}
      </span>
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
  return <Stepper page={page} pages={pages} setPage={(p) => void readPage(p)} />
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
