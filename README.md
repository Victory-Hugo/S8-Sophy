# 🧬 Sophy

**Scalable posterior analysis for Bayesian phylogenetics**

**S**ummaries **o**f **Phy**logenies

![Version](https://img.shields.io/badge/version-v0.0.1-168F87)
![Rust](https://img.shields.io/badge/Built_with-Rust-orange)
![License](https://img.shields.io/badge/License-MIT-blue)
![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)

[📦 Download](../../releases) · [📖 Documentation](docs/) · [🛠️ Build from source](#build-from-source) · [📄 License](LICENSE)

---

## ✨ Overview

Sophy is a fast, lightweight and cross-platform toolkit for Bayesian phylogenetic posterior analysis, powered by a unified Rust engine.

It brings MCMC diagnostics, posterior exploration, tree summarization and real-time monitoring into a single application, with desktop, command-line and terminal interfaces.

## 🚀 Features

| Module | Description |
|---|---|
| 🔗 **LogCombiner** | Merge MCMC logs and posterior trees |
| 📊 **Tracer** | Explore posterior distributions, ESS, HPD and demographic histories |
| 🌳 **TreeAnnotator** | Summarize posterior trees and annotate MCC trees |
| 📋 **LogAnalyzer** | Generate comprehensive posterior statistics |
| ⚡ **Live Monitor** | Monitor active MCMC runs in real time |
| 🎨 **Scientific Visualization** | Export publication-ready SVG and PDF figures |

## ⚡ Performance

Sophy is designed for large-scale posterior analysis with substantially reduced computational time and memory consumption.

| Benchmark | Speedup | Memory reduction |
|---|---:|---:|
| Tracer | **14.4×** | 87.3% |
| LogAnalyzer | **13.7–181.5×** | 79.2–87.9% |
| LogCombiner (logs) | **11.6–96.1×** | 99.1–99.6% |
| LogCombiner (trees) | **3.6–4.7×** | 96.3–97.1% |
| TreeAnnotator | **16.9–21.7×** | 90.6–90.9% |

Desktop interaction is **11.2–18.0× faster** than Tracer v1.7.2 in the tested workload.

*Preliminary benchmarks against Tracer, BEAST X and BEAST 2.*

## 🖥️ Quick Start

Download the latest release for your operating system and extract the entire archive.

| Platform | Desktop application |
|---|---|
| 🪟 Windows x64 | `bin\sophy-desktop.exe` |
| 🍎 macOS 12+ | `Sophy.app` |
| 🐧 Linux x86-64 | `./bin/sophy-desktop` |

Open Sophy, import your MCMC logs or posterior trees, and select an analysis module.

### Command-line interface

```bash
./bin/sophy --help
```

### Terminal interface

```bash
./bin/sophy tui
```

On Windows, use `.\bin\sophy.exe` instead.

### System requirements

- Windows: WebView2 Runtime and the bundled `WebView2Loader.dll`.
- macOS: macOS 12 or later, with Apple silicon and Intel builds available.
- Linux: GTK 3 and WebKitGTK 4.1.

Windows binaries are unsigned, and macOS builds are ad hoc signed without notarization. Verify downloaded archives against `SHA256SUMS`.

## 🛠️ Build from Source

See the build instructions in the project documentation.

## 🤝 Contributing

Bug reports, feature requests and contributions are welcome.

## 📄 License

Sophy is open-source software released under the MIT License.

---

**Sophy · From posterior samples to scientific insights.**