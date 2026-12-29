# Sophy 0.0.1 桌面端指南

在 Linux 项目根目录运行 `./bin/sophy-desktop`，在 Windows 运行 `bin\sophy-desktop.exe`。界面默认使用英语。桌面端和 CLI、TUI 调用同一套 Rust 计算库。下文沿用窗口中的英文标签，便于查找。

## 从一份 Delphy 日志开始

1. 在 **Dashboard** 点击 **Browse files**，也可把日志拖入窗口。用 **Enter paths** 时每行填写一个文件路径。建议使用绝对路径。
2. **Traces** 会显示第一个已启用日志的参数列表，并为首个参数绘制轨迹。识别为 Delphy 时列表下方会显示 **Delphy log**。点击参数名切换曲线，勾选复选框叠加其他参数。按 `Ctrl+F` 筛选名称。
3. 在右栏 **Burn-in** 选择 **Percent**、**Samples** 或 **State**。新项目默认显式舍弃 10% 的记录。若要采用当前兼容模式自己的默认值，选 **Engine default**。改变烧入或 **Thinning** 后结果自动刷新。查看表格的 **Count**、**ESS** 和 **95% HPD**，向右滚动核对 **From state**、**To state**、**Retained** 和 **Missing**。
4. 点击 **Add files** 加入第二条链。编号按已启用的输入顺序排列。文件旁的调节按钮可单独覆盖该链烧入，或用 **Move earlier** 和 **Move later** 调整顺序。选择 **Inherit global** 恢复全局烧入。取消勾选会暂时排除文件，垃圾桶按钮只移除项目中的文件引用。
5. 在诊断栏点击 **Details** 查看多链 R̂、Bulk ESS、Tail ESS 和 MCSE。若去除烧入后的链长不等，可显式打开 **Use equal chain prefixes** 后检查截取区间和舍弃数量。保留逐链结果时，请同时查看不可用原因与警告。

**Input** 指定日志来源，**Method** 选择统计口径。对同一份 Delphy 输出也可切换到 Tracer 或 BEAST 兼容模式。具体选择顺序、状态阈值和缺失值语义见[轨迹与人口史](trace.md)。

## 十个工作区

| 页面 | 操作 |
| --- | --- |
| Dashboard | 新建项目、打开项目、添加文件、连接服务器，或从分析入口跳转。文件列表展示已启用和已排除的输入。 |
| Traces | 点击图例隐藏或显示曲线，滚轮或底部范围条缩放，**Reset chart zoom** 复位。选择多个参数时可用 **Separate axes** 分开量纲不同的曲线。**Display burnin** 控制图中是否展示舍弃的前缀。 |
| Estimates | 默认汇总所有参数。点击参数名可切换到该列，重新勾选 **All parameters** 恢复全表。点击行查看完整字段，包括分类频数、可信集、缺失原因和源列名。大表纯摘要可用 **Column batch** 降低单遍读入列数。 |
| Distributions | 顶部选择核密度、直方图、频率、小提琴图、箱线图、联合分布、散点图、气泡图、分组比较或相关矩阵等面板。先选足够的列，再按需要设置 **Types**。复杂面板优先打开 Rust 矢量图。 |
| Diagnostics | 选择 **Autocorrelation**，在 **Detail table** 查看各滞后的配对数和自相关。选择 **Convergence** 后输入正整数诊断间隔，单位是原始状态，点击 **Plot convergence**。右栏 **Diagnostic step** 可修改间隔。选择 **Metric** 切换 ESS、R̂ 或 MCSE 等指标。填写运行时间时要同时提供时间来源。 |
| Demography | 在 **Choose models** 中选择模型和参数映射。可叠加多个历史，在 **History table** 查看模型记录或逐时间格均值、中位数、上下界和有效数。 |
| Trees | **Tree annotation** 选择目标拓扑、节点高度和注释策略。可在本页搜索分支，勾选 **Target only**，点击行检查属性和区间。**Topology diagnostics** 查看 RF 距离、树 ESS、链间配对与分支频率。 |
| Combine | 选择日志或树，先检查 **Selection** 和 **Mappings**，核对每链保留数、状态和列顺序。点击 **Write merged files** 提交正式合并。 |
| Monitor | 选择 **Live monitor** 跟踪增长的文件，或选 **Single snapshot** 只取一次。可切换链状态、参数估计和诊断曲线。 |
| Settings | 修改项目名、系统跟随或明暗主题，配置 SSH 计算位置、线程数、内存和临时空间上限。点击 **Apply limits** 生效。内存与临时空间单位均为 MiB。 |

点击左上角按钮折叠导航。分析区左上角按钮折叠参数列表，右上角 **Toggle properties** 隐藏或恢复属性栏。点击右栏 **All options** 可按 CLI 选项名或说明搜索，**Active** 仅显示已设置项。应用前可逐项清除或重置全部高级选项。

## 图表、分页和导出

- 鼠标停在单元格上可查看完整值。破折号表示该字段不可用。点击行查看引擎返回的详细字段。点击表头只对当前结果页排序。**Inspect original result** 可切换当前页的原始结果。
- 参数名每页最多 100 项，搜索由引擎在完整表头中执行。在不同页勾选的参数会一起保留。分析工具栏的翻页按钮读取下一页结果。表格底部若另有翻页按钮，则用于浏览本页内的多行记录。页数大于两页时，可在页码框中输入页号并按 `Enter` 跳转。
- 交互图显示有限数量的预览点。浅色模式默认以深蓝实线和朱红虚线区分前两条链，深色模式为天蓝与橙色。可用 **Group by** 显式指定分组。曲线过多时建议分面或减少同时展示的参数。
- 在轨迹、摘要、分布、诊断或人口史页面点击 **Publication preview** 查看 Rust 生成的 SVG。可缩放后切回 **Interactive result**。矢量预览有大小限制，超限时可直接导出完整文件。
- 打开 **Export** 选择主输出及附加文件。可用 JSON、TSV 或相应的原生格式，具体以当前分析支持的选项为准。需要出版级图形时填写 **SVG** 或 **PDF**，需要面板坐标时填写 **Panel data**。**Raw trace** 和 **Selected trace** 分别保存原始与筛选后的轨迹。只写附加文件时主输出可留空。
- 点击 **Write files** 后等待 **Export complete**。每个输出都要选择新路径。已有文件受保护，若收到路径冲突提示，请修正后重试。导出由引擎处理完整任务，屏幕当前页和缩放范围不会裁掉其他数据。

## 人口史、树和合并

**Choose models** 左侧按勾选次序排列模型。中间点击某个角色输入框，右侧点击日志列名完成映射。也可手工填写列名、`exp(C)`、`log(C)`、`neg(C)` 或 `const:200`。可选映射留空时由引擎匹配。勾选 **Temporal overlay on a shared time grid** 可将多个模型置于相同时间网格。选择 **time-density** 时指定观测列。

**skyline**、**skyride** 和 **lineages** 要为每条日志链提供一个相应的树文件。请按已启用日志顺序输入树路径。默认 **strict** 检查状态身份，显式选择 **intersect** 时应检查配对审计。改动日志顺序或启用状态后，重新核对配对树列表。

树汇总中的 **Fixed topology** 适用于预期拓扑固定的后验。若有保留树与目标拓扑不一致，引擎会报告错误。请检查输入或关闭该选项。**External** 和 **Low memory** 的适用范围、拓扑选择及注释方式见[树分析指南](tree-guide.md)。完整精确的树距离配对可能耗时较久，运行时可查看进度或取消。

- 选择 **Plot support** 可在当前结果页对照分支的条件平均高度和后验支持度。横轴仅显示引擎给出条件均高的分支。用 **Target only** 限定目标树。
- 在树注释表或拓扑诊断的 **Clade frequencies** 表中，点击行首图钉保留节点摘要，翻页后可继续选择。**Compare pinned** 并排列出所选节点，点击摘要行会重新读取原页并打开完整记录。图钉只用于当前结果，重新计算或离开页面前应另行导出需要保存的结果。
- 在 **Topology diagnostics** 中选择 **Distance table**，查看逐树的原始状态、对称 RF 和 X 单侧 RF。切换 **RF autocorrelation** 可查看每个滞后的有效配对数、平方距离和及 Fréchet 相关。遇到零方差等情形，请查看 **Status** 列。
- 大型拓扑报告中 **Partial arrays** 展示每项数组的当前偏移和总长度。同页各链的数组长度可能不同，较短数组在后续页为空。滞后序号沿用完整报告的零起点，跨页后不会重新编号。

在 **Combine** 中开启 **Discover** 时，输入目录下应有命名为 `chain.log` 或 `chain.trees` 的文件。请排除单独加入的文件。使用 **Particle dir** 和 **Particles** 时，只输入各粒子子目录共有的文件名。要只保存选择报告，可勾选 **Export the selection report instead of merged samples**。更多合并规则见[输入和合并](io.md)。

## 实时监控、项目与远程计算

**Pause** 冻结当前视图，**Resume** 跟进最新结果。暂停不会停止外部采样器。打开实时监控的 **Export** 后，窗口锁定当前展示的代次和每条链的读取截止位置。即使文件继续增长，导出 JSON 仍对应已展示的帧。导出后关闭窗口会重新建立监控。若需要监控过程中的诊断曲线，请先设置 **Curve every**。

**Save project as** 保存本机 JSON，包含输入路径、启用状态、分析参数、主题、布局与计算主机标识。打开项目会替换当前工作区，并依据保存路径重新读取输入。原始文件、计算输出和认证凭据不随项目保存。移动输入后要更新路径。项目和命令配置都可能含本地路径和研究信息，请妥善保管。

通过 **Settings → Compute location** 使用系统 OpenSSH 配置。连接后用 **Enter paths** 输入服务器路径，计算和导出保留在服务器。先连接到项目原有的同一 SSH 目标，再打开远程项目。**Disconnect** 返回本机工作区。详见 [SSH 操作与故障排查](ssh.md)。

底部状态栏显示阶段、进度、执行时间和结果大小。**Cancel** 取消当前任务。更改影响计算的参数会发起新任务，旧任务的迟到结果会被丢弃。修正输入后可点击 **Retry** 或按 `Ctrl+R` 重试。

## 快捷键

macOS 可将下表中的 `Ctrl` 换为 `Command`。

| 按键 | 功能 |
| --- | --- |
| `Ctrl+I` | 添加文件，远程模式下填写服务器路径 |
| `Ctrl+F` | 展开并聚焦参数搜索 |
| `↑`、`↓` | 在参数列表中移动 |
| `Enter` | 选择当前参数 |
| `Shift+Enter` | 将当前参数加入或移出多选 |
| `Esc` | 清空参数搜索或关闭当前对话框 |
| `Ctrl+R` | 重新加载输入并刷新 |
| `Ctrl+,` | 打开分析选项 |
| `Ctrl+J` | 查看、复制或粘贴 CLI 任务配置 |
| `Ctrl+N` | 新建项目 |
| `Ctrl+O` | 打开项目 |
| `Ctrl+S` | 将项目另存为新文件 |
| `?` | 打开操作指南 |

使用 **CLI request** 时，**Copy JSON** 可复制当前任务配置。粘贴由 `--save-config` 保存的 JSON 后点击 **Preview request**，可只读检查返回页。预览会移除输出路径并禁用持续监控。关闭对话框会回到当前工作区。若要重现官方验收数据中的兼容口径，可参考[轨迹与人口史示例](trace.md)。
