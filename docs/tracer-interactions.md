# Tracer 工作区交互对照

## 参考版本与实机观察

按 [项目版本表](../specs/references.tsv) 固定到 [Tracer 1.7.2](https://github.com/beast-dev/tracer/tree/317428c64bd6f59f0dde5456edf5a8824b32f3bc)。在 Linux 虚拟显示器上运行其发行版 JAR，加载项目回归测试的两条日志，依次检查单参数 Estimates、双参数 Marginal Density 和 Joint-Marginal、单参数 Trace、四参数 Joint-Marginal。这里的截图观察只用于确定控件位置和操作流程。数值、内存及延迟另行验收。

| 观察对象 | 原版行为与源码位置 | Sophy 操作约定 |
| --- | --- | --- |
| 文件和参数 | [TracerFrame.java L153–328](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/application/TracerFrame.java#L153-L328) 左侧两张可多选的表，上下和左右分隔条都可以拖动。原版文件区有加减和 Reload。 | 左上 Trace Files，左下 Traces，右侧共用一个分析工作区。支持拖动分隔条和调整参数列宽。 |
| 切换文件、修改 Burn-in | [TracerFrame.java L594–907](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/application/TracerFrame.java#L594-L907) 重新计算受影响的文件、恢复参数选择，多份文件按公共列展示。 | 每个文件保留自己的 Burn-in。States 显示 Rust 读出的末状态。百分比、样本数和状态阈值使用明确单位，状态用字符串传输，保留大整数精度。 |
| Combined | [CombinedTraces.java L45–80](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/CombinedTraces.java#L45-L80) 要求参数名、顺序、类型、个数和步长相同，生成虚拟 Combined 项。 | 由 Rust 处理列兼容和采样规则，显示合并估计或逐链估计。保留来源和链编号。Sophy 合并 ESS 的口径是逐链经典 ESS 之和，不能据界面相似推断与原版拼接 ESS 等价。 |
| 选择 | [TracerFrame.java L171–239](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/application/TracerFrame.java#L171-L239) 两个表均启用多段区间选择。监听器在选择调整结束后才触发分析。 | 单击、按下拖动、反向拖动、边缘滚动、Shift 区间、Ctrl 或 Command 增减、全选、方向键均以当前排序和过滤后的列表为准。拖动只更新行高亮，松开提交一次，取消恢复上次选择。 |
| 参数表 | [TracerFrame.java L1673–1846](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/application/TracerFrame.java#L1673-L1846) 表头依次为 Statistic、Mean、ESS、Type，低于 100 和 200 的 ESS 分级着色。 | 保留原始参数名和后缀，支持搜索、自然排序、低 ESS 及缺失值筛选。缺失结果显示为破折号，原因可悬停查看。 |
| 标签页 | [TracePanel.java L64–96](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/TracePanel.java#L64-L96) 四个面板共享选择。 | 顺序和英文名保持一致，首次显示 Estimates。切换时保留文件和所有已选参数。 |
| Estimates | [SummaryStatisticsPanel.java L114–181](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/SummaryStatisticsPanel.java#L114-L181) 单条轨迹展示统计摘要和频数图，多条显示区间图。 | 单参数使用 Rust 后验密度、均值和 95% HPD，Detail 展开逐链信息。多参数用同轴区间图和比较表，逐链轨迹保留在 Trace。 |
| Marginal Density | [ContinuousDensityPanel.java L52–125](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/ContinuousDensityPanel.java#L52-L125) Display 可选择 KDE、Histogram、Violin 等图形。 | 保留绘图方式和图例，所有密度点、频数及区间来自 Rust。 |
| 离散分布 | [DensityPanel.java L66–84](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/DensityPanel.java#L66-L84) 按首列选择连续或离散界面。[DiscreteDensityPanel.java L141–216](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/DiscreteDensityPanel.java#L141-L216) 检查各列类型和分类标签，离散参数画频率图。 | 混选类型时保留全部选择，Distribution group 切换连续密度和每个离散参数的频率图。逐链查看频率时，同一类别按名称对齐，各链概率沿用 Rust 原值。 |
| Joint-Marginal | [JointDensityPanel.java L71–103](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/JointDensityPanel.java#L71-L103) 两条连续轨迹显示散点，更多轨迹显示矩阵，离散数据有独立分支。 | 两参数显示联合散点，更多数字参数使用相关矩阵，逐链切换。只绘制 Rust 返回的相关系数，保留缺失和未定义状态。 |
| Trace | [RawTracePanel.java L56–75](https://github.com/beast-dev/tracer/blob/317428c64bd6f59f0dde5456edf5a8824b32f3bc/src/tracer/traces/RawTracePanel.java#L56-L75) 原版可显示 Burn-in，叠加多条折线。 | 保留 Sophy 分行、链标识、断点、状态精确读数和展开查看，提供叠加与状态范围缩放。缩放只影响图形。 |

原版代码仅用于行为对照。Sophy 的界面使用 React 实现，所有统计量均来自共享 Rust 引擎。此表说明设计依据和差异，不作为验收通过记录。

## 查看大量参数

- 选择依照当前排序和筛选后的行顺序。清空搜索时，已选行会回到列表视区。按 Esc 可取消正在进行的拖选，鼠标松开前不会提交后验分析。
- 多选 Estimates 使用完整参数索引。Marginal Density 和 Trace 每组最多八个参数，Joint-Marginal 每组最多十六个参数。末组不足三个参数时与前一组少量重叠，以便仍可读取相关矩阵。分组只改变绘图范围，所有选中项继续保留。
- 在 Marginal Density 中比较量级相差很大的参数时，勾选 Separate scales，可将各参数画在独立的横纵轴上。每个参数的所有启用链仍共用相同坐标轴。滚轮可上下浏览，按住 Ctrl 滚动或拖动底部滑块可同步缩放，Reset zoom 恢复完整范围。用 Tab 聚焦滚动区域后，Home 和 End 可跳到两端。回到共用坐标轴模式时，直接滚动滚轮即可缩放。
- 逐链选择时，Estimates 显示单独的估计表，Detail 打开采样信息。左侧 Mean 汇总启用文件，ESS 是可计算时各链 ESS 之和。切换文件或调整 Burn-in 后，以 Rust 返回的新值为准。
- 轨迹行和参数行按可见区挂载。超过四条链时省去曲线下方的填色层，保留相同采样点、断点、Burn-in 标记和逐链线型。所有横轴标签水平显示，过密时省略部分刻度，悬停或键盘可读取精确坐标。
- 图表缩放、图例开关、筛选和各表滚动位置只在当前窗口保留。切换项目或计算主机会清空这些临时状态。存入本地偏好的仅有分隔条位置和列宽。
