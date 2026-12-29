import { useEffect } from "react"

// A quick press and release can happen between paints. Start the response on
// activation, independent of the duration of :active or a React state change.
// Never animate the draggable grid, plot targets or layout handles.
const feedbackTarget = [
  "button:not([role=option], [role=switch], [role=separator], .sp-grip, .sp-param)",
  ".sp-pick",
  ".tracer-advanced",
].join(",")

export function useControlFeedback(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)")
    const active = new Map<HTMLElement, Animation>()
    function clear() {
      for (const [el, effect] of active) {
        effect.cancel()
        delete el.dataset.sophyPulse
      }
      active.clear()
    }
    function activate(event: Event) {
      if (reduce.matches || !(event.target instanceof Element)) return
      if (event.type === "change" && !(event.target instanceof HTMLSelectElement)) return
      const el = event.target.closest<HTMLElement>(feedbackTarget)
      if (!el || el.matches(":disabled,[aria-disabled=true]") || typeof el.animate !== "function") return
      const compact = el.matches(".sp-rail-item, .sp-icon-btn")
      active.get(el)?.cancel()
      el.dataset.sophyPulse = "on"
      const response = el.animate(
        [
          { scale: compact ? "0.84" : "0.94", opacity: 0.82 },
          { scale: compact ? "1.065" : "1.022", opacity: 1, offset: 0.58 },
          { scale: "1", opacity: 1 },
        ],
        { duration: 280, easing: "cubic-bezier(.22,.68,.24,1)" },
      )
      active.set(el, response)
      response.onfinish = response.oncancel = () => {
        if (active.get(el) !== response) return
        delete el.dataset.sophyPulse
        active.delete(el)
      }
    }
    // Capture also sees toolbar buttons and Radix dialogs that stop bubbling.
    document.addEventListener("click", activate, true)
    document.addEventListener("change", activate, true)
    reduce.addEventListener("change", clear)
    return () => {
      document.removeEventListener("click", activate, true)
      document.removeEventListener("change", activate, true)
      reduce.removeEventListener("change", clear)
      clear()
    }
  }, [enabled])
}
