# 参数轨迹工作区 v1

Sophy 的 Rust 计算库提供两种可重放的轨迹查询。普通的 `trace` 仍沿用原有统计行、图层及预览结构。下列示例均从项目根目录读取合成夹具，使用单线程。实际命令可替换为当前构建的程序路径。

```sh
target/release/sophy trace --workspace --panel trace --column x \
  --preview-width 672 --threads 1 --burnin-samples 0 --common-prefix \
  tests/fixtures/inputs/stats10.log tests/fixtures/inputs/stats20.log

target/release/sophy trace --workspace-index --column x --threads 1 \
  --burnin-samples 0 tests/fixtures/inputs/stats10.log tests/fixtures/inputs/stats20.log

target/release/sophy trace --workspace --column theta --threads 1 docs/examples/missing.tsv
```

## 读取快照

`--workspace` 默认选择一个参数，支持多条链，返回 JSON 数组。行序与展开后的输入链序相同，`chain` 从 1 开始。沿用 `file`、`column`、`compat`、`raw`、`removed`、`retained`、`count`、`warnings` 及逐链数值。`raw` 包含状态上界内的原始记录。`retained` 计烧入、抽稀和条件选择后保留的行，`count` 只计其中该参数的有效值。状态和样本序号所用坐标系相互独立。

加 `--workspace-columns` 可同时查询一至八个已选参数，输出先按请求的列顺序，再按输入链顺序排列。每个参数各有一行 `chain=1` 的合计摘要。`--workspace-range -200..500` 仅改变轨迹的可见状态区间，两端均包含，摘要始终使用全部保留记录。单参数可用 `--panel density` 生成分布图，整数核密度加 `--numeric-kde`。多参数工作区用普通面板请求导出图形和点表。

每行的 `workspace` 包含以下字段。只有首行另有 `workspace.summary` 与行级 `diagnostics`、`ess_sum`。在任务服务中，按既有会话、请求和快照标识检查结果是否仍属当前选择。跨页结果须读取完整后再同时替换图、表和导出对象。

| 字段 | 解释 |
|---|---|
| `version`、`width` | 版本为 1，像素桶宽度由 `--preview-width` 设置，范围 4 到 2048，默认 672 |
| `unit` | 按显式日期类型或 Delphy 日志语义识别。缺乏单位依据时为空串。`calendar year` 是日历年，`years before latest tip` 从最新采样时间回溯 |
| `state_min`、`state_max` | 所有输入链原始状态的全局范围，包括烧入。较短链到真实末点结束 |
| `raw_first_state`、`raw_last_state` | 本链实际的首尾状态。重启时，末状态可能小于最大状态 |
| `first_retained_state`、`last_retained_state` | 本链选择后的实际首尾状态，保留行数为零时均为 `null` |
| `burnin_segments`、`segments` | 分别为烧入区和选择后数据。每段为有序的 `[状态字符串, 数值]` 点数组，各段独立绘制。单点段也应可见 |
| `restarts`、`gaps` | 状态重复或回退的边界数，以及间隔改变、筛选缺口、连续非有限值区间数 |
| `labels` | 跨链统一的分类标签表，点的纵值是从 0 开始的索引。数值型参数为空数组 |
| `density`、`density_method`、`density_reason` | 由全部有效保留值计算高斯核密度，最多返回 512 个 `[横值, 密度]` 点。无可用曲线时为空数组，并提供原因 |
| `ess_method`、`ess_reason` | 逐链经典 ESS 算法及缺失原因，数值在行级 `ess` 中 |

工作区内所有状态均为十进制整数字符串。换算显示位置时先用任意精度整数减去共享起点，再转换为比例。核心对状态差值用整数分桶，宽度放大造成 128 位乘法溢出时，直接比较精确的桶边界。每个像素按原始序号保留首、最低、最高和尾点，排序并去重。每条链的烧入和保留区域各至多 `4 × width` 个点。像素内断点很多时可以省去未被选中的微小段，但保留下来的不同段不会连接。密度过密时同样保留端点和极值。缩放不会改变统计输入。

## 烧入与异常

每条链优先采用 `--chain-burnin`，其次采用全局烧入，再使用兼容模式的默认值。第一次重启前后的状态可能重复，状态烧入阈值和 `--until-state` 会存在歧义。遇到这种输入可显式指定样本数或百分比烧入。未指定烧入时，重启链按样本总数的 10% 移除前缀。全非负重启链允许显式零状态烧入。不改变重启前缀的链身份。

`--workspace` 始终返回实际烧入区。`--hide-burnin` 只影响另行请求的正式图或绘图表。百分比为 100、样本阈值超过总行数、条件筛空时返回零个保留行。初始文件没有数据记录、解码失败或指定的状态上界早于首条记录时报告输入错误。部分链缺列时，`parameter_absent=true`、有效值数为零，数值栏为 `null`。`--missing error` 对选中的缺失值保留严格拒绝行为。列为常数、仅有一个样本或分类标签时，查看 `warnings` 和各项不可用原因。分类标签不会用于估计数值密度。

## 汇总与诊断

- `summary.count` 是各链的有效保留值数之和。数值型参数的 `mean` 与 `hpd95` 由这些值按选定兼容口径求得。X 和 Tracer 的兼容常数处理会保留上游的零分位数与 HPD，并发出告警。布尔及分类参数不给出跨链数值均值和 HPD。
- `summary.ess` 对每条独立输入链先计算经典正序列 ESS，再相加。任一链不可用时，总值为空，`ess_reason` 给出原因及链号。跨过状态重启、常规日志采样间隔切换、过滤断点或缺失保留值时，不对断裂序列估计 ACT、MCSE 和 ESS。Delphy 日志允许正向不等间隔，ACT 按保留样本计。显式抽稀保留固定步距。
- `summary.rhat` 为秩归一化分链 R̂ 和折叠分链 R̂ 中的较大值。完整的 `diagnostics` 还给出 `ess_bulk`、`ess_tail`、`ess_mean` 及 `mcse_mean`。单链、链过短、缺列、跨断点或退化序列均可能使诊断不可用。`rhat_reason` 随主 R̂ 的缺失而出现，其他分量的异常另看 `diagnostics.reason`。
- 第一条示例中，汇总用足 30 个样本。`--common-prefix` 只让跨链诊断采用每链前 10 个保留值，`used=[10,10]`、`discarded=[0,10]`，状态范围均为 0 到 9000。第二条链的轨迹仍延伸到 19000。去掉此开关时，两链长度不同，R̂ 为空。
- `--workspace-index` 返回 `column`、`kind`、`count`、`ess`、`ess_method`、`ess_reason`、均值、中位数、标准差、MCSE 和 95% HPD。`chains` 同时提供每条链的统计量、状态、烧入和有效计数。合计经典 ESS 与单参数快照同口径。可重复给出 `--column` 请求当前页。不指定参数则取首链的表头顺序。默认每次投影 16 列，可用 `--column-batch` 调整。超过内存预算时自动减小批次，最小批次仍超限会报告资源错误。每批复查输入路径、长度和修改时间。

## 导出与边界

`--svg`、`--pdf`、`--panel-data` 使用保留轨迹的原始点数。`--raw-trace` 和 `--selected-trace` 分别输出原始和保留记录。导出原始文本时，缺列的单元格为 `NA`。共享标签轴最多承载 512 个标签，标签字节及索引开销合计不超过 32 KiB。显式整数类型的长序列可能省去频次明细并附警告。每行 JSON 大小不得超过内存预算的十六分之一，行上限限制在 128 KiB 至 1 MiB 之间。超限时可减小绘图宽度。上述界限均保持完整统计计算。

字段约束见[数据契约](schema/README.md)。本地定向测试可执行 `cargo test --locked --offline -p sophy-trace --test workspace`。
