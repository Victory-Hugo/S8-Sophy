/// <reference types="vite/client" />
import { createRoot } from "react-dom/client"
import { TooltipProvider } from "./components/ui/tooltip"
import { App } from "./App"
import { change, failure, initialize } from "./lib/store"
import { locale } from "./lib/i18n"
import "./style.css"
import "./ice/shell.css"
import "./ice/performance.css"
import "./ice/menuMotion.css"
import { preference } from "./ice/Shell"

document.documentElement.lang = locale
const savedTheme = preference("theme")
if (preference("motion") === "off") document.getElementById("sophy-launch")?.classList.add("still")
if (savedTheme === "light" || savedTheme === "dark" || savedTheme === "system") change({ theme: savedTheme })
document.documentElement.classList.toggle(
  "dark",
  savedTheme === "dark" ||
    ((!savedTheme || savedTheme === "system") && matchMedia("(prefers-color-scheme: dark)").matches),
)

// Chromium's anchored picker lets Escape reach Radix's document capture
// listener. Close just the picker and leave the export form intact. Calling
// preventDefault here would prevent the browser from dismissing the picker.
function dismissPicker(event: KeyboardEvent) {
  if (
    event.key === "Escape" &&
    event.target instanceof Element &&
    CSS.supports("selector(select:open)") &&
    event.target.closest("select:open")
  )
    event.stopPropagation()
}
window.addEventListener("keydown", dismissPicker, true)
import.meta.hot?.dispose(() => window.removeEventListener("keydown", dismissPicker, true))
window.addEventListener("unhandledrejection", (event) => failure(event.reason))
createRoot(document.getElementById("root")!).render(
  <TooltipProvider delayDuration={360}>
    <App />
  </TooltipProvider>,
)
void initialize()
