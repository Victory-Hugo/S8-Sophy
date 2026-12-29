# Sophy 的 BEAST 工具导航与操作对照

点击左上角的 **Sophy** 返回首页。侧栏顶部按钮展开工具名称，悬停或键盘聚焦图标可查看用途。Settings 固定在底部。窄窗口中展开的侧栏暂时盖在工作区上，选择工具后自动收起。

| 侧栏工具 | 常用入口 |
| --- | --- |
| LogCombiner | 合并日志或后验树，逐文件选择 Burn-in，检查重采样与输出顺序 |
| Tracer | 在 Trace Files 中选择链，在 Traces 中选择参数。依次查看 Estimates、Marginal Density、Joint-Marginal、Trace。Advanced 下还有 Diagnostics 和 Distributions |
| TreeAnnotator | 给代表树或指定树加注释。顶部 Tree analysis 可切换到 Topology diagnostics |
| LogAnalyzer | 输出参数统计表，选择完整报告、BEAST X 短报告或 BEAST 2 单行报告 |
| Live Monitor | 查看正在追加的日志或树，跟踪多个任务 |
| Demography | 选择人口史模型，绑定日志参数和树文件 |

三个文件工具打开后都能直接添加文件。**Advanced** 打开可折叠的属性面板，**All options** 可查看 Rust 引擎提供的完整选项和说明。选择其他工具时，请留意同名输入在各工具中可采用不同的 Burn-in 和参数选择。选择输出路径后按 **Run**，检查输出格式、附加文件及本机或 SSH 目标，最后按 **Write files**。看到预览时尚未写出文件。

## LogCombiner

1. 先在 **File type** 中选择 **Log Files** 或 **Tree Files**。添加文件、拖放或输入路径，在导入检查中确认顺序。使用 SSH 时填写服务器路径。
2. 全局 **Burn-in** 可用 MCMC states、Trees / samples 或 Percentage of file。文件行中的 Default 跟随全局设置，直接编辑数值会对该行设置覆盖。恢复 Default 后该行重新跟随全局设置。
3. 复选框控制参与合并的文件。点击文件名高亮行，Shift 选连续区间，Ctrl 选不连续的行，macOS 可用 Command。**Fill down** 仅修改高亮行，按表中顺序从第一行复制 Burn-in 设置，包括跟随全局的选择。选单行后用上下移动按钮调整合并顺序。文件名有键盘焦点时，方向键移动选择，Shift 加方向键扩展选择，Ctrl+A 全选文件名。
4. **Resample strategy** 提供不重采样、按状态间隔重采样、每 N 个样本保留一个。状态间隔与记录条数含义不同。启用重采样后，互斥的 Thinning 恢复为 1。**Renumber output states** 默认请求从零开始单位步长编号。BEAST.app 图形版勾选后仍保留推断间隔的特殊行为可通过 All options 的 `--fx-gui-renumber` 复现。
5. 在 **Selection preview** 核对各链的读取数、Burn-in、抽稀、保留记录和首末状态。**Mappings** 查看列或标签顺序映射。逐记录来源表可在输出复核时另选。更多边界条件见[日志与树合并说明](io.md)。

## TreeAnnotator

先设 **Burn-in** 与 **Posterior probability limit**，再选 **Target tree type** 和 **Node heights**。选 User target tree 后启用 **Target tree file**。独立目标文件与用于统计的后验树列表分开填写。输入多份后验树时，每份仍可单独调整 Burn-in。

| 未指定方法时的规则 | Target tree type | Node heights |
| --- | --- | --- |
| Sophy | Maximum clade credibility tree | Mean heights |
| BEAST X 10.6 | HIPSTR | Mean heights |
| BEAST 2.7.8 | Maximum clade credibility tree | Common Ancestor heights |

以上是 Rust 引擎按兼容模式采用的默认方法。用户显式选择的值优先。切换 Method 不会重置用户的 Burn-in。新项目默认 Burn-in 为 10%，原版 X 初始窗口显示 0 个状态。

- **Low memory** 可在主界面直接启用。**Advanced** 中的 Height HPD intervals 接受逗号分隔的概率，Include heights density curve 控制高度密度估计。
- 已知后验树拓扑固定时可启用 **Fixed topology**。引擎逐棵核验保留树，如有冲突会报告错误。拓扑多样且需要控制候选分支内存时，可选 **External** 做精确的磁盘辅助 MCC、MSCC 或指定目标分析。这两种模式互斥，Low memory 可以配合其中一种使用。具体工作空间、输出限制与例子见[树分析说明](tree-guide.md)。
- 在 **Tree analysis** 选择 **Topology diagnostics** 后可提供 Reference tree，查看距离、自相关、链间比较和分支统计。切回 Tree annotation 可继续编辑原注释选项。

## LogAnalyzer

**All parameters** 控制是否分析全部参数。在参数列表中搜索、选择具体列可缩小范围。**Short report (BEAST X)** 可附加 Standard error、95% HPD 和 ESS。**One line per file (BEAST 2)** 按文件输出。报告形式影响写出格式，界面预览仍显示可核对的统计字段。

在 Full report 的 Advanced 中可选择 **Combined** 附加拼接链估计，或选择 **Independent** 分开报告不同的列集。Combined 需要匹配的状态步长，输出选长表 TSV 或 JSON。原版命令行拼写为 LogAnalyser，Sophy 的侧栏按本轮约定显示 LogAnalyzer。

## 原版窗口、源码和版本

在独立 Xvfb 会话中分别启动原版 LogCombiner 与 TreeAnnotator 的 Swing 和 JavaFX 窗口，查看初始状态，点击 Burn-in、Resample strategy、Target tree type、Node heights 等菜单核对排列和可选项。启动时使用空参数和独立用户目录，未读取研究数据。Java 仅用于原版对照。Sophy 的界面经既有请求结构调用 Rust。

| 对照版本 | 原版源码及入口 | 核对内容 |
| --- | --- | --- |
| BEAST X 10.6.0 | [LogCombinerDialog.java 第 59–203 行](https://github.com/beast-dev/beast-mcmc/blob/8691cf47e94334cb0548aed45da269955d78422c/src/dr/app/tools/logcombiner/LogCombinerDialog.java#L59-L203) | 文件类型、三种 Burn-in 单位、十进制、重编号、条件启用重采样、输入表、拖放、输出与 Run |
| BEAST.app 2.7.8 | [LogCombinerController.java 第 77–207 行](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/tools/LogCombinerController.java#L77-L207) | 重采样菜单、行编辑、文件选择和 Fill down 取首个选中索引，选中至少两行才启用 |
| BEAST X 10.6.0 | [TreeAnnotatorDialog.java 第 49–237 行](https://github.com/beast-dev/beast-mcmc/blob/8691cf47e94334cb0548aed45da269955d78422c/src/dr/app/tools/treeannotator/TreeAnnotatorDialog.java#L49-L237) 与 [TreeAnnotator.java 第 91–113 行](https://github.com/beast-dev/beast-mcmc/blob/8691cf47e94334cb0548aed45da269955d78422c/src/dr/app/tools/treeannotator/TreeAnnotator.java#L91-L113) | 状态和树数的切换、后验阈值、HIPSTR、MrHIPSTR、MCC、多数规则与用户目标、三种高度方法、HPD 和密度开关 |
| BEAST.app 2.7.8 | [TreeAnnotator.fxml](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/treeannotator/TreeAnnotator.fxml) 与 [Controller.java 第 53–138 行](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/treeannotator/Controller.java#L53-L138) | 百分比 Burn-in、MCC、MSCC、User target tree 与目标文件联动，动态注册高度方法及 Low memory |
| 两版 LogAnalyser | [X 第 186–232 行](https://github.com/beast-dev/beast-mcmc/blob/8691cf47e94334cb0548aed45da269955d78422c/src/dr/app/tools/LogAnalyser.java#L186-L232) 与 [FX 第 657–779 行](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/tools/LogAnalyser.java#L657-L779) | X 按状态、短报告及附加列，FX 按百分比、标签筛选和单行报告 |

版本和提交见 [references.tsv](../specs/references.tsv)。本地 JavaFX 启动器和运行环境来自 2.7.7，窗口与控制台标题显示 2.7.7。两份 `version.xml` 和启动日志中的 BEAST.base、BEAST.app 实际加载版本均为 2.7.8。原版窗口构件由原版软件产生，未复制其资产或计算代码。

## 开发复核

- [导航测试](../apps/desktop/tests/tool-navigation.test.tsx) 检查工具顺序、首页位置、侧栏状态和 Tracer 导出条件。[表单测试](../apps/desktop/tests/tool-model.test.ts) 检查高位状态整数、反向选择、Fill down、文件顺序与槽位、重采样互斥、兼容模式默认值。
- 在独立的临时前端集成目录中使用 Playwright Chromium 160.0.8195.19，向实际 `sophy worker --stdio` 发送请求。浏览器适配原生窗口事件，计算与写出全部由 Rust 完成。检查宽度 640、1100、1360 和 1440 像素下的布局、深浅主题、展开与收起，以及工具切换后的输入、参数和输出路径。窄窗口的结果在表单下方，可纵向滚动。
- 冻结输入来自 [tests/fixtures/inputs](../tests/fixtures/inputs)。三份日志按 `stats10.log`、`stats20.log`、`burn100.log` 排列，树按 `part1.trees`、`part2.trees` 排列。独立运行下表对应的 CLI 命令，同一工作目录内对输出用 `cmp` 逐字节比较。表中未列出的参数用 Sophy 默认值。短报告中的路径随工作目录改变。
- 这是组件集成检查。正式桌面包的启动、端到端性能与发布验收需由集成分支另行复测。

| 界面操作 | CLI 对应参数 | 字节比较 |
| --- | --- | --- |
| 三份日志逐文件 20%，Fill down，隔一条取一条，重新编号 | `combine --format native --burnin-percent 10 --chain-burnin 1:percent:20 --chain-burnin 2:percent:20 --chain-burnin 3:percent:20 --include-every 2 --renumber` | 一致 |
| 两份树，按状态间隔 1000，重新编号 | `combine --format native --trees --burnin-states 0 --resample 1000 --renumber` | 一致 |
| MCC 中位高度，阈值 0.1 | `annotate --format native --burnin-percent 10 --topology mcc --heights median --limit-frequency 0.1` | 一致 |
| 低内存 MCC | `annotate --format native --burnin-states 0 --low-memory` | 一致 |
| 以上一步的独立输出为目标树 | `annotate --format native --burnin-states 0 --low-memory --topology target --target annotated.tree` | 一致 |
| 三份日志，短报告附加 ESS | `analyse --format native --burnin-percent 10 --chain-burnin 1:percent:20 --chain-burnin 2:percent:20 --chain-burnin 3:percent:20 --short --ess` | 一致 |
| 前两份日志，Combined 长表 | `analyse --format tsv --burnin-states 0 --combined` | 一致 |
