# 轨迹分析的复验与差异说明

[用户手册](trace.md)说明运行方法。[上游清单](trace-discovery.tsv)和[命令矩阵](trace-matrix.tsv)按相同顺序列出版本入口、适用条件、输出和测试编号。`UP-X-AN-` 对应 BEAST X 的 LogAnalyser，`UP-FX-AN-` 对应 BEAST.app 的 LogAnalyser，`UP-TRACER-` 对应 Tracer 的发布 JAR。测试编号覆盖原版进程、Swing 事件、数值案例和 Rust 测试名。运行矩阵时每个条目另存精确参数。

## 复验命令

在项目根目录执行。原版仅用于开发对照，运行 Sophy 无需 Java、Python、R、X11 或原软件。请使用独立的新输出目录避免改写证据。

```sh
cargo test --locked --offline -p sophy-trace
cargo clippy --locked --offline -p sophy-trace --all-targets --no-deps -- -Dwarnings
cargo build --locked --offline --release -p sophy
python3 tools/trace_check.py --refs references --exe target/release/sophy --output reports/trace-ref
python3 tools/trace_history.py --refs references --exe target/release/sophy --output reports/trace-history --plots
python3 tools/trace_replay.py --trace reports/trace-ref --history reports/trace-history \
  --exe target/release/sophy --output reports/trace-replay
```

对照需要 Python 3.10 以上、R 及 `posterior 1.8.1`、`xvfb-run`、`xauth`、`pdffonts`、`pdftotext`。`--refs` 下使用 `jdk-21*/bin`、`launcher.jar`、`releases/lib/tracer.jar`、`releases/BEASTv10.6.0/lib/beast.jar`、`releases/app/lib/BEAST.app.jar` 和 `releases/base/lib/BEAST.base.jar`。各版本必须相互隔离。JAR 哈希保存在 `summary.json`，上游源码对应关系见 `specs/references.tsv`。

| 工具 | 验证内容 | 主要输出 |
|---|---|---|
| `trace_check.py` | 自带四组统计夹具，非零起点，常量和近常量，标签与布尔列，短链、自相关、多链和界面操作 | `commands.tsv`、`commands.jsonl`、`differences.tsv`、`summary.json`，每个进程的 `.out`、`.err`，及 `ui/ui.tsv` |
| `trace_history.py` | 40 条合成记录和同状态四叶树，16 种参数化形式，5 种 Skyline 选项，Skyride、SkyGrid、谱系数、密度，以及 9 组根高和坐标设置 | `comparisons.tsv` 逐格以原版浮点数为基准，`checks.tsv` 记录窗口菜单、剪贴板、导出表和 PDF 检查。`release/analysis.tsv` 保存控件和窗口状态 |
| `trace_replay.py` | 用前两步合成数据逐条运行命令矩阵，校验条目编号一一对应 | `cases.jsonl` 带 `argv`、`discovery_ids` 和 TUI 配置入口。这里只生成终端重放输入，交互按键和导出结果另行测试 |

`trace_Probe.java` 对同一份日志分别载入三个发行版的统计类，直接保存未舍入值。AICM 由固定种子的 1000 行重采样索引驱动。`trace_Chooser.java` 在未传位置参数时实际操作选文件窗口。`trace_Tracer.java` 的 `gui` 入口启动原版应用，设置独立偏好存储，执行文件选择、默认和显式烧入、切换类型、重载、移除、多选与组合、筛选和清空、图形设置、复制及文件导出。帮助与网站只读取本地 URL，避免外部访问。`trace_History.java` 启动各分析对话框，向共同视图追加图层，并打开独立重建窗口。脚本等待原版计算和显示完成后读取每个图层的未舍入值。

常规数值核对限差为 `1e-10 × max(1, |参考值|)`，时序量和现代诊断采用相对误差 `1e-6`，零值采用绝对误差 `1e-10`。保留数、原始状态、标签和窗口个数精确比对。显示抽样的散点与原版采样索引比较，关闭显示抽样后逐个验证全部配对点。Java 的非有限结果在 JSON 中对应空值。各项失败写入差异表，整轮不通过时进程以非零值退出。

## 桌面分面与 SkyGrid 的回归检查

`tools/windows_plot.py` 通过 Windows WebView2 运行桌面程序，使用已有 77 列日志的本地副本，保留所有数值和原始状态，去掉 Tracer 无法在多链拼接处读取的注释。检查三参数的独立坐标、图例筛选、缩放、相对直方图、密度图、Trace 分行和 SkyGrid。路径中含空格，逐项核对自动填充的目录、实际写出的文件及输入文件哈希。按下导出按钮时改变轨迹容器宽度，验证延迟的预览刷新不会中断点击。

原版窗口对照可用 `tools/trace_History.java` 的 `--skygrid` 入口，配合原版 Tracer JAR 和 `tools/trace_Tracer.java` 在独立显示器上运行。该入口记录原版保留范围、每格五列未舍入值、轴刻度范围和根高标记。开发验证工具 `tools/verify_plot.py` 对照同一个去注释日志的 SHA256，核验每个保留状态和各项摘要，再读取 SVG 和 PDF 的实际坐标、填充、描边和轴长。PDF 检查使用本机的 [PyMuPDF](https://pymupdf.readthedocs.io/) 1.28.2（AGPL-3.0 或商业许可），仅供开发验证，应用和交付包不含该依赖。SVG 顶点写入到 0.001 磅，PDF 路径复核容差为 0.001 磅。数值对照沿用 `trace_history.py` 的容差。

原版 Tracer 1.7.2 的 `TemporalAnalysisPlotPanel` 在构造图层时传入均值、中位数，`AnalysisData` 的形参顺序为中位数、均值。兼容模式在 SkyGrid 的 Median 视图按原版画根高均值标记，在 Mean 视图画根高中位数标记。主曲线和根高统计表仍按各字段本义报告，Sophy 模式的根高标记按同名统计量绘制。

## 原始行为、复现与处理

以下文件名相对于对应的合成对照目录。兼容模式保留统计口径，读写错误和无数据情况会明确上报。

| 场景 | 最短复现或记录 | Sophy 的处理 |
|---|---|---|
| FX 完整报告短列名 | 用 `tests/fixtures/inputs/stats4.log` 运行 `-b 0`，短列名 `x` 导致 `StringIndexOutOfBoundsException`，见 `fx-short-label.err` | 输出可用数值，另以 `TraceProbe` 取格式化前的参考值 |
| X 参数歧义 | `-s` 单独使用与 `-short -s` 的解析不同，见 `x-s-ambiguous`、`x-s-qualified` | 使用明确的 `--short` 和 `--std-err` |
| 列重排、缺失、空选区、过量烧入 | `fx-tag-missing`、`x-burn-excess`、`fx-excess` 及 `reports.rs` | 先检查输入和参数集合。按名对齐，无法解释的请求中止并指出列或链号 |
| Tracer 分类条件 | `ui.log`，将 `theta` 设为 [23,26] 并选 `category` 的 red、blue，原版弹出 `There is no value left after all filters are applied !` | 存档 `ui/multi-filter.error` 和 `ui/multi-filter.stale.tsv`，依据原始标签和状态独立计算交集。另有两个连续范围的成功原版对照 |
| Tracer 原始轨迹导出 | `ui.log` 有 90 行、步长 1000，`File / Export Raw Data` 只写出 1 行，见 `ui/raw.tsv` | 逐行导出原始状态及索引，明确区分原始和已选记录 |
| 箱线与混合联合图导表 | 单列 Box and whisker 或实数和分类 Joint-Marginal，在 `ui/ui.tsv` 中 `export` 记录为 `NullPointerException` | 导出组名及数值边界，独立检查分组、配对数和须端 |
| 组合选择与隐藏菜单 | 审计单选、多选、组合、Temporal 以及独立窗口，并以 `javap -p -c` 检查 `AnalysisMenuFactory`、`TracerApp` 和 `TemporalAnalysisFrame`，见 `jar-access.out` | 发行版未提供 Extended Bayesian Skyline、Add Extended Bayesian Skyline 和 Trait Through Time 的可见菜单入口。清单单列不可达证据 |
| Tracer 常量根高 | 版本模式下分位数和 HPD 为零 | 用 `--max-height mean` 或正的固定值，科学模式按实际常量汇总 |
| 参数化两时期与指数逻辑斯蒂 | `release/two-epoch.tsv` 体现 n2 被用作第二增长率、rate2 被用作切换时间。`release/exponential-logistic.tsv` 体现前一条样本增长率参与下一条的形状计算 | Tracer 模式记录告警并重现。Sophy 使用当前样本的正确参数和连续切换点 |
| Bayesian Skyline | 指数分支包括增长率图均为空，线性分支缺最后一组。见 `release/skyline-exponential-rate.tsv` 和 `release/skyline-linear.tsv` | Tracer 记录警告与空格。Sophy 计算完整区间，指数按 log 规模插值，增长率为每段对数规模之差除以跨度 |
| SkyGrid | 取首条原始截点，在 log 尺度求均值、中位数及 HPD 再取指数。时间范围超过截点时可能重复末节点 | Tracer 保留原生网格。Sophy 使用逐样本截点，在规模尺度逐格汇总 |
| 时间轴、密度和谱系 | 回溯轴手工下界被忽略，回溯密度值在原版全映射到最年轻样本时间，谱系数视全部叶为同一时间 | 兼容模式在结果中给出警告。Sophy 按选择的时间方向转换每个样本，并考虑每个叶的采样时间 |
| 原版 Swing 绘图并发 | 旧图可见时工作线程追加图层偶发 `JChart.resetPlots` 并发修改异常 | 在追加期间暂时隐藏旧窗口，等待原版重新显示后再读图。检测事件线程异常，失败即记录。JDK 21 在 Linux 报出的 `APP_ABOUT` 平台适配警告另留原文 |

## 图形复验

`matrix-plots.tsv` 和 `across-matrix-plots.tsv` 按原版图形对象逐格读取 x、y 样本，并调用实际绘制函数所用的 `dr.stats.DiscreteStatistics.covariance`。`jar-correlation.out` 保留该调用的字节码证据。原版两文件各两列时先存第一份文件的 4 个格，再存全部 16 个格。验证先检查 20 个原始对象，再按名称对齐末尾的完整矩阵。原版导出面板文本只包含第一格的输入数据。Sophy 提供全矩阵结果。跨文件步长或初始状态不一致时使用状态交集，避免将不同时刻的样本误配。

PDF 写出后只对同一资源字典中的命名引用行排序。以交叉引用表确定对象边界，遇到流即停止，保持字典总字节数和所有对象偏移不变。测试覆盖多个进程的重复导出、压缩流保护、交叉引用偏移和重复排序幂等性。如一个页面需要多种字体，字体对象分配仍可能因渲染库顺序而变化，需另核对字形与整页渲染。

## 时间边界

下面的入口是原版统计阶段的测量驱动。输入只能是专用测试日志。正式运行由统一基准脚本调度，避免与编译或其他基准竞争。

```sh
mkdir -p reports/trace-bench/classes
references/jdk-21*/bin/javac -cp references/releases/lib/tracer.jar \
  -d reports/trace-bench/classes tools/trace_Tracer.java
xvfb-run -a references/jdk-21*/bin/java \
  -Djava.util.prefs.userRoot=reports/trace-bench/prefs \
  -cp references/releases/lib/tracer.jar:reports/trace-bench/classes \
  tracer.application.TraceDriver bench INPUT.log BURN_STATES reports/trace-bench/stats.tsv
```

`TRACER_READY` 表示空白主窗口已创建并同步，记录启动时间、Java 版本和实际加载类来源。`bench` 入口按原版工作线程顺序直接调用同一发布包的 `LogFileTraces.loadTraces`、`setBurnIn` 和所有列的 `analyseTrace`，避免交互式默认烧入触发重复分析。`TRACER_RESULT` 中 `parse_ns` 截至读取完成，`ready_ns` 截至所有列统计完成，`closed_ns` 截至未舍入参考表写完并关闭，三者均自导入前的单调时钟起算。显式烧入用状态，另存默认状态数和实际记录数。交互式导入路径另由 `gui` 独立重放。这个分阶段计时应与端到端墙钟、峰值内存及结果等价性一起报告。

## Rust 调用

应用统一使用 `sophy_service::run(&Request, &Context, &mut dyn Write)`。`sophy_trace` 提供 `SPECS`、`run`、`summarize`、`marginal`、`bootstrap_indices` 和 `diagnostics`。统计库既不操作终端，也不依赖 TUI、CLI 或未来 GUI。已选择的各链用 `&[&[f64]]` 传给 `diagnostics`，第二个参数显式控制是否截取等长前缀。单链传统时序统计使用直接求和。现代多链 ESS 对长链和较深滞后使用补零傅里叶变换，零填充至少为每个分裂序列长度的两倍，逆变换按长度归一，保持各链边界。

## 发行版操作入口复核

[不可达、禁用与平台限定项](trace-unreachable.tsv)逐项给出源码位置、验证方法和其他入口检索结果。每次执行 `trace_check.py` 都会对发行包中全部 181 个 `tracer.*` 类运行 `javap -p -c`，结果见 `jar-all.out`。方法声明数和实际调用次数分列保存在 `jar-entries.tsv`。阳性对照 `getAddBayesianSkylineAction` 有两处调用。另查启动器清单、所有 main 方法和服务注册，并通过独立进程执行 TracerApp.main 和两个 InstantiableTracerApp 启动接口。该检查范围为正式发行包可达操作，不含外部程序通过反射任意调用私有方法的行为。

下表每列编码按 `empty`、`single`、`paired`、`temporal`、`multiple`、`combined`、`removed`、`constant.window` 排列。前七项是主窗口的空状态、单列、双列、创建时间窗口后、选择两个文件、选择合并行、移除一个文件后。最后一项是独立时间窗口。1 表示启用，0 表示禁用，短横线表示该菜单没有此项。原始记录见 `ui/ui.tsv` 和 `release/analysis.tsv` 的 `kind=menu` 行。

| 操作 | 观察到的状态 |
|---|---|
| New、Print、Exit、Copy、Preferences、About、Help、Website | 11111111 |
| Import | 1111111- |
| Reload | 0111101- |
| Export Data Table、Export PDF | 01111111 |
| Export Raw Data | 01111110 |
| Page Setup | 10000001 |
| Cut、Paste、Delete、Select All、Find | 00000000 |
| Demographic、Bayesian Skyline、GMRF Skyride、Conditional Posterior | 01111110 |
| SkyGrid、Lineages Through Time | 0111111- |
| Create Temporal Analysis | 01101110 |
| Add Demographic、Add Bayesian Skyline、Add Time Density | 00011110 |

菜单是否启用和操作是否成功需要各自核对。多选两个文件时，人口史、Skyline、Skyride 和 SkyGrid 在点击后提示仅可选择一个追踪集合。Lineages 和 Time Density 给出相同警告后仍会继续弹出配置窗口。条件筛选多选时拒绝，选择合并行时提示将作用于所有文件。驱动记录并取消这些对话框，等待事件完全退出后再测试下一项。

参数名只有单一集合选中时可编辑。文件烧入可修改，合并行烧入不可编辑。单独的 `rename` 进程修改第一个参数名，保存改名后的原始模型和未舍入统计量。原版频率面板刷新曾在索引 -1 处抛出异常，见 `rename.out`。Sophy 使用原名计算、按新名称导出。合成的 `ui.log` 有 90 行，末状态 89000。嵌入入口虽在读文件前指定了 2500 状态烧入，加载后实际烧入为 8900 状态，即丢弃 8 行，和直接传入路径启动一致。数值对照以实际保留行为准。Sophy 显式传入 `--burnin-states 2500` 时在此日志上丢弃 2 行。
