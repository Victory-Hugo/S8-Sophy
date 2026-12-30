# Sophy 0.0.1

Sophy 用于分析已经生成的 MCMC 日志和后验树。可以从桌面窗口看轨迹，在 SSH 终端监控多链，也可直接把同一份 JSON 请求放进批处理作业。统计、树计算、监控和文件导出都由同一套 Rust 库完成。

## 打开应用

| 平台 | 桌面 | 命令行与终端工作区 |
|---|---|---|
| Linux 图形会话或 WSLg | `./bin/sophy-desktop` | `./bin/sophy --help` 和 `./bin/sophy tui` |
| Windows x64 | 双击 `bin\sophy-desktop.exe` | 在 PowerShell 使用 `.\bin\sophy.exe --help` 或 `.\bin\sophy.exe tui` |
| 远程 Linux 服务器 | 本机桌面打开 **Settings → Compute location** | 服务器只需对应版本的 `sophy` 和已有的 SSH 服务 |
| macOS 12 及以上 | Apple 芯片选择 arm64，Intel 选择 x86_64，解压后打开 `Sophy.app` | `./bin/sophy --help` 和 `./bin/sophy tui` |

在解压后的目录或项目根运行。Linux 终端版可单独复制到用户的可执行目录。Linux 桌面还需要图形会话、GTK 3、WebKitGTK 4.1 和字体。Windows GNU 版请把 `WebView2Loader.dll` 与桌面程序放在同一目录，并安装 WebView2 Runtime。运行本地分析不需要 Java、R、Python、Node.js 或原版分析工具。

**先看一条链**。在 **Home** 选择 **Choose files**，选取 `tests/fixtures/inputs/stats10.log`，或把自己的 Delphy 日志拖入窗口。在 **Review files** 核对表头后点 **Import files**。在 **Traces** 选参数，调整标题行的 **Burn-in**，查看右侧 ESS 和 95% HPD，点 **Detail** 核对逐链数值。用 **Add files** 或 `Ctrl+I` 加第二条链。链长不同时会显示无法计算的原因。只有明确选择 **Use equal chain prefixes** 才截取等长前缀。小夹具用于核对操作和算法，不能据其判断真实链的收敛情况。

- [桌面端十个页面、目录、快捷键、图表和项目管理](desktop.md)
- [SSH 远程计算、身份检查、断开与恢复](ssh.md)
- [读写、输入选择、逐链合并与 Delphy 时间语义](io.md)
- [轨迹、统计与种群历史](trace.md)
- [代表树、固定拓扑、低内存外排与拓扑诊断](tree-guide.md)
- [请求、进度、结果和重放契约](contracts.md)

## 在终端运行

以下示例使用 POSIX shell。命令从项目根或发行包根运行。输出请用新文件名。

```sh
export PATH="$PWD/bin:$PATH"
sophy --version
sophy analyse --compat beastx --burnin-samples 0 tests/fixtures/inputs/stats4.log
sophy tui --config docs/examples/trace.json
```

同一份四行数据按 BEAST X 口径的中位数为 2，95% HPD 为 [1, 100]。把参数换成 `--compat beast2` 时分别为 3 和 [1, 3]。保留样本相同，偶数长度的中位数和区间窗口约定不同。复验旧分析时要记录软件版本、烧入单位及兼容口径。

| 命令 | 用途 | 可重放配置 |
|---|---|---|
| `analyse` | 逐链统计、分位数、HPD、ACT、ESS、R̂、MCSE 和批量报告 | [analyse.json](examples/analyse.json) |
| `trace` | 指定参数，查询轨迹、条件后验、边际和联合分布、自相关及相关矩阵 | [trace.json](examples/trace.json) |
| `demography` | 参数化历史、Skyline、Skyride、SkyGrid、谱系数和时间密度 | [demography.json](examples/demography.json) |
| `combine` | 逐链烧入和抽稀，预览选择，重排日志列，重映射树的标签编码并保存来源 | [combine.json](examples/combine.json) |
| `annotate` | 寻找代表树或使用目标树，汇总高度、支持度、性状和区间 | [annotate.json](examples/annotate.json) |
| `treetrace` | 比较链间分支频率，计算 RF 距离、Fréchet 自相关和全配对树 ESS | [treetrace.json](examples/treetrace.json) |
| `monitor` | 追踪追加记录，按截止点保存可重放快照 | [monitor.json](examples/monitor.json) |
| `tui` | 打开终端工作区。通过 `--action annotate` 等指定任务及其选项 | 共用上述请求 |
| `completion` | 输出 shell 补全脚本，如 `sophy completion bash` | 无 |
| `worker --stdio` | 由桌面端通过系统 SSH 启动，按行接收协议请求，输入结束自动退出 | [远程协议](ssh.md) |

每个子命令均有 `--help`。例如 `sophy annotate --help` 列出拓扑、属性、阈值和导出选项。CLI 配置用 `sophy trace --config docs/examples/trace.json` 读取。用 `--save-config run.json` 保存生效请求，显式命令行参数优先。桌面项目另存界面布局和路径引用，**CLI request** 用于在窗口与命令行间交换计算请求。

## 分析已有的 Delphy 输出

下面用 `a.log`、`b.log`、`a.trees`、`b.trees` 代指自己的文件，列名须以实际表头为准。机器输出默认写到标准输出。建议先查看预览中的链号、来源和状态范围。

```sh
sophy analyse --input-format delphy --burnin-percent 10 --format tsv a.log b.log
sophy trace --input-format delphy --column numMuts --panel trace \
  --common-prefix --burnin-percent 10 --pdf mutations.pdf --svg mutations.svg \
  --panel-data mutations.tsv --save-config trace.json a.log b.log -o trace-results.json
sophy monitor --follow --interval-ms 1000 --column numMuts \
  --trees a.trees,b.trees --burnin-percent 10 a.log b.log
sophy combine --preview --burnin-percent 10 --chain-burnin 2:samples:50 a.log b.log
sophy combine --trees --burnin-percent 10 --renumber --mapping origins.tsv \
  a.trees b.trees -o merged.trees
```

静态读取建议先等采样器关好文件。实时模式暂存末尾半行、残缺 UTF-8 或尚未结束的树。按链、重启分段和原始状态配对不同频率的日志与树。替换、截断和状态回退会标记受影响的链。查看该链的错误并分段重新打开，避免拼接不同运行。重新编号后请保留来源表。年份、相对高度、分支长度和突变位置的单位应分别核对。

### 处理大树

固定拓扑时用 `--fixed-topology`。它逐树校验分支集合，省去候选拓扑选择，按预算处理节点统计。任何保留样本与指定拓扑不符都会报告错误。只有确定拓扑固定时才选择这个模式。输入已经烧入时显式使用 `--burnin-samples 0`，避免再次丢弃样本。

```sh
sophy annotate --fixed-topology --topology mcc --heights mean \
  --memory-limit 256MiB --temp-limit 12GiB --temp-dir ./scratch \
  --format native --tree-summary selection.json fixed.trees -o result.tree
sophy annotate --external --topology mcc --heights ca \
  --memory-limit 4GiB --temp-limit 160GiB --temp-dir ./scratch \
  --format native --tree-summary external.json posterior.trees -o ca.tree
```

先准备可写的临时目录，并按数据规模和并发作业留出余量。拓扑变化时，外排 MCC 和 MSCC 用排序和精确成员比较计算分支频率，再按原始次序评分。共同祖先高度与分支出现时的条件高度具有不同含义。精确 HPD 需要保留或分批回读相关取值。外排会增加磁盘开销，尤其在十万叶量级。全配对树 ESS 的距离数随树数平方增长，建议先评估计算和矩阵输出成本。参见[大树运行建议](tree-guide.md)。

## 选择规则和输出

- `--input-format auto` 独立于 `--compat sophy`。前者指定输入方言，后者决定算法及默认值。可按任务选择 `tracer`、`beastx`、`beast2`。支持的服务名、并列策略与原版差异见各模块说明。
- 一般科学分析默认舍弃每链前 10%。各版本的统计、树汇总和合并有各自默认值。明确指定一个 `--burnin-percent`、`--burnin-samples` 或 `--burnin-states` 可消除歧义。链号从 1 开始。链级覆盖先于全局设置，随后抽稀，`--thin 1` 保留全部剩余记录。
- JSON 适合程序读取。表格用 `--format tsv`，合并和完整树文件用 `--format native`，监控连续快照按行写 JSON。不可计算的诊断量保留空值及原因。链内 ESS、汇总 ESS 与跨链秩归一化诊断不能互换。不能从 ESS 单一指标判定收敛。
- 输入支持 gzip。输出文件名以 `.gz` 结尾时压缩。标准输入使用单个 `-`，多遍处理需用临时空间。写出前检查输入身份和目标冲突。拒绝覆盖已有文件，包含硬链接和符号链接。管道失败时丢弃已收到的部分数据。
- 默认使用操作系统报告的可用并行度，内存预算 4 GiB，临时空间上限 16 GiB，默认临时目录取自操作系统。用 `--threads`、`--memory-limit` 和 `--temp-limit` 调整。内存预算用于规划工作缓冲，进程 RSS 另含运行库、线程栈、窗口和图形进程。
- 进度与错误走标准错误。终端颜色支持 `--color auto|always|never`，进度支持 `--progress=auto|bar|json|off`。需要分析时序时用 `--timings`。退出码 0 为成功，2 为参数或请求错误，3 为输入或一般 I/O 失败，4 为资源不足，5 为计算错误，130 为取消。

## TUI 键位

运行 `./bin/sophy tui --action monitor a.log b.log` 同时监控两条链。也可以先打开空工作区，按 `Insert`，用空格勾选多个文件，再回车应用。默认读取所有数值参数，按 `v` 从表头选列，大写 `A` 恢复全部。[完整终端指南](terminal.md) 介绍多文件粘贴、逐链 Burn-in 和 Tracer 四个分析标签。

| 区域 | 按键和操作 |
|---|---|
| 任务 | 左右切换任务，`0` 首页，`1` 到 `7` 直达工具，`Enter` 只读预览，`r` 刷新，`Esc` 取消 |
| 文件 | `Insert` 或 `Ctrl+O` 选文件，`i` 多行粘贴，`F6` 文件焦点，`d` 移除文件 |
| 设置 | `Tab` 切换表单，上下选择字段，`Enter` 编辑或切换，`Ctrl+U` 清空，`Esc` 放弃，`L` 深浅色，`M` 鼠标 |
| 选择 | `c` 切换兼容口径，`b` 在 0% 与 10% 间切换，`B` 精确设置烧入，`v` 选列 |
| 结果 | 上下移动，`PgUp`、`PgDn` 移动一屏，`Shift` 加左右横滚，`/` 搜索，`s` 排序，`t` 原始输出，`[` 和 `]` 翻页 |
| Tracer | `F1` 到 `F4` 切换分析，拖选或按 `Shift+↑↓` 多选，空格标列，`m` 应用，`a` 查看轨迹，`D` 展开，`X` 导出当前图 |
| 监控 | `+` 和 `-` 缩放，`p` 暂停或恢复画面，`n` 下一参数，`g` 切换曲线，`C` 切换左侧统计表对应的链 |
| 重放与导出 | `o` 选输出，`x` 执行并写文件，`e` 保存请求，`!` 查看等价命令，`?` 帮助，`q` 退出 |

## 复验

在源码工作区并准备好锁定依赖后，`bash tools/offline.sh` 运行无网络回归。`python3 tools/acceptance.py` 执行包含发行包对照、真实数据匿名核验、图形交互、长时测试、九组正式性能测量及本地打包的验收流程。两者的环境和数据前提见[构建与验收](build.md)。正式结果随证据包中的 `reports/FINAL.md`、逐项覆盖表和原始记录提供。时间和内存依硬件、缓存、输入属性和拓扑差异而变。负载生成公式见[工作负载](workloads.md)。
