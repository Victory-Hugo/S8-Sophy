# Sophy 0.0.1 桌面端指南

在 Linux 项目根目录运行 `./bin/sophy-desktop`，在 Windows 运行 `bin\sophy-desktop.exe`。界面默认使用英语。桌面端和 CLI、TUI 调用同一套 Rust 计算库。下文沿用窗口中的英文标签，便于查找。

Windows 便携预览包请完整解压到新目录，双击 **Sophy-GUI.exe**。此文件和完整包中的 `sophy-desktop.exe` 是同一桌面程序，均需保留同目录的 `WebView2Loader.dll`。如果桌面快捷方式仍显示旧的带圆点树形图标，请检查它指向的文件。新版图标为墨色底上的斜向冰蓝树枝。程序显示窗口后会通知资源管理器刷新当前文件。

## 首页与工具栏

点击左上角的 **Sophy** 返回首页。左侧每个图标对应一个工具。悬停或用键盘聚焦图标可查看名称和用途，点击侧栏顶部的展开按钮可常显名称。窄窗口中选择工具后，展开的侧栏会自动收起。**Settings** 固定在底部。

| 侧栏工具 | 适用任务 |
| --- | --- |
| LogCombiner | 合并日志或后验树，逐文件设置 Burn-in、重采样与状态编号 |
| Tracer | 查看参数摘要、后验分布、联合分布、相关性、逐链轨迹与收敛诊断 |
| TreeAnnotator | 配置目标树、节点高度和注释，查看分支支持度和拓扑诊断 |
| LogAnalyzer | 批量汇总参数，导出完整报告、BEAST X 短报告或 BEAST 2 单行报告 |
| Live Monitor | 查看运行进度、ESS 和 R-hat 趋势及监测任务 |
| Demography | 选择人口史模型，映射参数并比较不同的历史 |
| Settings | 修改项目名与主题，配置 SSH、线程数、内存和临时空间上限。点击 **Apply limits** 生效，内存和临时空间单位为 MiB |

顶部的 **Workspace** 或项目名打开项目菜单，可新建、打开或保存项目，也可添加文件或输入路径。**Open** 用于打开项目文件。右上角 **Toggle properties** 可显示或收起当前工具的属性。通过项目菜单 **Analysis options** 或属性面板 **All options**，可按 CLI 选项名或说明搜索。**Active** 仅显示已设置项，应用前可逐项清除或重置全部高级选项。

## 导入与最近项目

- 在首页点击 **Choose files** 选择一份或多份日志、后验树，或直接将文件拖入窗口。**Enter paths** 每行接受一个路径，建议填写绝对路径。连接 SSH 后请填写服务器路径。**View live monitor** 打开监测任务列表。
- 在 **Review files** 核对引擎识别的格式、链顺序、参数数目、状态区间与警告。标有 **records inspected** 的数量只覆盖已检查的部分。展开 **Column differences** 可查看重启分段和缺失或新增的参数，展开 **shared parameters** 查看共享列与差异列。大批输入需逐页检查，若列集信息不可用，可拆成较小批次核对。
- 可将每项改为 **Log**、**Trees** 或 **Exclude**，并使用上下箭头调整次序。每个文件作为独立输入，同一日志中的重启片段仍在原链内。确认后点击 **Import files**。**Cancel** 关闭检查窗口并保留现有输入。
- **Recent projects** 列出本机已打开或保存的项目。可以按项目名筛选。项目文件迁移后用 **Locate project** 重新定位。移除一条最近记录会保留磁盘上的项目和数据文件。

## 用 Tracer 查看一份 Delphy 日志

从首页导入日志后打开 **Tracer**。刚开始分析时，左侧上方是 **Trace Files**，下方是 **Traces**，右侧默认显示 **Estimates**。窗口较窄时用标题行的参数按钮或 `Ctrl+F` 打开文件和参数面板。

### 选择链与 Burn-in

1. **Trace Files** 列出文件名、**States** 与 **Burn-in**。States 表示文件最后的 MCMC 状态编号，悬停可查看样本数。尚未读取的文件可能显示破折号。单击文件名查看单链。按住 Shift 单击选择连续文件，按住 Ctrl 或 Command 单击增减单个文件。文件名获得焦点后，按 `Ctrl+A` 选择全部文件并分链查看。
2. 使用加号添加文件，**Reload** 重新读取已启用的链。选中具体文件后才能用减号移出工作区，磁盘原件保留。项目中的链编号和颜色不随过滤和调序改变。自第七条链起，绘图还使用不同的线型。
3. 点击文件表底部的 **Combined** 合并查看所有链。也可用标题行的链选择器切换到单链、**All chains separately** 或 **Combined**。选择部分链后，使用 **Combine selected chains** 汇总这部分链。合并查看不会写出新的日志。
4. 新项目默认每条链分别舍弃 10% 的记录。点击文件行内的 Burn-in 数值，选择 **Percent**、**Samples** 或 **State**，输入比例、样本数或状态阈值，按 `Enter` 应用，按 `Esc` 取消。**Inherit global** 恢复跟随全局设置。
5. 标题行的 Burn-in 百分比预设会替换所有已启用链的单独设置，未启用链保留原覆盖值。选 **Custom or per chain…** 或点击 **Toggle properties** 可进一步设置 Burn-in 和 **Thinning**。**Engine default** 使用引擎对应口径的默认值。修改后图表、ESS 和 HPD 自动刷新。

**Input** 指定日志来源，**Method** 选择统计口径。相同的 Delphy 输出也可按 Tracer 或 BEAST 兼容口径读取。相对于最新样本的树高与根的日历年份有不同含义，请核对标题中的单位。具体选择顺序、状态阈值和缺失值语义见[轨迹与人口史](trace.md)。

### 搜索、筛选与选择参数

**Traces** 列出首个启用日志的参数。**Statistic** 为名称，随后是 **Mean**、**ESS** 和 **Type**。R、I、C、T、B 分别表示实数、整数、分类、时间和布尔类型。检测到 Delphy 时底部标注来源。读取表头与计算估计值分别进行，两个任务均可取消和重试。已有参数名时即可选择。

- 按 `Ctrl+F` 搜索参数，按 `Enter` 选择首个匹配项。点击表头依次升序、降序、恢复文件顺序。拖动列边界调整列宽。长名称优先保留末尾数字或方括号编号，悬停查看完整名称。
- 点击 **Filter by ESS**，选 **ESS below…** 并设置阈值，或筛选可用、不可用的 ESS。阈值仅控制列表显示。估计值读完后再按 ESS 筛选。
- 单击选择一个参数。按住鼠标左键上下拖动可连续选择，反向拖动可缩回区间，拖至列表边缘会自动滚动。拖动时高亮随指针变化，松开后更新分析，按 `Esc` 取消本次拖选。
- Shift 加单击或方向键扩展连续区间。Ctrl 加单击增减非连续项，macOS 使用 Command。参数表获得焦点后，`Ctrl+A` 全选当前筛选结果。排序后区间选择遵循屏幕顺序。

### 四个分析标签

四个标签共用已选参数。参数较多时，**Parameter group** 与两侧箭头用于翻看不同组。Estimates 比较全部已选参数，Marginal Density 和 Trace 每组至多 8 个，Joint-Marginal 每组至多 16 个。联合分析的末组必要时会与上一组重叠，便于查看至少三个参数的相关矩阵。换组不改变每个参数计算时使用的样本数。

**Estimates**

- 单参数时，**Posterior density** 展示后验分布，**Posterior summary** 列出 Mean、Median、SD、MCSE、95% HPD、ESS 和 R-hat。常数列、分类参数或有效记录不足时查看不可用原因。单链无法计算跨链 R-hat。标为 **ESS · sum** 的值是逐链经典 ESS 之和。
- 聚焦统计项可查看完整值和口径。点击 **Methods and diagnostics** 查看秩归一化与折叠 R-hat、Bulk ESS、Tail ESS、MCSE、逐链实际使用的状态区间、丢弃量及警告。链长不等时，可在属性栏选择 **Use equal chain prefixes**，并核查截取结果。
- **Detail** 原位展开各链保留数、均值、中位数、SD、MCSE、95% HPD 与 ESS。点击 **Sampling** 查看来源、烧入、抽稀、有效数和缺失数、首末保留状态、断点与警告。表格可单独横向滚动，点击详情中的 **Estimates** 返回逐链统计。
- 多选参数或单参数分链比较时，**Compare estimates** 表中可切换 **Mean & 95% HPD** 和 **Effective sample size**。使用 **Detail** 查看各链明细。

**Marginal Density**

使用 **Display** 切换 KDE、Histogram、Violin 和 Box plot。直方图可选 **Bins**。图表支持时可切换 **Relative** 和 **Legend**，点击图例项可隐藏或显示对应曲线。箱线图中的线表示中位数，点表示均值。

同时比较数量级差异很大的参数时，在密度曲线视图勾选 **Separate scales**。每个参数单独成图，同一参数的各链共用一组坐标轴。在曲线上滚动滚轮可以上下浏览，按住 Ctrl 滚动或拖动底部滑块可以同步缩放。用 Tab 聚焦绘图区后，Home 和 End 分别跳到最上方和最下方。**Reset zoom** 恢复完整范围。

**Joint-Marginal**

选择两个参数检查联合分布。根据参数类型，界面会显示散点、联合频数气泡或条件分布。选择更多参数查看相关矩阵。矩阵中的 NA 表示对应相关性无定义。多链时可用 **Correlation chain** 或 **Frequency chain** 查看不同的链。

**Trace**

- **Chain traces** 默认逐链分行，使用共同的 MCMC 状态轴和参数值轴。**Chain layout** 在 **Rows** 和 **Overlay** 之间切换。**Show Burn-in** 控制烧入标记。短链结束后留空，缺失区间和重启位置会断开。
- 在轨迹上横向拖动，或在 **State range** 中输入起止整数状态并点 **Zoom**。双击图表或点 **Reset zoom** 恢复范围。范围变化由 Rust 重新查询绘图点，摘要统计仍覆盖保留样本。极大状态编号可显示相对起点的偏移量。
- 移动指针，或聚焦轨迹后用左右键查看绘图点的完整状态和值。单参数时可在轨迹行或 **Detail** 中悬停，密度图会突出对应曲线。链数多时可在轨迹区域滚动。
- 分行轨迹与 **Detail** 表可分别滚动。拖动右侧滚动条可查看后面的链。用 Tab 聚焦滚动区域后，Home 和 End 可直达首行和末行。图内横向拖动仍用于选择状态区间。

### Advanced 下的分析

- **Distributions** 提供核密度、直方图、频率、小提琴图、箱线图、联合分布、散点图、气泡图、分组比较和相关矩阵等面板。先选足够的列，再按需要设置 **Types**。复杂面板优先打开 Rust 矢量图。
- **Diagnostics** 中选择 **Autocorrelation**，在 **Detail table** 查看各滞后的配对数和自相关。选择 **Convergence** 后输入正整数诊断间隔，单位是原始状态，点击 **Plot convergence**。右栏 **Diagnostic step** 可修改间隔。选择 **Metric** 切换 ESS、R̂ 或 MCSE 等指标。填写运行时间时要同时提供时间来源。
- 点击侧栏的 **Tracer** 返回四个分析标签。

## 外观与布局

启动时，窗口在首屏准备好后显示，Sophy 标志轻微放大并淡出。下方光带只表示正在加载。若前端启动异常，约 5 秒后可点击 **Reload Sophy** 重试。

顶部 **Appearance** 默认选择 **System**，运行时跟随操作系统外观。**Light** 和 **Dark** 固定主题。打开 **View settings**，关闭 **Translucent panels** 可使用实色背景，打开 **Reduce motion** 可关闭过渡动画。

鼠标按住工具或标签会立即出现按压状态。快速点击后仍会显示一次短暂的缩放和高亮，Tracer 当前页下方会展开指示线。用键盘激活按钮也有相同反馈。参数列表只改变选区高亮，拖动时保持行位置不变。

如果 Windows 版点击后直接跳到最终状态，请确认 **View settings → Reduce motion** 未勾选，并检查 Windows 11 的[设置 → 辅助功能 → 视觉效果 → 动画效果](https://support.microsoft.com/zh-cn/accessibility/windows/make-it-easier-to-focus-on-tasks)。任一处要求减少动态效果时，Sophy 都会保留静态选中标记。更新后需要退出旧窗口，重新运行解压目录中的 `sophy-desktop.exe`。Linux 使用不支持网页自定义下拉层的 WebKitGTK 时，选项列表由系统绘制，按钮仍有反馈。

在 Tracer 中可拖动 Trace Files 下边缘、参数列表右边缘和参数表的列边界。在单参数 Trace 页还可调整轨迹与侧列的宽度、密度图高度。双击分隔条可恢复该处尺寸，**View settings → Reset layout** 恢复默认布局。主题、透明度、动态效果及分隔条尺寸保存在本机。图表带放大按钮时可单独查看该图，按 `Esc` 返回。

## 图表、分页和导出

- 鼠标停在单元格上可查看完整值。破折号表示该字段不可用。带有详细记录的结果表支持点击行查看引擎返回的字段。普通结果表的可排序表头只对当前页排序。**Inspect original result** 可切换当前页的原始结果。
- Tracer 的 Traces 列表可连续滚动和筛选。其他工具中的 **Parameters** 每页最多显示 100 个名称，搜索由引擎在完整表头中执行。复选框保留跨页选择。分析工具栏的翻页按钮读取下一页结果。表格底部若另有翻页按钮，则用于浏览本页内的多行记录。页数大于两页时，可在页码框中输入页号并按 `Enter` 跳转。
- 交互图使用有上限的预览点。逐链轨迹按状态区间和绘制宽度保留首尾点和极值。缩放、显示器像素密度或可见行数的变化不会减少摘要统计使用的样本数。支持缩放的交互图可使用滚轮或底部范围条。
- 在 **Tracer** 打开 **View settings → Publication figure** 查看 Rust 生成的 SVG，再选 **Back to Tracer** 返回。其他支持矢量预览的页面用 **Publication preview** 与 **Interactive result** 切换。矢量预览有大小限制，超限时可直接导出完整文件。
- 打开 **Export** 后，主输出和附加文件默认放在第一份已启用输入的同一文件夹。比如从 `D:\runs\chain.log` 导入，在 Marginal Density 勾选 **PDF** 后，建议路径为 `D:\runs\chain.trace-marginal.pdf`。SSH 连接使用服务器目录。递归搜索、特殊扩展名或多目录输入时，请先核对建议路径。
- **只写勾选的文件。** 直接勾选 **SVG** 或 **PDF** 即可导出图形，无需同时写主输出。要保留坐标可再勾选 **Panel data**。可手动修改文件名或点击文件夹按钮，编辑路径会自动勾选该行。清除路径或取消勾选可排除此项。
- 导出前在 **CLI request** 中核对 `columns` 和输入顺序。Tracer 的分组图查询当前参数组，出版图请求包含全部已选参数。结果表分页只影响屏幕显示，导出由引擎处理当前任务。
- 逐链 JSON 包含预览曲线和精确统计。**Estimates** 的单参数快照侧重摘要和密度，只保留少量轨迹点。需要当前轨迹预览时从 **Trace** 导出。调整窗口大小不会替换打开对话框时的快照。需要全部轨迹点时，使用 **Raw trace** 或 **Selected trace** 分别保存原始或筛选后的记录。
- 点击 **Write files** 后等待 **Export complete**。每个输出都要选择新路径。已有文件受保护，若收到路径冲突提示，请修正后重试。需要图形或其他格式时请保持输入文件不变，遇到输入变化提示后重新读取并核对结果再导出。

### 图形外观

- PDF 与 SVG 由 Rust 直接绘制，可缩放和选择文字。导出使用白色纸面、左下两条细轴、朝外短刻度和 [tidyplots 色板](trace.md#配色和字体)。切换应用深浅主题不改变导出背景。
- 每个绘图区的 X 轴与 Y 轴等长。长标题、参数标签、单位和图例使用正方形外的空间，因此整张纸可以是长方形。两轴各自保留数据范围，横纵坐标的数值间隔可以不同。
- **Marginal Density → Histogram** 和 **KDE** 可勾选 **Separate scales**。勾选后导出时按参数上下分图，各用独立坐标轴。取消勾选后导出叠加图。多组分布相隔很远时，建议勾选。打开 **Export** 时记录当前图例选择和数值坐标范围，隐藏某条曲线不会给其余曲线重新配色。缩放只影响可见图形，样本数和统计结果保持不变。
- **Trace** 沿用 **Rows** 或叠加布局以及当前状态范围。行模式按参数、链号排列。交互视图导出当前参数页，若需整个选择，可先查看 **Publication figure**，确认排版后再导出。每个数据区保持正方形，导出的白底图省略菜单、缩放滑条和鼠标提示。
- 单参数 **Estimates** 出图为后验分布，**Trace** 出图为轨迹。**Show Burn-in** 同时控制屏幕和输出图中的烧入段。取消勾选只隐藏绘图标记，样本筛选仍取决于各文件的 Burn-in。
- 数据线、填色、描边和透明度共用一份样式。按链比较时，链 1 使用蓝色，链 2 使用朱红色。只显示链 2 时仍是朱红色。第 7 条链开始循环色板，并由线型辅助区分。参数分组图会沿用完整选择的配色。透明区域叠在深色界面和白纸上看起来有差别，可在 **Publication figure** 查看白纸上实际合成的效果。
- 横轴优先横排。分类标签需要更多空间时，整排旋转到垂直方向，保留数字后缀。**Combined** 边际图只绘制合并后的图层。每条链的统计量仍可在 **Detail** 中查看。
- 选项菜单使用当前主题。打开下拉菜单时按一次 Esc 收起菜单，之后可再次按 Esc 关闭所在对话框。**Reduce motion** 和系统的减少动画设置都可以关闭工具、菜单和标签页的过渡。

## 合并、树注释和统计报告

**LogCombiner**、**TreeAnnotator** 和 **LogAnalyzer** 均可直接添加文件、逐文件设定 Burn-in、选择输出路径。**Advanced** 打开更多选项。**Run** 打开输出复核窗口，点 **Write files** 才正式写入。窄窗口中，结果位于表单下方。原版菜单对照、兼容性差异和逐步说明见[工具导航与操作对照](tool-navigation.md)。

### LogCombiner

在 **File type** 中选日志或树，按顺序加入文件。复选框控制是否合并该文件，点击文件名可高亮行，多选后 **Fill down** 从首个高亮行复制 Burn-in。**Resample strategy** 可按状态间隔或样本条数重采样。**Renumber output states** 控制输出状态编号。先检查 **Selection preview** 和 **Mappings**，核对逐链保留数、首末状态和列顺序。

在 **LogCombiner → Advanced** 开启 **Discover** 时，输入目录下应有命名为 `chain.log` 或 `chain.trees` 的文件。请排除单独加入的文件。使用 **Particle dir** 和 **Particles** 时，只输入各粒子子目录共有的文件名。要只保存选择报告，可勾选 **Export the selection report instead of merged samples**。更多合并规则见[输入和合并](io.md)。

### TreeAnnotator

在 **Tree annotation** 中设置 Burn-in、**Posterior probability limit**、**Target tree type** 和 **Node heights**。选择 **User target tree** 后填写独立的 **Target tree file**，后验树放在下方输入表。可直接勾选 **Low memory**。在 **Advanced** 设置 **Height HPD intervals**、节点高度密度和其他增强选项。

**Advanced** 中的 **Fixed topology** 适用于预期拓扑固定的后验。若有保留树与目标拓扑不一致，引擎会报告错误。请检查输入或关闭该选项。**External** 和 **Low memory** 的适用范围、拓扑选择及注释方式见[树分析指南](tree-guide.md)。完整精确的树距离配对可能耗时较久，运行时可查看进度或取消。

- 选择 **Plot support** 可在当前结果页对照分支的条件平均高度和后验支持度。横轴仅显示引擎给出条件均高的分支。用 **Target only** 限定目标树。
- 在树注释表或拓扑诊断的 **Clade frequencies** 表中，点击行首图钉保留节点摘要，翻页后可继续选择。**Compare pinned** 并排列出所选节点，点击摘要行会重新读取原页并打开完整记录。图钉只用于当前结果，重新计算或离开页面前应另行导出需要保存的结果。
- 在 **Topology diagnostics** 中选择 **Distance table**，查看逐树的原始状态、对称 RF 和 X 单侧 RF。切换 **RF autocorrelation** 可查看每个滞后的有效配对数、平方距离和及 Fréchet 相关。遇到零方差等情形，请查看 **Status** 列。
- 大型拓扑报告中 **Partial arrays** 展示每项数组的当前偏移和总长度。同页各链的数组长度可能不同，较短数组在后续页为空。滞后序号沿用完整报告的零起点，跨页后不会重新编号。

### LogAnalyzer

默认汇总所有参数。点击参数名可切换到该列，重新勾选 **All parameters** 恢复全表。点击结果行查看完整字段，包括分类频数、可信集、缺失原因和源列名。纯摘要大表可在 **Advanced** 设置 **Column batch** 降低单遍读入列数。

**Report** 选择完整报告、短报告或每个文件一行。短报告可附加标准误、95% HPD 和 ESS。完整报告可用 **Combined** 附加拼接链估计，或用 **Independent** 分开分析列集不同的文件。Combined 输出使用长表 TSV 或 JSON。

## 人口史

### 从 Tracer 打开 Analysis

导入日志后，在 **Tracer** 顶栏点击项目名和兼容模式右侧的 **Analysis**。没有启用日志时，菜单项会显示为灰色。默认使用 Sophy 的计算口径。要沿用原版的口径，请先在右上角 **Toggle properties → Method** 中选择 **Tracer 1.7.2**。新分析使用发起时的日志顺序、启用状态、逐链 Burn-in、抽稀和后验筛选条件。

| Analysis 菜单项 | 操作 |
|---|---|
| Demographic Reconstruction | 从 16 种参数模型中选取模型，绑定种群大小等参数，点击 **Reconstruct** |
| Bayesian Skyline Reconstruction | 指定树文件、种群大小和分组大小列 |
| GMRF Skyride Reconstruction | 指定树文件，选择对数种群大小列 |
| SkyGrid Reconstruction | 选择对数种群大小序列和网格高度 |
| Lineages Through Time | 指定树文件，设置时间轴，重建谱系数量 |
| Create Temporal Analysis | 填写标题、网格数、起止时间，点击 **Create analysis** |
| Add Demographic Reconstruction | 在当前时间轴添加一条参数模型曲线 |
| Add Bayesian Skyline Reconstruction | 在同一时间轴添加一条 Skyline 曲线 |
| Add Time Density | 选择一个时间参数，叠加其后验密度 |
| Find Conditional Posterior Distributions | 选择列，填写数值范围或勾选分类值，点击 **Apply Filter Changes** |

重建和时间分析都支持手动输入列名，也可以点选日志列。对于带数字后缀的序列，请核对列名前缀。每个使用树的分析都需要按启用的日志顺序指定一一配对的后验树文件。

**SkyGrid Reconstruction** 适用于使用 SkyGrid 模型的日志。打开后，常见列名会显示为 `skygrid.logPopSize`、`skygrid.cutOff` 和 `rootHeight`。带 **Auto** 的值来自第一份启用日志的表头，计算时按链独立匹配。手动改写列名或从右侧选列，会为所有链指定该绑定。表头未识别出对应列时，请核对日志和模型，再指定列名。

从 **Tracer → Analysis → SkyGrid Reconstruction** 新建时，**Reconstruction method** 默认为 **Tracer 1.7.2**。按日志内的 SkyGrid 节点重建，在对数尺度上求后验摘要和 95% HPD，再取指数回到种群大小。根高的 **Upper 95% HPD** 限定时间上界。**Age of youngest tip** 默认为 0.0，时间从现在向过去显示。可用 **Use manual range for bins** 指定显示范围。

结果图默认展示 **Median**、**Log₁₀** 和 **Solid interval**。切换 **Show** 可以改用均值，切换 **Y axis** 可以改用线性轴。取消 **Solid interval** 可单独查看上下界。存在非正值时使用线性轴，避免在对数轴上丢失数据。图例、当前时间范围、中心线、区间和根高标记一同输出到 PDF 和 SVG。

要重现旧项目的等距分箱结果，可在弹窗中选择 **Sophy**，默认 100 箱。该模式按每个样本的截点重建，在种群大小尺度上汇总，区间为 2.5% 与 97.5% 分位数。重新编辑已保存的 SkyGrid 分析会保留原方法。方法和纵轴刻度是两项独立设置。

**时间分析** 同时保留一个共享时间轴。创建前，三个 **Add** 项为灰色。可以重复添加同一模型并使用不同的列。在 **Manage curves** 编辑、移动或删除单条曲线。所有曲线共享输入、时间轴和样本筛选，所有 Skyline 曲线共享配对树。用 **Time axis** 修改范围。切回 Tracer 后，通过 **Analysis → Open · 标题** 返回。要更换日志组，请先保存当前时间分析，再用 **Close Temporal Analysis** 关闭并新建。保存项目时请停留在时间分析页，以便下次直接恢复该页和列绑定。

**条件后验** 对同一个分类条件中勾选的值取并集，对不同条件取交集。数值上下界包含端点。若要预览某个分类变量的取值，先在 Tracer 中选中它。应用后，**Analysis** 旁的圆点表示筛选生效。重新打开最后一项，点击 **Remove All Filters** 可恢复原有的 Burn-in 后样本。筛选不会改写日志文件。

### 从 Demography 选择多个模型

在 **Demography** 打开 **Choose models**。左侧按勾选次序排列模型。中间点击某个角色输入框，右侧点击日志列名完成映射。也可手工填写列名、`exp(C)`、`log(C)`、`neg(C)` 或 `const:200`。可选映射留空时由引擎匹配。勾选 **Temporal overlay on a shared time grid** 可将多个模型置于相同时间网格。选择 **time-density** 时指定观测列。在 **History table** 查看模型记录或逐时间格均值、中位数、上下界和有效数。

**skyline**、**skyride** 和 **lineages** 要为每条日志链提供一个相应的树文件。请按已启用日志顺序输入树路径。默认 **strict** 检查状态身份，显式选择 **intersect** 时应检查配对审计。改动日志顺序或启用状态后，重新核对配对树列表。

## 实时监控

在 **Live Monitor** 中点击 **Pause updates**，界面会暂停接收新快照，外部采样器仍可继续写入。点击 **Resume updates** 跟进最新结果。当前项目的 **Details** 打开逐链状态与诊断历史选项。监测日志时，点击 **View traces** 返回轨迹分析。

用 **Add task** 最多可额外固定两个监测任务。选择当前文件和首个已选参数，或用 **Other files** 指定其他文件，点击 **Start monitoring**。要持续跟踪新增记录，请使用未压缩文件。

打开监控任务的导出窗口后，窗口会锁定当时展示的代次和每条链的读取截止位置。即使文件继续增长，导出的 JSON 仍对应已显示的快照。额外固定的任务使用 **Export snapshot**，导出后只重启该任务的监测。导出过程中可查看进度或点 **Cancel export** 取消。等待取消确认后再试。

监控适用于持续追加的文件。没有变化时只检查文件身份、长度、修改时间和可读性。长度不变但修改时间改变时，引擎复核已读字节。正常增长时，引擎只探测此前内容的开头和末尾，再继续读新增字节。若其他程序同时改写文件中部并追加数据，实时视图可能暂时沿用旧值。按截止点重放会核对整个已提交前缀的摘要。遇到重写、截断或替换提示时，请核实文件来源并重新载入。

## 项目与远程计算

各工具首次打开时继承当前项目的输入。之后，修改一个工具中的文件、参数和布局会保留其他工具的选择。静态分析使用已载入的结果。若外部程序改写了文件，在 **Trace Files** 中点击 **Reload** 重新读取。持续写入的日志适合用 **Live Monitor** 跟踪。

**Save project as** 保存本机 JSON，包含输入路径、启用状态、分析参数、链编号、主题、Detail 展开状态、各工具工作区设置与计算主机标识。打开项目会替换当前工作区，并依据保存路径重新读取输入。原始文件、计算输出和认证凭据不随项目保存。移动输入后要更新路径。项目和命令配置都可能含本地路径和研究信息，请妥善保管。

通过 **Settings → Compute location** 使用系统 OpenSSH 配置。连接后用 **Enter paths** 输入服务器路径，计算和导出保留在服务器。先连接到项目原有的同一 SSH 目标，再打开远程项目。**Disconnect** 返回本机工作区。详见 [SSH 操作与故障排查](ssh.md)。

底部状态栏显示阶段、进度、执行时间和结果大小。**Cancel** 取消当前任务。更改影响计算的参数会发起新任务，旧任务的迟到结果会被丢弃。修正输入后可点击 **Retry** 或按 `Ctrl+R` 重试。

## 快捷键

可从 **View settings → Keyboard shortcuts** 或底部问号打开 **Workspace guide**。macOS 可将下表中的 `Ctrl` 换为 `Command`。

| 按键 | 功能 |
| --- | --- |
| `Ctrl+I` | 添加文件，远程模式下填写服务器路径 |
| `Ctrl+F` | 展开并聚焦参数搜索 |
| `↑`、`↓` | 在 Tracer 参数表中移动选择。用 `Page Up`、`Page Down` 跨过一屏，`Home`、`End` 跳到首末行 |
| `Shift` 加单击、`Shift+↑`、`Shift+↓` | 扩展连续选择 |
| `Ctrl` 加单击 | 增减非连续项 |
| `Ctrl+A` | Tracer 参数表获得焦点时全选当前筛选结果 |
| `Enter` | 在 Tracer 搜索框选择首个匹配项，在 Burn-in 编辑框应用当前值 |
| `Shift+Enter` | 在带复选框的参数列表中将当前参数加入或移出多选 |
| `←`、`→` | 聚焦 Tracer 标签时切换视图，聚焦轨迹或密度图后逐点检查。用 `Home`、`End` 跳到首末标签或绘图点 |
| 方向键、`Shift` 加方向键 | 聚焦分隔条后移动 8 或 32 像素，`Home`、`End` 移到尺寸上下限，`Enter` 复位 |
| `Esc` | 取消拖选或分隔条拖动、退出放大图、清空参数搜索或关闭当前对话框 |
| `Ctrl+R` | 重新加载输入并刷新 |
| `Ctrl+,` | 打开分析选项 |
| `Ctrl+J` | 查看、复制或粘贴 CLI 任务配置 |
| `Ctrl+N` | 新建项目 |
| `Ctrl+O` | 打开项目 |
| `Ctrl+S` | 将项目另存为新文件 |
| `?` | 打开操作指南 |

使用 **CLI request** 时，**Copy JSON** 可复制当前任务配置。粘贴由 `--save-config` 保存的 JSON 后点击 **Preview request**，可只读检查返回页。预览会移除输出路径并禁用持续监控。关闭对话框会回到当前工作区。若要重现官方验收数据中的兼容口径，可参考[轨迹与人口史示例](trace.md)。

## 复验桌面端的 Tracer 工作区

在项目根目录准备与前端同版本、支持 `worker --stdio` 的 CLI，放入 `bin/`。使用 Node.js 22、npm 和可供 Playwright 启动的 Chromium。首次安装依赖时，在 `apps/desktop` 运行 `npm ci`。以下 Linux 命令假设 Chromium 已在命令搜索路径中。

```sh
cd apps/desktop
npm run check
npm test -- --maxWorkers=1
npm run build
SOPHY=../../bin/sophy CHROMIUM="$(command -v chromium)" node tests/trace-browser.mjs
```

Windows 下可在 PowerShell 中设置 `$env:SOPHY` 指向 `sophy.exe`，`$env:CHROMIUM` 指向可用的 Chromium 可执行文件，再运行 `node tests/trace-browser.mjs`。

[坐标测试](../apps/desktop/tests/trace-axis.test.ts)检查大整数状态、非均匀间隔、极小数、相近刻度和链色。[选择测试](../apps/desktop/tests/tracer-selection.test.ts)覆盖参数行选择与筛选。独立的[浏览器回归脚本](../apps/desktop/tests/trace-browser.mjs)打开构建后的桌面前端，从首页输入路径、检查文件并确认导入。脚本把浏览器消息转交 Rust worker，使用固定夹具和临时生成的合成日志。宿主机的最近项目列表设为空。可按下表核对结果。

| 项目 | 核对内容 |
| --- | --- |
| 数据与精度 | 用 `stats4.log` 比较 BEAST X 和 BEAST 2 两种口径下的 CLI、Rust 返回值和界面未舍入字段。检查逐链烧入、超出 2⁵³ 的状态、保留尖峰、缺口、重启、常数与分类参数。 |
| 操作与竞态 | 取消并重试表头查询，检查筛选、反向拖选、跨屏选择和标签切换后的选中参数。延迟旧请求，验证 A → B → A 的最新快照和导出按钮状态。检查窗口内帮助、连续切换 Detail、键盘导航和放大后焦点。 |
| 布局与显示 | 测试 640 至 1920 像素宽度、1 至 32 条链、长文件名与参数名。检查文件面板、参数表列宽和图表分隔条、重启后的偏好、跟随系统、实色面板和减少动态效果。按 100%、125%、150%、200% 检查像素密度，比较 Rust 摘要是否一致。 |

每次运行生成独立的 `apps/desktop/.local/trace-*` 目录。打开 `report.json` 查看步骤、窗口尺寸、绘图宽度、通信量和截图摘要。浏览器检查覆盖前端和计算链路。系统文件对话框、原生 WebView、最近项目记录和 SSH 连接仍需在对应平台单独验收。
