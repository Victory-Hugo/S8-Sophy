import { createRoot } from "react-dom/client"
import { TooltipProvider } from "./components/ui/tooltip"
import { App } from "./App"
import { change, failure, initialize } from "./lib/store"
import { locale } from "./lib/i18n"
import "./style.css"
import "./ice/shell.css"
import { preference } from "./ice/Shell"

document.documentElement.lang = locale
const savedTheme = preference("theme")
if (savedTheme === "light" || savedTheme === "dark" || savedTheme === "system") change({ theme: savedTheme })
document.documentElement.classList.toggle(
  "dark",
  savedTheme === "dark" ||
    ((!savedTheme || savedTheme === "system") && matchMedia("(prefers-color-scheme: dark)").matches),
)

window.addEventListener("unhandledrejection", (event) => failure(event.reason))
createRoot(document.getElementById("root")!).render(
  <TooltipProvider delayDuration={360}>
    <App />
  </TooltipProvider>,
)
void initialize()
