// Windows Node invokes the observer in its own transient WebView2 profile.
const fs = require("node:fs")
const os = require("node:os")
const path = require("node:path")
const { spawnSync } = require("node:child_process")

const [probe, desktop, raw] = process.argv.slice(2)
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "sophy-first-window-"))
try {
  const result = spawnSync(probe, [desktop, path.join(raw, "frames.bgra")], {
    env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: profile },
    windowsHide: true,
    timeout: 25000,
    encoding: "utf8",
  })
  fs.writeFileSync(path.join(raw, "events.txt"), result.stdout || "", { flag: "wx" })
  process.exitCode = result.status ?? 1
} finally {
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 15, retryDelay: 120 })
}
