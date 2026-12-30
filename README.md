# Sophy v0.0.1

**Sophy: scalable posterior analysis for Bayesian phylogenetics**  
**S**ummaries **o**f **Phy**logenies


[Download v0.0.1](https://github.com/Victory-Hugo/S8-Sophy/releases/tag/v0.0.1) · [使用手册](docs/README.md) · [Build from source](docs/build.md) · [MIT license](LICENSE)

Sophy reads MCMC logs and posterior trees. The desktop application, terminal interface and command line share a Rust engine. Use LogCombiner to merge chains, Tracer to explore posteriors, TreeAnnotator to summarize trees, LogAnalyzer for tables and Live Monitor to follow active runs.

## Quick start

Download the archive for your platform from [Releases](https://github.com/Victory-Hugo/S8-Sophy/releases) and extract the entire folder.

| Platform | Desktop | Command line |
| --- | --- | --- |
| Windows x64 | Open `bin\sophy-desktop.exe` with `WebView2Loader.dll` beside it | `.\bin\sophy.exe --help` |
| macOS 12+ for Apple silicon or Intel | Open `Sophy.app` from the matching archive | `./bin/sophy --help` |
| Linux x86-64 | Run `./bin/sophy-desktop` with GTK 3 and WebKitGTK 4.1 installed | `./bin/sophy --help` |

Choose **Home → Choose files**, open `tests/fixtures/inputs/stats10.log`, then select **Tracer**. The example is synthetic and intended for learning the controls. To open the terminal interface, run `./bin/sophy tui` or `.\bin\sophy.exe tui` on Windows.

Windows requires the WebView2 Runtime. The Windows executable has no publisher signature. The macOS builds are ad hoc signed and have no Apple notarization. Verify the archive against `SHA256SUMS` on the release page before opening it.
