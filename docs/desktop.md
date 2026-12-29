# Sophy 0.0.1 桌面端指南

在 Linux 项目根目录运行 `./bin/sophy-desktop`，在 Windows 运行 `bin\sophy-desktop.exe`。界面默认使用英语。桌面端和 CLI、TUI 调用同一套 Rust 计算库。下文沿用窗口中的英文标签，便于查找。

## 首页与导入

- 左侧图标栏切换工作区。把指针停在图标上可查看用途。顶部的 **Workspace** 或项目名打开项目菜单，可新建、打开或保存项目，也可添加文件或输入路径。**Open** 用于打开项目文件。
- 在 **Home** 点击 **Choose files** 选择一份或多份日志、后验树，或直接将文件拖入窗口。**Enter paths** 每行接受一个路径，建议填写绝对路径。连接 SSH 后请填写服务器路径。
- 在 **Review files** 核对引擎识别的格式、链顺序、参数数目、状态区间与警告。标有 **records inspected** 的数量只覆盖已检查的部分。展开 **Column differences** 可查看重启分段和缺失或新增的参数，展开 **shared parameters** 查看共享列与差异列。大批输入需逐页检查，若列集信息不可用，可拆成较小批次核对。
- 可将每项改为 **Log**、**Trees** 或 **Exclude**，并使用上下箭头调整次序。每个文件作为独立输入，同一日志中的重启片段仍在原链内。确认后点击 **Import files**。**Cancel** 关闭检查窗口并保留现有输入。
- **Recent projects** 列出本机已打开或保存的项目。可以按项目名筛选。项目文件迁移后用 **Locate project** 重新定位。移除一条最近记录会保留磁盘上的项目和数据文件。

## 从一份 Delphy 日志开始

1. 确认导入后进入 **Traces**。左列 **Parameters** 显示首个已启用日志中的参数，检测到 Delphy 时在底部标注来源。首个参数自动选中。按 `Ctrl+F` 搜索，按上下键移动，再按 `Enter` 选择。表头由引擎分页查找，每页最多 100 个名称。清空搜索后回到当前参数所在页。小于 1040 像素宽的窗口可从标题行的参数按钮打开同一列表。
2. 列表右侧的 ESS 由引擎按当前链、烧入与统计口径另行计算。筛选按钮可限定本页的可用值、不可用值或低于自定阈值的项目。表头与 ESS 查询可分别取消和重试，计算期间也可选择已经列出的参数。筛选阈值只控制列表显示。
3. 通过 **Add files** 加入其他链。顶部 **All chains** 可切换到单条链，**Select multiple…** 打开属性栏，可逐个启用文件。颜色与编号绑定到项目中的链，过滤和调序后保持原身份。第七条链起结合线型区分。在轨迹行或 **Detail** 中悬停，密度图会突出对应曲线。单链的跨链 R-hat 显示为长破折号。
4. 新项目默认按每条链分别舍弃 10% 的记录。标题行可快速选择统一比例，选择后会替换已启用链的单独设置。选 **Custom or per chain…** 或点击 **Toggle properties**，在 **Burn-in** 下按 **Percent**、**Samples** 或 **State** 设置舍弃比例、样本数或状态阈值。**Engine default** 使用引擎的默认值。文件旁的调节按钮可单独覆盖烧入，选 **Inherit global** 恢复继承。设置不一致时标题显示 **Per chain**。修改烧入和 **Thinning** 后图表与统计量自动刷新。
5. 中间 **Chain traces** 每行一条链，共享原始 MCMC 状态横轴和参数纵轴。阴影与分界线标出烧入部分，短链结束后留空。缺失区间和重启位置会断开。极大编号的横轴可显示相对明确起点的偏移量。移动指针，或聚焦图表后用左右键查看绘图点的完整状态和值。链数多时在轨迹区域滚动，底部状态轴保持可见。
6. **Posterior density** 显示各链密度、均值虚线和 95% HPD 标记。常数列、分类参数或有效记录不足时查看不可用原因。**Posterior summary** 汇总均值、95% HPD、逐链经典 ESS 之和与分链 R-hat。聚焦统计行可查看完整值和口径。点击右上角的 **Methods and diagnostics** 查看秩归一化与折叠 R-hat、Bulk ESS、Tail ESS、MCSE、各链实际参与的区间、丢弃量及警告。链长不等时，可在属性栏选择 **Use equal chain prefixes**，并核查截取结果。
7. 点击 **Detail** 在原图下方展开各链保留数、均值、中位数、SD、MCSE、95% HPD 与 ESS。点击 **Sampling** 查看来源、烧入、抽稀、有效和缺失数、首末保留状态、断点与警告。表格可单独横向滚动，点击 **Estimates** 返回逐链统计。再次点击 **Detail** 收起。
8. 等待新快照就绪后点击 **Export**。保存 JSON 可保留当前轨迹快照，追溯未舍入的结果和算法。需要图形或其他格式时请保持输入文件不变，遇到输入变化提示后重新读取并核对结果再导出。

**Input** 指定日志来源，**Method** 选择统计口径。相同的 Delphy 输出也可按 Tracer 或 BEAST 兼容口径读取。相对于最新样本的树高与根的日历年份有不同含义，请核对标题中的单位。具体选择顺序、状态阈值和缺失值语义见[轨迹与人口史](trace.md)。

## 外观与布局

顶部 **Appearance** 默认选择 **System**，运行时跟随操作系统外观。**Light** 和 **Dark** 固定主题。打开 **View settings**，关闭 **Translucent panels** 可使用实色背景，打开 **Reduce motion** 可关闭过渡动画。

拖动参数列右边缘、轨迹右边缘或密度图下边缘调节三处分隔条。双击恢复该处分隔，**View settings → Reset layout** 同时恢复三处默认尺寸。主题、透明度、动态效果和分隔条位置会在本机保存。窗口变窄时参数列表收起，密度和摘要移到轨迹下方。图表右上角的放大按钮可单独查看该图，按 `Esc` 返回原按钮。

## 十个工作区

下表按左侧导航栏从上到下排列。较窄的窗口会收起部分按钮文字，可悬停查看功能。

| 页面 | 操作 |
| --- | --- |
| Dashboard | **Home** 显示文件导入区和最近项目。点击 **View live monitor** 进入实时监控。 |
| Traces | **Trace analysis** 每次比较一个参数在不同链上的轨迹和密度。点击 **Detail** 在下方展开逐链统计。 |
| Monitor | **Live monitor** 显示运行进度、ESS 和 R-hat 诊断趋势及任务列表。点击 **View traces** 检查轨迹。 |
| Combine | 选择日志或树，先检查 **Selection** 和 **Mappings**，核对每链保留数、状态和列顺序。点击 **Write merged files** 提交正式合并。 |
| Trees | **Tree annotation** 选择目标拓扑、节点高度和注释策略。可在本页搜索分支，勾选 **Target only**，点击行检查属性和区间。**Topology diagnostics** 查看 RF 距离、树 ESS、链间配对与分支频率。 |
| Estimates | 默认汇总所有参数。点击参数名可切换到该列，重新勾选 **All parameters** 恢复全表。点击行查看完整字段，包括分类频数、可信集、缺失原因和源列名。大表纯摘要可用 **Column batch** 降低单遍读入列数。 |
| Distributions | 顶部选择核密度、直方图、频率、小提琴图、箱线图、联合分布、散点图、气泡图、分组比较或相关矩阵等面板。先选足够的列，再按需要设置 **Types**。复杂面板优先打开 Rust 矢量图。 |
| Diagnostics | 选择 **Autocorrelation**，在 **Detail table** 查看各滞后的配对数和自相关。选择 **Convergence** 后输入正整数诊断间隔，单位是原始状态，点击 **Plot convergence**。右栏 **Diagnostic step** 可修改间隔。选择 **Metric** 切换 ESS、R̂ 或 MCSE 等指标。填写运行时间时要同时提供时间来源。 |
| Demography | 在 **Choose models** 中选择模型和参数映射。可叠加多个历史，在 **History table** 查看模型记录或逐时间格均值、中位数、上下界和有效数。 |
| Settings | 修改项目名、系统跟随或明暗主题，配置 SSH 计算位置、线程数、内存和临时空间上限。点击 **Apply limits** 生效。内存与临时空间单位均为 MiB。 |

右上角 **Toggle properties** 可显示或收起属性栏。支持多选的页面可用 **Parameters** 显示参数列表，勾选复选框比较多列。进入项目菜单的 **Analysis options** 或点击属性栏的 **All options**，可按 CLI 选项名或说明搜索，**Active** 仅显示已设置项。应用前可逐项清除或重置全部高级选项。

## 图表、分页和导出

- 鼠标停在单元格上可查看完整值。破折号表示该字段不可用。带有详细记录的结果表支持点击行查看引擎返回的字段。可排序的表头只对当前结果页排序。**Inspect original result** 可切换当前页的原始结果。
- 参数名每页最多 100 项，搜索由引擎在完整表头中执行。支持多选的列表会保留不同页上勾选的参数。分析工具栏的翻页按钮读取下一页结果。表格底部若另有翻页按钮，则用于浏览本页内的多行记录。页数大于两页时，可在页码框中输入页号并按 `Enter` 跳转。
- 交互图使用有上限的预览点。逐链轨迹按状态区间和绘制宽度保留首尾点和极值。缩放、显示器像素密度或可见行数的变化不会降低摘要统计使用的样本数。其他工作区的交互图可按图例切换系列，支持缩放的图表可用滚轮或底部范围条调整范围。
- 在 **Traces** 打开 **View settings → Publication figure** 查看 Rust 生成的 SVG，再选 **Back to chain traces** 返回。其他支持矢量预览的页面用 **Publication preview** 与 **Interactive result** 切换。矢量预览有大小限制，超限时可直接导出完整文件。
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

## 实时监控

在 **Live monitor** 中点击 **Pause updates**，界面会暂停接收新快照，外部采样器仍可继续写入。点击 **Resume updates** 跟进最新结果。当前项目的 **Details** 打开逐链状态与诊断历史选项。监测日志时，点击 **View traces** 返回轨迹分析。

用 **Add task** 最多可额外固定两个监测任务。选择当前文件和首个已选参数，或用 **Other files** 指定其他文件，点击 **Start monitoring**。要持续跟踪新增记录，请使用未压缩文件。

打开监控任务的导出窗口后，窗口会锁定当时展示的代次和每条链的读取截止位置。即使文件继续增长，导出的 JSON 仍对应已显示的快照。额外固定的任务使用 **Export snapshot**，导出后只重启该任务的监测。

## 项目与远程计算

**Save project as** 保存本机 JSON，包含输入路径、启用状态、分析参数、链编号、主题、Detail 展开状态与计算主机标识。打开项目会替换当前工作区，并依据保存路径重新读取输入。原始文件、计算输出和认证凭据不随项目保存。移动输入后要更新路径。项目和命令配置都可能含本地路径和研究信息，请妥善保管。

通过 **Settings → Compute location** 使用系统 OpenSSH 配置。连接后用 **Enter paths** 输入服务器路径，计算和导出保留在服务器。先连接到项目原有的同一 SSH 目标，再打开远程项目。**Disconnect** 返回本机工作区。详见 [SSH 操作与故障排查](ssh.md)。

底部状态栏显示阶段、进度、执行时间和结果大小。**Cancel** 取消当前任务。更改影响计算的参数会发起新任务，旧任务的迟到结果会被丢弃。修正输入后可点击 **Retry** 或按 `Ctrl+R` 重试。

## 快捷键

可从 **View settings → Keyboard shortcuts** 或底部问号打开 **Workspace guide**。macOS 可将下表中的 `Ctrl` 换为 `Command`。

| 按键 | 功能 |
| --- | --- |
| `Ctrl+I` | 添加文件，远程模式下填写服务器路径 |
| `Ctrl+F` | 展开并聚焦参数搜索 |
| `↑`、`↓` | 在参数列表中移动。在逐链页面可用 `Page Up`、`Page Down` 换页 |
| `Enter` | 选择当前参数 |
| `Shift+Enter` | 在带复选框的参数列表中将当前参数加入或移出多选 |
| `←`、`→` | 聚焦轨迹或密度图后逐点检查。用 `Home`、`End` 跳到第一个或最后一个绘图点 |
| 方向键、`Shift` 加方向键 | 聚焦分隔条后移动 8 或 32 像素，`Home`、`End` 移到尺寸上下限，`Enter` 复位 |
| `Esc` | 撤销正在进行的分隔条拖动、退出放大图、清空参数搜索或关闭当前对话框 |
| `Ctrl+R` | 重新加载输入并刷新 |
| `Ctrl+,` | 打开分析选项 |
| `Ctrl+J` | 查看、复制或粘贴 CLI 任务配置 |
| `Ctrl+N` | 新建项目 |
| `Ctrl+O` | 打开项目 |
| `Ctrl+S` | 将项目另存为新文件 |
| `?` | 打开操作指南 |

使用 **CLI request** 时，**Copy JSON** 可复制当前任务配置。粘贴由 `--save-config` 保存的 JSON 后点击 **Preview request**，可只读检查返回页。预览会移除输出路径并禁用持续监控。关闭对话框会回到当前工作区。若要重现官方验收数据中的兼容口径，可参考[轨迹与人口史示例](trace.md)。

## 复验桌面端的轨迹工作区

在项目根目录准备与前端同版本、支持 `worker --stdio` 的 CLI，放入 `bin/`。使用 Node.js 22、npm 和可供 Playwright 启动的 Chromium。首次安装依赖时，在 `apps/desktop` 运行 `npm ci`。以下 Linux 命令假设 Chromium 已在命令搜索路径中。

```sh
cd apps/desktop
npm run check
npm test -- --maxWorkers=1
npm run build
SOPHY=../../bin/sophy CHROMIUM="$(command -v chromium)" node tests/trace-browser.mjs
```

Windows 下可在 PowerShell 中设置 `$env:SOPHY` 指向 `sophy.exe`，`$env:CHROMIUM` 指向可用的 Chromium 可执行文件，再运行 `node tests/trace-browser.mjs`。

[坐标测试](../apps/desktop/tests/trace-axis.test.ts)检查大整数状态、非均匀间隔、极小数、相近刻度和链色。独立的[浏览器回归脚本](../apps/desktop/tests/trace-browser.mjs)打开构建后的桌面前端，从首页输入路径、检查文件并确认导入。脚本把浏览器消息转交 Rust worker，使用固定夹具和临时生成的合成日志。宿主机的最近项目列表设为空。可按下表核对结果。

| 项目 | 核对内容 |
| --- | --- |
| 数据与精度 | 用 `stats4.log` 比较 BEAST X 和 BEAST 2 两种口径下的 CLI、Rust 返回值和界面未舍入字段。检查逐链烧入、超出 2⁵³ 的状态、保留尖峰、缺口、重启、常数与分类参数。 |
| 操作与竞态 | 取消并重试表头查询，在第 3 页恢复选中参数。延迟旧请求，验证 A → B → A 的最新快照和导出按钮状态。检查窗口内帮助、连续切换 Detail、键盘导航和放大后焦点。 |
| 布局与显示 | 测试 640 至 1920 像素宽度、1 至 32 条链、长文件名与参数名。检查三个分隔条、重启后的偏好、跟随系统、实色面板和减少动态效果。按 100%、125%、150%、200% 检查像素密度，比较 Rust 摘要是否一致。 |

每次运行生成独立的 `apps/desktop/.local/trace-*` 目录。打开 `report.json` 查看步骤、窗口尺寸、绘图宽度、通信量和截图摘要。浏览器检查覆盖前端和计算链路。系统文件对话框、原生 WebView、最近项目记录和 SSH 连接仍需在对应平台单独验收。
