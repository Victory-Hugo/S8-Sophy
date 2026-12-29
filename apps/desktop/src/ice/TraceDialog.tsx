import { useLayoutEffect, useRef, type ReactNode } from "react"
import { X } from "lucide-react"

export function TraceDialog({
  title,
  children,
  close,
  small = false,
}: {
  title: string
  children: ReactNode
  close: () => void
  small?: boolean
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const el = dialog.current!
    const before = document.activeElement
    el.showModal()
    if (small) el.querySelector("input")?.focus()
    return () => {
      el.close()
      if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true })
    }
  }, [small])
  return (
    <dialog
      ref={dialog}
      role="dialog"
      aria-label={title}
      className="ice-dialog"
      data-small={small}
      onCancel={(e) => {
        e.preventDefault()
        close()
      }}
    >
      <div className="sp-row sp-between">
        <h2>{title}</h2>
        <button
          type="button"
          className="sp-neutral-btn"
          aria-label="Close"
          title="Close (Esc)"
          onClick={close}
        >
          <X className="sp-icon" />
        </button>
      </div>
      {children}
    </dialog>
  )
}
