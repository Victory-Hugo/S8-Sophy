# Sophy 桌面端交互测量方法

本轮比较的是已加载工作区里的交互。基线来自 `ba97a7c8f2` 的桌面 release 二进制。原版为 `specs/references.tsv` 固定的 [Tracer 1.7.2](https://github.com/beast-dev/tracer/releases/tag/v1.7.2)，由项目保存的未修改 JAR 和 JDK 21.0.13.1+2 启动 Swing 窗口。测试机运行 Linux x86-64，使用 Core i7-13700K，系统可见 24 个逻辑 CPU，WebKitGTK 为 2.52.6，Xvfb 为 21.1.12。独立 X11 屏幕为 1600 × 1000，应用窗口为 1440 × 900。每个测试进程组的 cgroup 上限为 2400 MiB，禁用交换。Sophy 使用实际 Tauri 窗口及其 Rust 引擎。本轮在 WSL2 的虚拟显示环境下测量，结果不能直接外推到 Windows 桌面、macOS 或专用显卡。

## 同一批多链日志的四组工作负载

| 横轴 | 每链移除 | 每链保留 | 七链合计 | 用途 |
|---|---:|---:|---:|---|
| 原始状态 | 740 | 1,261 | 8,827 | 主要工作负载 |
| 原始状态 | 0 | 2,001 | 14,007 | 同一批多链日志的全部样本 |
| 等距副本 | 740 | 1,261 | 8,827 | 三方可比的交互测量 |
| 等距副本 | 0 | 2,001 | 14,007 | 三方测量全部样本 |

七份既有输出只读快照，每份都有 77 个参数、2,001 行记录。全部样本组比主要工作负载多 58.7% 的保留样本，源文件大小与链数相同。原始状态间距有两种。Tracer 的 `LogFileTraces.loadTraces()` 在七份原始快照上均拒绝该间距，因此原时间轴上的 Tracer 耗时无可比值。为了检查相同样本的界面延迟，单独做了一组临时副本。仅将数据行第一列写成从零开始的行号乘以 1,000，逐文件校验除第一列数值之外全部字节的 SHA-256，包含注释、列名、77 列参数值和原始行序。三方在这一组读取相同的副本，仍按保留行数对齐。该组不能用于论证原始时间轴上的 ACT、间隔或状态边界语义。测试退出时清理临时副本，原始像素只保留在内存中。

另取已有的较大等距原日志，其 131 个参数和 47,573 个样本完整保留。在同一源日志的两份字节一致的归档中只使用一份。单链组使用原件的逐字节快照，三方均读取相同文件。另加七段显示压力测试，将该条链按原始顺序拆成 6 段各 6,796 行和末段 6,797 行，不改变状态、参数或次序，重拼后校验与原始 SHA-256 相同。七段的统计结果仅用于验证 Sophy 两版的一致性，它们来自同一条链，不具备独立链的统计含义。原版不参与这个额外的分段压力测试。

## 输入和完成时间

1. Sophy 使用文件导入控件，配置按样本计数的 Burn-in 并打开 Detail。Tracer 使用 [多文件加载流程](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/application/TracerFrame.java#L1308-L1321) 中的原版读取、分析和添加文件方法。此数据的第一个整数参数在立即添加时可触发 `FrequencyPanel` 的空指针异常。测试驱动等待原版分析器生成频数表再调用 `addTraceList`，保留原版代码和绘图逻辑。等待全部链及 Combined 统计完成，逐文件逐列确认保留样本数，多链时选中全部七个文件。原版前端此时按链比较，Sophy 还显示汇总统计。三方显示内容和绘制复杂度并不完全相同。加载阶段不计入交互延迟。
2. 参考 [Tracer 的列表选择事件](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/application/TracerFrame.java#L207-L240) 和 [四个标签页更新逻辑](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/TracePanel.java#L63-L88)，在同一打开的窗口内操作。按文件原始顺序预热第 2 至第 5 行，再循环选择 25 遍，共 100 次。旧版 Sophy 的主图为 Trace，同时显示摘要和后验分布。新版与原版 Tracer 分别在 Estimates 和 Trace 中各测 100 次。分别进行 20 次已访问页面切换和 20 次工具与首页切换，缺少对应交互时单列说明。
3. 选定目标位置后先悬停 80 毫秒。计时从 XTEST 发出左键按下事件之前开始，使用单调时钟。按下和弹起之间没有人为等待。通过 XGetImage 从根帧缓冲读取实际显示区，以选中行高亮及结果区分别首次符合预热图像为终点。Sophy 同时检查 Mean 与当前图形的局部区域。Tracer 的 Estimates 多链检查统计表和区间图，单链检查统计表与直方图。Trace 检查纵轴及纵贯图面的采样区域。页面切换比较工作区多处图形和文字。两类区域可能在不同轮次刷新。总体就绪时间对每次点击取高亮与结果出现时间的较大值，随后再求中位数与 P95。两项原始时间都单独保留。结果反映虚拟屏幕上可见的更新，未包含物理显示器的扫描输出。读图轮询间隔单独记录，耗时未扣除探针开销。
4. 为适应描边微小变化，比较每个颜色通道的高四位。阈值固定为该区域与任一其他预热状态的最小汉明距离的八分之一。每个目标要求至少一个与其他全部目标相差至少 12 位的区域。原版 Tracer 14,007 行的两个目标在区间图探测区内具有相同像素。对此类公共区域要求完全相等，并且必须有独立的可区分区域同时满足条件。缺乏有效区分、点击前已满足目标、超时或选错行均中止。每次切换后再校验控件状态。Sophy 核对 Mean、95% HPD、ESS 以及每条链各自的保留数、Mean、Median、SD、MCSE、95% HPD、ESS，七链共 52 个未舍入字段，精确对照同版本 Rust CLI。新旧版结果再按相同横轴和截取方式核对这些字段的摘要哈希。计时轮的对照范围限定于这四个参数，另做全部参数遍历。
5. 另做按住左键的试验，每个页面 20 次。按下到高亮上屏单独计时，保持至少 160 毫秒，确认选择已更新且分析标题仍为前一参数。松开后再次计时至新结果出现。按住试验单独报告，主要点击数据始终使用按下即松开的实测时间。
6. 拖选前用按住左键时七种连续选择区间的实际画面校准。以每秒 60 个移动事件连续上下拖动 2 秒，输入不等待绘制。记录识别到的选中区域变化次数和时间。该值是屏幕上不同区间的可见更新率。与显示器刷新率、浏览器内部帧率的定义不同。拖动完成后保持三行选中并检查释放后的状态。用 inotify 观察独立快照的文件打开事件。Sophy 另记录按住期间的 IPC 操作名称。
7. 每 10 次记录应用进程的 PSS 和 RSS，Sophy 合并桌面程序、WebKit 内容及网络进程，Tracer 记录 JVM。空闲 1.6 秒后再采一次。PSS 按共享比例分摊物理页。cgroup 峰值还包含测试工具、Xvfb 及被记入该组的文件缓存。两者对共享映射的计费不同，峰值可能低于应用 PSS。在主要工作负载上新开一个进程，分别在两个页面追加 400 次连续切换，报告每百次的 PSS 区间和差值。短期测试只能发现本轮的增长趋势。
8. 每个 P95 取升序样本的第 `ceil(0.95 × n)` 项，中位数用通常的中间两项平均法。没有剔除高延迟样本。Sophy 的 IPC 与 DOM 诊断在计分完成后另做四次慢速单击，借助页面内 fetch 观察器记录调用名、时间、图形宽度和应答字节数，并显式用一次目录查询验证观察器有效。该查询排除在诊断计数之外。

## 数值与采样点复核

计时之外运行独立诊断。逐列读取全部 77 个参数，检查按链移除 740 行与保留全部样本两组，分别用 4 列像素和 512 列像素生成工作区输出。每组都在两个版本的 Rust CLI 中重放。以原始状态落入的像素区间分组，分别检查 Burn-in 与保留部分的首点、末点、最小值和最大值，按原始顺序去重，极值并列时取最早记录。核对点的状态、浮点值、顺序和分段，浮点值比较二进制表示。跨宽度只排除宽度本身和已独立验证的两类折线，其他字段包括完整密度曲线和诊断结果都参与比较。跨版本允许新增字段，原有字段必须全部保留且精确一致。

另在两版原生桌面窗口中按顺序滚动并逐个点选 77 个参数，真实读取已渲染摘要和 Detail 逐链表的未舍入字段，分别与同版命令行逐项比较。两档 Burn-in、每参数 52 个标量或区间，共 8,008 个字段。再跨版本核验两组输入散列和全部公共字段的摘要散列。新版还单独核对汇总 Median、SD、MCSE、R-hat 和左侧参数表的 Mean、ESS，按相同两组共 924 个附加字段。

## 如何复核

在各版本可执行文件、固定 JAR、JDK 和只读日志可用的项目目录中执行。使用独立的空输出目录，脚本拒绝覆盖已有结果。测试需要 Linux cgroup v2、Xvfb、XTEST、WebKitWebDriver，以及现有桌面验收工具的 Python 环境。命令中的四个路径变量分别指向对应 release 构建的 `sophy-desktop` 和 `sophy`。各组依次运行，避免与编译或其他基准并发。普通交互比较需要 100 次切换和 20 次切页，缩短轮次的诊断不会通过完整报告校验。

```bash
set -eu
export PYTHONPATH="$PWD/.local/python:$PWD/tools"
out=reports/inspection/recheck
mkdir -p "$out" scratch
sophy_interaction_probe() {
  bash tools/guard.sh 2400 bash tools/desktop-test.sh "$@"
}
for app in before tracer after; do
  args=()
  if [[ $app == before ]]; then
    args=(--desktop "$OLD_DESKTOP" --cli "$OLD_CLI")
  elif [[ $app == after ]]; then
    args=(--desktop "$NEW_DESKTOP" --cli "$NEW_CLI")
  fi
  for axis in raw index single segments; do
    if [[ $axis == segments && $app == tracer ]]; then continue; fi
    burns=(740 0)
    if [[ $axis == single || $axis == segments ]]; then burns=(0); fi
    for burn in "${burns[@]}"; do
      sophy_interaction_probe tools/ui_performance.py --app "$app" "${args[@]}" \
        --axis "$axis" --burn "$burn" --out "$out/ui-$app-$axis-$burn.json"
    done
  done
  if [[ $app != tracer ]]; then
    sophy_interaction_probe tools/ui_performance_sweep.py --app "$app" "${args[@]}" \
      --out "$out/ui-sweep-$app.json"
  fi
done
sophy_interaction_probe tools/ui_performance.py --app after --axis raw --burn 740 \
  --desktop "$NEW_DESKTOP" --cli "$NEW_CLI" --count 400 --pages 0 \
  --out "$out/ui-after-raw-740-400-0.json"
sophy_interaction_probe tools/ui_performance_press.py \
  --desktop "$NEW_DESKTOP" --cli "$NEW_CLI" --out "$out/ui-pressed.json"
bash tools/guard.sh 480 /usr/bin/python3 tools/ui_performance_numbers.py \
  --before "$OLD_CLI" --after "$NEW_CLI" --out "$out/ui-values.json"
/usr/bin/python3 tools/ui_performance_report.py --bundle "$out"
sophy_interaction_probe tools/ui_performance_css.py \
  --desktop "$OLD_DESKTOP" --cli "$OLD_CLI" --out "$out/ui-styles.json"
```

密集单链图的独立诊断可用 `tools/ui_performance_css.py --shading` 重放。使用仍有渐变填充的 `d7345d06cb36` 桌面构建及对应 CLI `14a40e01bc9b`。该模式会检查填充图元存在且折线长度未改变。

逐次耗时、采样间隔、内存、调用和散列保存在 `reports/inspection` 的匿名 JSON 中。可在不读取原日志的情况下用 `tools/ui_performance_report.py --bundle reports/inspection/final` 重新计算汇总，或用 `--sweeps` 复核两次逐列遍历，用 `--endurance` 复核 400 次切换。工具验证输入、样本数量、顺序、二进制散列及逐次事件和摘要之间的一致性。计时是否达到目标由实测值判断，报告生成成功只表示记录内部一致。采样数据、原始像素、工具运行日志均不进入版本库。
