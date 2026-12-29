# 离线依赖清单与本地打包

`tools/dependency_licenses.py` 从锁文件、已缓存的依赖档案、项目内资源和已核验的补充许可文本生成第三方清单。它不会联网、编译项目、执行依赖脚本或改写锁文件。用户研究数据和运行日志不属于输入。

## 生成与核对

在项目根目录执行以下命令。`--out` 需要一个尚不存在的项目内目录。默认目标为 `rustc -vV` 的宿主平台，默认产品包含终端和桌面端。

```sh
python3 tools/dependency_licenses.py --out reports/evidence/licenses-linux
(cd reports/evidence/licenses-linux && sha256sum -c --quiet SHA256SUMS)
```

**将输出目录下的 `package/THIRD-PARTY-NOTICES.txt` 和整个 `package/licenses/` 一起放入本地发行包，保持相对位置。** 另行保留项目自带的 `LICENSE`。`review/` 只用于来源复核。生成器不复制可执行文件、DLL、浏览器运行时、源码缓存或研究资料。

按实际发行内容选择参数。`cli` 包含 CLI、TUI 和标准流工作进程。`desktop` 包含 Tauri 客户端及其共享计算库。`all` 适合同时装入两者的压缩包。

```sh
python3 tools/dependency_licenses.py --product cli --out reports/evidence/licenses-cli
python3 tools/dependency_licenses.py --product desktop --target x86_64-pc-windows-gnu \
  --out reports/evidence/licenses-windows-gnu
python3 tools/dependency_licenses.py --product desktop --target x86_64-pc-windows-msvc \
  --out reports/evidence/licenses-windows-msvc
python3 tools/dependency_licenses.py --product desktop --target aarch64-apple-darwin \
  --out reports/evidence/licenses-macos-arm64
```

`--target` 只改变 Cargo 依赖筛选和本地二进制资源选择。生成跨平台清单不证明该平台已完成构建或运行验证。

### 离线输入

使用 Python 3.10 或更高版本、项目固定的 Rust 工具链及其标准库版权说明。Cargo 需能以 `--locked --offline` 读取三个工作区的完整元数据和注册表压缩档，包括其他目标平台的依赖。可在准备阶段分别运行以下命令。

```sh
cargo fetch --locked
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
cargo fetch --locked --manifest-path fuzz/Cargo.toml
```

npm 档案默认从 `~/.npm/_cacache` 按锁文件的 SHA-512 完整性值定位。`--npm-cache` 指向包含 `_cacache` 的目录。优先使用正常前端构建已填充的缓存，或在干净的独立检出中从 `apps/desktop` 执行 `npm ci --ignore-scripts --no-audit --no-fund` 预备档案。`--node-modules` 可指定另一个已安装目录。在缓存充足的环境中，生成器无需安装 Node 或保留 `node_modules`。仅有安装副本时会单独标记 `installed-manifest-only`，不声称重验了原始压缩档。

## 读懂结果

| 文件 | 内容 |
| --- | --- |
| `summary.json` | 生成状态、工具和来源元数据摘要、各锁文件摘要、目标及产品、依赖计数、问题、未在本轮校验的档案和需要人工复核的条目 |
| `inventory.json` | 每项版本、来源网址、角色、校验依据、摘要、原始许可声明、逐份许可文件的路径和摘要，以及项目自有资源清单 |
| `inventory.tsv` | 可按角色、目标产品、来源和校验方式筛选的明细表 |
| `package/` | 随包使用的第三方通知和按 SHA-256 去重的原文，含 Rust 标准库的 HTML 版权说明 |
| `review/licenses/` | 其余依赖独有的许可文本。与产品共用的文本只存一次 |
| `SHA256SUMS` | 除校验表自身外所有输出文件的 SHA-256，以输出目录为基准 |

`status = PASS` 表示清单生成和脚本内校验成功。请同时检查 `issues`、`archives_not_checked_this_run`、`supplemental_review` 和具体条目的 `notes`。非零退出表示无法核对输入或清单存在缺项。离线缓存缺失时按报错补齐后重新生成。该工具记录来源与材料，不代替发行许可审查。

### 依赖和角色

- Cargo 三份锁文件按包名和版本去重，重复项必须具有相同的注册表 SHA-256。工具将每份锁文件与 `cargo metadata` 的完整包集合交叉核对，再按目标平台解析普通依赖、构建依赖、过程宏和开发依赖。`roles` 是选定平台的路径，`all_platform_roles` 保留全平台视图。同一个包可能有多种用途。`fuzz:test` 仅用于测试。
- npm 按锁文件安装路径逐项记录。非开发依赖按产品依赖保守纳入，开发依赖标为 `desktop:build-test`。另将 Tailwind CSS、Vite、React 的 Vite 插件、esbuild、Rollup 和 Tailwind 的 Vite 插件按可能生成内嵌 CSS 或 JS 的来源计入 `desktop:generated`。`inBundle` 包关联到父档案及其内部路径。
- `selected` 表示本次需附带的来源。它反映依赖图和已识别的生成资产，不能推断链接器最终保留了哪些函数。宿主系统动态库、OpenSSH、浏览器运行时和外部验证程序需按部署方式另行登记。本清单不含外部参照软件。
- Cargo 与 npm 档案在读取任何许可文件前先核对锁定摘要。`sha256` 记录压缩档、已登记资源或说明文件的 SHA-256，具体对象由 `verification` 标明。安装副本只记录清单文件的 `manifest_sha256`。归档不保留主机路径或用户环境变量。第三方原文中的公开版权署名和许可联系信息按原文保留。

### 特殊来源和已知边界

- `tools/dependency_license_sources.json` 固定部分压缩档缺少的许可材料。`repository-commit` 指向包所对应的公开仓库提交。`same-vcs-commit` 取自同一提交的相邻包。`matching-plugin-release` 补充 Tauri 对话框插件同版本、同 SPDX 声明的完整许可。`winapi-parent` 采用绑定包构建脚本指向的上层项目许可，原包没有提交号。`SPDX-reference` 仅提供相应许可的标准参考文字，不补造版权人。`platform-package-release` 引用同版本父包许可，无法证明各平台二进制包附文逐字一致。
- 首次 Linux 合并包核对共登记 816 条，其中 517 个不同的 Cargo 包版本、283 个 npm 安装路径、6 份项目内第三方资产、9 个 WebView2 文件和 1 份 Rust 标准库说明。420 项纳入合并包，去重后 258 份文本。当前环境有 80 个其他平台的可选 npm 开发包缺少本地档案，另有 `fsevents` 的官方档案已在准备阶段单独按锁定完整性值核验并留存许可。上述 81 项均未纳入 Linux 合并包。
- `libfuzzer-sys` 的清单和说明将内嵌 libFuzzer 部分列为 NCSA，而所带 LLVM 文件头还引用 Apache-2.0 WITH LLVM-exception。测试材料保留两种说明。Apple 目标的 `objc2` 系列同时保留上游对 SDK 条款的提示，制作 Apple 发行物前需另行复核。
- Noto Sans Regular 的 Debian 版本和摘要见[字体来源说明](trace.md)，随包提供 SIL OFL 1.1。五个 shadcn/ui 组件逐项核对[登记表](../apps/desktop/shadcn-sources.tsv)中的本地文件摘要，同时保留原注册表 URL、日期和登记摘要。Sophy 窗口图标的 SVG、PNG 和 ICO 按项目自有文件登记。界面使用的 Lucide 图标保留上游同时涵盖 Feather 的许可原文。

## Windows 的 WebView2 加载器

本次按 [Microsoft.Web.WebView2 1.0.3800.47](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47) 的官方 NuGet 档案核对 `webview2-com-sys 0.39.1` 内的 x86、x64、ARM64 文件。三套 DLL、导入库和静态库共 9 份逐字节一致。NuGet 档案 SHA-256 为 `56c9f26bdd07916a2d1949fb58a5c7e434dfa1173577dca879206050c4e718db`。离线重跑会从已验证的 crate 内重新计算每个文件的尺寸及摘要，逐项与该档案的登记值比较。微软的 `LICENSE.txt` 和 `NOTICE.txt` 均按原文随 Windows 桌面清单提供，另可查阅[该版本的官方许可](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License)。

`x86_64-pc-windows-gnu` 本地安装时，将 `x64/WebView2Loader.dll` 放在 `sophy-desktop.exe` 同目录。核对尺寸 160,880 字节及 SHA-256 `86545b66cdb0603bc26b626fb9ad610cb6e71f28d468f5ea66df23b03dda96d5`。本版 MSVC 绑定按 `target_env = "msvc"` 选择 `WebView2LoaderStatic.lib`。加载器和浏览器运行时需分别考虑，详见[微软官方部署说明](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)。

桌面端另附两份 Inter 字体原件，Regular 和 Bold。程序同时核对字库、OFL 全文、界面控制器、声明、样式与背景纹理的[交付摘要](../specs/ui-kit.sha256)。两份字库的授权文字来自 `apps/desktop/src/ui/assets/OFL.txt`，并纳入生成的桌面依赖说明。其余设计资源记录原交付来源与[用途说明](../apps/desktop/src/ui/NOTICES.md)，不推断额外授权。
