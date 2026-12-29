import { createRoot } from "react-dom/client"
import { TooltipProvider } from "./components/ui/tooltip"
import { App } from "./App"
import { failure, initialize } from "./lib/store"
import { locale } from "./lib/i18n"
import "./style.css"

document.documentElement.lang = locale

window.addEventListener("unhandledrejection", (event) => failure(event.reason))
createRoot(document.getElementById("root")!).render(
  <TooltipProvider delayDuration={360}>
    <App />
  </TooltipProvider>,
)
void initialize()
