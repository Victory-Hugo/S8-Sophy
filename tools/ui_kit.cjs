// Offline input validation only. No preview scripts are loaded by the application.
const { chromium } = require("../apps/desktop/node_modules/playwright-core")
const fs = require("node:fs")
const { join, resolve } = require("node:path")
const { pathToFileURL } = require("node:url")
const assert = require("node:assert/strict")
const crypto = require("node:crypto")
const { execFileSync } = require("node:child_process")
const kit = resolve(process.env.SOPHY_UI_KIT || "Sophy-UI-Kit/Sophy-UI-Kit")
const out = process.argv[2]
const at = (name) => join(kit, name)
const sha = (file) => crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex")

async function run() {
  assert.equal(sha(at("CHECKSUMS.sha256")), sha("specs/ui-kit.sha256"))
  const records = fs.readFileSync("specs/ui-kit.sha256", "utf8").trim().split("\n")
  for (const line of records) {
    const [hash, name] = line.split("  ")
    assert.equal(sha(at(name)), hash)
    if (name.startsWith("ui/")) assert.equal(sha(join("apps/desktop/src", name)), hash)
  }
  const staticChecks = ["check-kit.cjs", "check-charts.cjs"].map((file) =>
    execFileSync(process.execPath, [join("tests", file)], { cwd: kit, encoding: "utf8" }).trim(),
  )
  for(const expected of staticChecks) console.log(expected)
  const b = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true })
  try {
    const page = await b.newPage({ viewport: { width: 1440, height: 900 }, offline: true })
    await page.goto(pathToFileURL(at("preview/index.html")).href)
    await page.waitForFunction(() => document.querySelector("svg"))
    await page.evaluate(() => document.fonts.ready)
    await page.evaluate(fs.readFileSync(at("tests/browser-check.js"), "utf8"))
    const preview = await page.evaluate(() => window.__sophyCheck)
    assert.equal(preview.passed, true)
    assert.equal(preview.checks.length, 17)
    const result = { status: "PASS", inputOnly: true, sha256: sha("specs/ui-kit.sha256"),
      members: records.length, staticChecks, browser: b.version(), preview }
    fs.writeFileSync(out, JSON.stringify(result, null, 2) + "\n", { flag: "wx" })
    console.log("Design package verified", records.length, "files and", preview.checks.length, "preview checks")
  } finally {
    await b.close()
  }
}
run().catch((err) => {
  console.error(err)
  process.exitCode = 1
})
