# Sophy desktop development

For the Chinese user guide and keyboard shortcuts, see [Desktop](../../docs/desktop.md). The desktop package is isolated from the headless Cargo workspace. React controls the view, Zustand stores only UI and request state, and Rust handles every scientific calculation and file operation.

## Local setup

Use Node.js 22, npm, Rust, Tauri 2 and the native WebView dependencies for your platform. Run the following commands in `apps/desktop` after checking out the desktop Rust package and the frontend together.

```sh
npm ci
npm run check
npm run format:check
npm test
npm run build
npm run tauri -- dev
```

The Tauri development command starts Vite on `127.0.0.1:1420`. The frontend expects the Tauri RPC bridge and native dialog plugin. To build a release executable without an installer, run `npm run tauri -- build --no-bundle`. Packaged builds load the compiled `dist` assets locally.

## Application icon

`src-tauri/icons/icon.svg` uses the branch geometry from the supplied `src/ui/assets/sophy.svg` on a dark tile. Generate platform assets in a build directory so the mobile variants stay out of the desktop project.

```sh
npm run tauri -- icon src-tauri/icons/icon.svg --output src-tauri/target/app-icons
cp src-tauri/target/app-icons/icon.ico src-tauri/target/app-icons/icon.icns src-tauri/icons/
cp src-tauri/target/app-icons/128x128@2x.png src-tauri/icons/icon.png
```

The 256-pixel PNG fits the GTK 3 X11 window icon property on hosts where the default 512-pixel PNG is omitted. After rebuilding both desktop executables, run `python3 -B tools/desktop_icons.py` from the repository root with Pillow installed. This checks the six Windows resource sizes against the EXE, the RGBA data in the Linux binary and the macOS icon file. It does not launch a macOS app.

## Additional interaction tests

Build the Sophy CLI first. The following example uses the binary in the repository's `bin` directory. Set `CHROMIUM` to a compatible local Chromium executable if the browser expected by Playwright is unavailable.

```sh
npm run build
SOPHY=../../bin/sophy npm run test:browser
```

The browser harness serves the built assets through a local Playwright route and adapts the Tauri message transport to a real `sophy worker --stdio` process. Every preview, analysis, snapshot and scientific file comes from Rust. Tests use repository fixtures and generated input files. They also run CLI commands separately and compare unrounded result fields. The delayed-response test holds a completed worker reply so a later selection can finish first.

Each run creates a new `.local/browser-*` directory with test inputs, screenshots, output files and a JSON report. The report includes command and response checks, task IDs, request hashes, response sizes, selection frame times, and hashes of the browser screenshots and engine. Keep these results local. Platform-specific checks still need the actual desktop window for native dialogs, project files, SSH, startup, memory measurements and process shutdown.

### Native startup and Tracer Analysis checks

Run these short checks from the repository root with matching GUI and CLI executables in `bin/`. Use fresh output directories. Linux uses WebKitGTK with an isolated profile to save and reopen a two-curve project. The Windows checks run through WSL interop with Node for Windows and WebView2. The startup probe also requires MinGW, NumPy, Pillow and FFmpeg. It samples only the new Sophy window. The menu check requires the local read-only Delphy logs used by `tools/ui_performance.py` and generates small paired-tree and categorical fixtures separately.

```sh
bash tools/guard.sh 1850 bash tools/desktop-test.sh tools/desktop_analysis.py --bin bin --out reports/linux-analysis
bash tools/guard.sh 1200 python3 -B tools/windows_startup.py --bin bin --out reports/windows-startup
PYTHONPATH=.local/python bash tools/guard.sh 1400 /usr/bin/python3 -B tools/windows_analysis.py --bin bin --out reports/windows-analysis
```

## Frontend boundaries

- `src/lib/engine.ts` is the typed IPC boundary. `store.ts` tracks active job IDs, reads one bounded page at a time and drains outstanding requests before a host change. `hooks.ts` coalesces rapid workspace edits.
- `workspace.ts` builds a Rust request from enabled files in chain order. `request.ts` preserves integer state anchors when copying a CLI request. Both frontend and engine remove output destinations before previewing pasted requests.
- `project.ts` validates the saved workspace, host and layout. The Rust bridge writes the versioned wrapper. No sample arrays or result pages belong in a project. Reopening a project submits a new request against its original file paths.
- `src/lib/i18n.ts` provides the English catalog and typed fallback for translated UI labels. Add strings there while keeping serialized screen, action, coordinate and option identifiers stable.
- `Chart.tsx` draws ECharts previews from bounded Rust coordinates. The default two-chain light palette uses blue and vermilion with differing line and marker shapes. Dark mode uses sky blue and orange. The normal discrete order uses the six colors from palette 1, then the five from palette 2. More than eleven groups use interpolation with a visual warning. Publication SVG and PDF are produced by Rust. SVG previews use an image object URL.
- `Models.tsx` edits demographic role bindings as text. `topology.ts` preserves precomputed RF distances and lag statistics, using the server's row offset for chart labels. Node pins keep scalar summaries and page references, and reopen detailed records on demand.

## Dependency records

The [npm lock](package-lock.json) records package versions, origins, licenses and integrity data supplied by the registry. [shadcn-sources.tsv](shadcn-sources.tsv) records the registry URLs and downloaded and adapted source hashes for the New York v4 components. The original [MIT notice](SHADCN-LICENSE.md) accompanies those components.
