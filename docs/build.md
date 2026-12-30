# 构建、离线回归与本地验收

使用现有发行包时，直接按[软件首页](README.md)运行。只有编译、运行开发测试或复现实验才需要本页的工具。核心工作区只包含 `crates/*` 与终端应用，`apps/desktop` 的 Tauri 应用单独锁定 Rust 和前端依赖。桌面应用通过路径依赖调用同一份 Rust 服务。

## 从源码构建

从项目根目录执行。使用 Rustup 和 `rust-toolchain.toml` 锁定的 Rust 1.100.1，保留两个 Cargo.lock 及 package-lock.json。首次在联网的开发环境准备依赖后即可离线回归。

```sh
cargo fetch --locked
cargo build --release --locked -p sophy
bash tools/install-local.sh target/release/sophy
./bin/sophy --version
```

Linux 或 macOS 的终端版不需要 Node.js、浏览器、GTK 或 Java。Windows 在 PowerShell 执行相同的两条 Cargo 命令即可生成 `target\release\sophy.exe`。服务器使用与客户端版本相同的程序，远程操作见[SSH 指南](ssh.md)。

桌面开发需 Node.js、npm 和本平台的 Tauri 构建工具。本机验证用 Node.js 22.22.2 与 npm 12.0.1。依赖环境以 [Tauri 2 的平台准备说明](https://v2.tauri.app/start/prerequisites/)为准。Linux 使用 GTK 3、WebKitGTK 4.1 开发包及系统链接器。Windows 原生构建使用 MSVC 的 C++ 工具和 WebView2。macOS 使用 Xcode 命令行工具与系统 WebKit。外层 Rust 工作区的编译不调用这些工具。

```sh
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
(cd apps/desktop && npm ci --no-audit --no-fund && npm run build)
cargo build --locked --release --manifest-path apps/desktop/src-tauri/Cargo.toml
bash tools/install-desktop.sh apps/desktop/src-tauri/target/release/sophy-desktop
./bin/sophy-desktop
```

如果 Linux 开发包提取在本项目的 `.local/desktop/usr` 前缀中，先在当前 shell 运行 `source tools/linux-desktop-env.sh`。开发模式用 `cd apps/desktop` 后的 `npm run tauri dev`。发布构建嵌入本地资源，不需要启动 Vite 服务。

## 本机回归

只运行终端和共享引擎的离线回归用 `bash tools/offline.sh`。完整本机回归用下列命令，构建和测试结果写入新的 JSON 文件。Python 是测试驱动之一。分析程序不会加载 Python。

```sh
bash tools/offline.sh --desktop --out reports/local-regression.json
```

在 Windows 和 macOS 上可直接使用跨平台脚本。离线模式要求当前平台的 Cargo 和 npm 归档已缓存。首次准备依赖可省略 `--offline`。输出路径已存在时请换新文件名。

```powershell
python tools/platform_build.py --desktop --offline --out reports/native-windows.json
.\target\release\sophy.exe --version
.\apps\desktop\src-tauri\target\release\sophy-desktop.exe
```

```sh
python3 tools/platform_build.py --desktop --offline --out reports/native-macos.json
./target/release/sophy --version
./apps/desktop/src-tauri/target/release/sophy-desktop
```

每次运行检查格式、单元和集成测试、所有目标的 Clippy 警告及发行配置构建，回放七类已登记的 JSON 文档示例，并核对锁文件。开启 `--desktop` 时先安装锁定的前端包并运行格式检查、Vitest、TypeScript 和 Vite，再检查 Tauri 工程。`--jobs 2` 可减少编译并发。Linux 到 Windows GNU x64 的交叉构建可单独运行 `bash tools/cross-windows.sh`。该脚本需要 MinGW 和 `x86_64-pc-windows-gnu` 目标。交叉构建与在 Windows 上实际启动分别留证。

## Linux 完整验收环境

验收程序先串行启动六组 Sophy 与五组原版 Tracer 窗口，从真实鼠标事件计时到屏幕更新，记录保存在 `reports/evidence/ui-timing/`。随后在第一组命令行基准前自动运行 `python3 tools/evidence.py --precheck`，检查本轮构建、功能、界面计时和跨平台原件。该步骤只读，不签发通过记录。全部长时间测试结束后重新核验这些数据，再生成最终台账。

正式复验依赖准备完毕的开发仓库。源码包保留程序、测试、工具、锁文件和原件清单。科研文件、原版分析程序与本地缓存均单独保管。验收需要以下输入和环境。

- 独立 Git 根目录，待验收源码已提交，候选目录位于 `worktrees/`。每次完整运行都从该提交创建新工作树。`references/kit/Sophy-v0.0.1` 保留初始开发包原件，`KIT.sha256` 记录原始清单。可在原件目录执行 `python3 tools/check_kit.py`。另将 `SOPHY_UI_KIT` 指向桌面设计包内含 `CHECKSUMS.sha256` 的目录，默认读取 `Sophy-UI-Kit/Sophy-UI-Kit`。设计包的预览、截图和示例数据只用于对照。
- `specs/references.tsv` 锁定五份上游源码。`tools/upstream/` 记录发行归档、来源与校验值。首次准备公共验证工具可在独立开发环境执行 `python3 tools/references.py --out reports/setup`。在本地已有缓存时增加 `--offline`。原版 Java 环境、Delphy 树 ESS 独立工具与发布版 JAR 均位于 `references/`。不会启动新的生物样本分析。
- 完整流程仅读取授权目录内已有的 chrY 和 mtDNA 后验输出。目录约定见 `tools/io_audit.py` 的 `SOURCE` 和 `pairs`。缺少相应数据时该验证不会通过。另有独立生成的固定数值夹具、大规模合成输入和随机性质测试。已有 `reports/workload-v1.json` 会作为不可变输入清单带入新工作树，重新生成结果必须与它一致。
- 需要 Python 3.10 或以上、系统 Python、NumPy、Pillow、jsonschema、pexpect、pyte、AsyncSSH、R 与 posterior 1.8.1。Rust 的 fuzz 工程使用 nightly 和 cargo-fuzz。本机 cargo-fuzz 为 0.13.2。`tools/bootstrap-qa.sh` 可为开发环境准备其中的终端驱动、nightly 和 cargo-fuzz。保留 Cargo 与 npm 的离线缓存和全部第三方许可记录，见[依赖清单](dependency-licenses.md)。
- Linux 完整验收采用系统 Python 的隔离模式验证 JSON Schema。可用 `/usr/bin/python3 -I -B -c "from jsonschema import Draft202012Validator"` 检查依赖。四份定义使用 Draft 2020-12，验证器及依赖版本写入 `reports/evidence/schemas/summary.json`。
- 原生桌面测试使用 Xvfb、D-Bus、WebKitWebDriver、X11、OpenSSH、Chromium、可用的系统字体和 GTK 环境。可用 `CHROMIUM` 选择本机浏览器。图形审计还需要 Poppler、librsvg、字体工具。采集录屏需要带 libx264 的 FFmpeg 和 ffprobe，终端截图需要 xterm 与相应字体，来源见 `specs/terminal-tools.tsv`。性能与隔离验证依赖 GNU time、perf、strace、Valgrind、Bubblewrap、cgroup v2 及当前用户可用的 systemd 作用域。依赖权限不足时会保留失败并退出。
- 运行任务按阶段串行，禁止同机并跑正式性能批次和编译。`tools/guard.sh` 为进程组设置硬内存限额及禁用该作用域交换。单阶段最多使用物理内存四分之一，启动时还需留出至少三分之一内存。最高申请 11264 MiB，限于两端同条件的正式比测。大型树测试最高申请 6656 MiB。正式运行启动前检查至少 260 GiB 可用磁盘。工作负载按阶段生成、核验和回收，未通过的实验记录保留。
- `--windows` 要求当前环境可调用真实 Windows 的 Node、OpenSSH、WebView2 和 PowerShell，以及交叉工具链。实测使用 WSL 互操作与本机隔离回环 SSH 服务，不需要外部服务器或用户的 SSH 密钥。`--apple-checks` 需要两个 Apple Rust 标准库目标，只运行无图形工作区的交叉检查。

## 一条命令复验

在准备好的 Linux 根目录中执行。无附加平台时使用 `python3 tools/acceptance.py`。本机完整配置用下列命令。

```sh
python3 tools/acceptance.py --windows --apple-checks
```

`--preflight` 可单独演练至运行环境、界面、上游对照、压缩包解压测试及负载生成，不产生正式性能和发布结论。每次运行打印新工作树相对路径，后续文件均以该工作树为根。

1. 查看 `reports/STATE.md`、`reports/session.json` 及 `reports/evidence/runs/`。原始终端输出只保存在本机的 `reports/private/`。解压证据包后，可直接打开 `reports/INTERFACES.html` 查看各工具的原生截图、录屏、SVG 和 PDF。保留旁边的 `evidence` 目录。图形与数值对照分别记录，避免将屏幕舍入值用于精度检查。
2. `tools/oracles.py`、`tools/entry_evidence.py` 和 `tools/desktop_matrix.py` 核验上游输出、独立数值计算、CLI、真实终端、核心调用和 Tauri 输出。原版清单见[入口证据](entry-evidence.md)，终端隔离见[解压验收](unpacked-check.md)。
3. 性能输入规范见[工作负载](workloads.md)。原始计时、每次完整重启、预热与正式配对均保存在 `reports/evidence/bench/`。模糊测试每种解析器至少 30 分钟，监控追加回放至少 2 小时。完整计时必须全部重做，不能拼接此前提交的测量。
4. `tools/evidence.py` 交叉检查每项绑定、原始日志、哈希、缩放误差、正式配对及扩展规模。随后执行 `python3 tools/check_release.py`。检查状态写入 `reports/check-release.json`。还需对照七组原版入口的非默认选项、原始输出和八张原生截图。`reports/FINAL.md` 是审阅入口，另有单独的 `reports/gui.tsv` 和 `reports/coverage.tsv`。
5. 最后核验 `dist/` 下各包。`(cd dist && sha256sum -c SHA256SUMS)` 可快速复查文件哈希。Windows ZIP 和 Linux tar.gz 包含运行所需程序、操作文档、许可与合成夹具。独立证据包根目录的 `revision.json` 给出候选提交、制品哈希和未带出的本地诊断摘要。签名、上传与对外分发不在本地流程中。

如需在另一台机器检查已生成的全部归档，使用 `python3 tools/verify_delivery.py dist`。把最后的参数换成包含 `SHA256SUMS` 和对应归档的目录即可。这个检查只使用 Python 标准库，直接读包内文件，复核三个清单、每行的证据哈希、九个场景的门槛、可执行文件与源码提交的一致性。它不运行包内程序。校验值能发现文件损坏和版本混用，无法独立认证分发者身份。

若环境异常，在原工作树核实作业、保留失败日志并排除错误。同一提交、同一设置时，`--candidate --resume` 只接纳已成功且哈希相符的阶段。不要将一次失败改为成功。修改源码或验收工具后，重新提交并在原项目根运行完整命令。

## 单独复测点击和图形

从已构建的 Linux 工作区执行。第一条使用生产前端和同一 Rust worker 逐项比较预览与导出的实际绘制。第二条通过 WSL 启动 `bin/` 内的 Windows 程序，需前述 Windows 依赖和七条固定日志。先关闭旧版并确保输出目录尚不存在。

```sh
bash tools/guard.sh 1700 python3 tools/browser_audit.py publication --out reports/publication-check
bash tools/guard.sh 1450 env OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 \
  python3 tools/windows_motion.py --bin bin --raw reports/private/win-frames --out reports/motion-check
```

动效测试只录制专用 WebView2 会话。正常模式、应用内关闭动效、模拟系统减少动态效果分别生成 `on.mp4`、`off.mp4` 和 `system.mp4`。逐帧指标见 `motion.json`。使用新输出目录和 `--replay reports/private/win-frames` 替代 `--bin bin --raw reports/private/win-frames` 可离线复核像素和视频时间戳。原始帧留在本机，证据包保留摘要、清单、关键帧及原速录屏。详见[点击动效复测](validation-history.md#按钮与下拉菜单)。

## 检查 Windows 桌面图标

在项目根目录的 Windows PowerShell 中运行以下命令。按实际位置指定启动文件，并使用新的输出目录。

```powershell
.\tools\windows_shell_icon.ps1 -Exe .\bin\sophy-desktop.exe -OutDir .\reports\file-icon
```

脚本分别通过 Windows Shell 和可执行文件图标提取接口读取图像，再用同一接口读取项目中的 `icon.ico`，逐张核对 PNG 哈希。输出包含资源管理器的大图标和小图标、9 张不同尺寸的 EXE 图标及 `summary.json`。本地安装脚本还提供 `bin\Sophy-GUI.exe`，可直接替换上述文件名进行验证。测试不会清理系统图标缓存。

## 固定拓扑的长链

完整验收中的 `fixed-many` 检查 25,001 个叶节点、10,000 棵后验树及其变动的高度、枝长和速率。去除前 1,000 棵后，程序使用 256 MiB 工作预算和 32 GiB 临时文件上限。工作预算与进程 RSS 分开记录。核验程序按时间块生成独立参考值，写入分区文件，再逐组核对全部节点和全部样本。保留空间应覆盖输入、临时文件和系统余量，使用新的输出目录。

```sh
mkdir -p scratch
rustc --edition 2024 -O tools/fixed_workload.rs -o scratch/fixed_workload
bash tools/guard.sh 2450 env OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 \
  python3 tools/large_fixed.py --out reports/fixed-many-check
```

另可在相同 Linux 机器上做固定拓扑挑战。需准备相同的上游程序和验证环境。该试验有 25,001 个叶节点、130 棵树，保留 117 棵。每组在非计分运行和预热后交替执行五对，逐对检查后代集合和数值。若参照失败则不报比值。该挑战与九项正式基准分别记录，必须在机器空闲时单独运行。

```sh
bash tools/guard.sh 11264 xvfb-run -a python3 tools/fixed_challenge.py --out reports/fixed-challenge
```
