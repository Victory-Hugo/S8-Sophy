import { RotateCcw, X } from "lucide-react"
import type { useColumns } from "@/lib/hooks"
import { number } from "@/lib/format"
import { Button } from "./ui/button"

type ColumnActivity = Pick<
  ReturnType<typeof useColumns>,
  "status" | "loading" | "error" | "progress" | "elapsed" | "cancel" | "retry"
>

export function ColumnStatus({ query }: { query: ColumnActivity }) {
  const { status, loading, error, progress, elapsed } = query
  if (!loading && !error && status !== "cancelled") return null
  const stage = progress?.stage || "Reading log header"
  const total = progress?.total
  return (
    <div className="grid gap-1 p-2 text-xs wrap-anywhere">
      <div role={error ? "alert" : "status"}>{loading ? stage + "…" : error || "Column query cancelled"}</div>
      {loading && (
        <progress
          aria-label="Column query progress"
          className="w-full accent-current"
          value={total ? progress.done : undefined}
          max={total || undefined}
        />
      )}
      {loading && progress && (
        <div className="tabular-nums">
          {number.format(progress.done)}
          {total ? " / " + number.format(total) : ""}
          {" · "}
          {(elapsed / 1000).toFixed(1)} s
        </div>
      )}
      <Button
        type="button"
        variant="outline"
        className="justify-self-start"
        size="xs"
        aria-label={loading ? "Cancel column query" : "Retry column query"}
        onClick={loading ? query.cancel : query.retry}
      >
        {loading ? (
          <>
            <X />
            Cancel
          </>
        ) : (
          <>
            <RotateCcw />
            Retry
          </>
        )}
      </Button>
    </div>
  )
}
