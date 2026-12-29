# 后验树与拓扑诊断

Sophy 0.0.1 提供两个独立的树分析入口。用 `annotate` 选择一棵代表树、汇总后验分支及属性。用 `treetrace` 检查每条链的拓扑时序和链间差异。二者都能直接读取多份 Newick 或 NEXUS 后验树。运行时只需要 Sophy。

## 先用随包夹具核对

在项目根目录运行以下命令。输出路径应当尚未存在。

```sh
sophy annotate --compat sophy --topology mcc --heights mean \
  --burnin-samples 0 --tree-summary example-summary.json \
  --tree-output example.tree --clade-report example-clades.tsv \
  tests/fixtures/inputs/part1.trees tests/fixtures/inputs/part2.trees \
  -o example-branches.json

sophy treetrace --burnin-samples 0 --matrix example-rf.tsv \
  --clade-sources example-locations.tsv \
  tests/fixtures/inputs/part1.trees tests/fixtures/inputs/part2.trees \
  -o example-diagnostics.json
```

两条输入链的数字叶标签使用不同的翻译表。第一条链保留 3 棵，第二条链保留 2 棵。在代表树中，A 与 B 的共同分支出现 3 次，支持度为 0.6。它出现时的平均节点高度为 2，在全体 5 棵样本中寻找 A 与 B 的最近共同祖先，平均高度为 3.2。两条链之间共有 6 个树对，对称 RF 距离为 0 和 4 的各 3 对。

## 读入、筛选与时间

- 输入文件按参数顺序从 1 编号，树的原始序号 `index` 从 0 开始。NEXUS 中各个树块先按自己的 `Translate` 还原叶名，再比较叶集合。叶序、编号及左右子树顺序可以变化。缺叶、重复叶、断裂树语句及重复后代集合的单子节点会导致明确错误。
- 显式烧入可选 `--burnin-percent P`、`--burnin-samples N` 或 `--burnin-states S`。百分比按链向下取整，状态门槛保留原始状态大于等于 S 的树。`--chain-burnin 2:samples:25` 单独覆盖第 2 条链。然后用 `--thin K` 从每链第一条保留记录起每 K 条取一条。默认 K 为 1。
- 每条链内状态严格递增。采样间隔变化会记录在 `initial_step` 与 `step_changes`。遇到状态重启，请拆分为独立输入。树 ESS 的滞后单位是保留样本数，保留不等间隔时应结合原始状态解释。
- 每棵树按根到最近采样叶的最大路径长度确定根高。节点高度等于根高减去根到该节点的路径长度。不同时间采样的叶可以有非零高度，枝长沿用输入单位。分支注释不会自行把相对高度换成日历年份。

## 选择版本与目标

| 模式 | 拓扑默认 | 高度默认 | 烧入默认 | 可选拓扑 |
|---|---|---|---|---|
| `--compat sophy` | MCC | 条件均值 | 10% | MCC、MSCC、HIPSTR、MrHIPSTR、严格多数、用户目标 |
| `--compat beastx` | HIPSTR | 条件均值 | 0 棵 | HIPSTR、MrHIPSTR、MCC、严格多数、用户目标 |
| `--compat beast2` | MCC | CA | 10% | MCC、MSCC、用户目标 |

`--topology mcc` 在保留的样本中最大化内部节点支持度的对数和。`--topology mscc` 最大化支持度之和。支持度的分母是所有链的保留树总数。并列按输入顺序选择第一棵。`--tree-summary` 保存获选树的原链号、序号、状态和分数。

`--topology hipstr` 按观察到的父子分裂自底向上优化，`--topology mrhipstr` 另优先保留多数分支。结果可能是样本里没有整棵出现过的组合。若分裂评分完全相等，Sophy 采用最先观察到的分裂。X 10.6.0 在此情况下受随机指纹影响，可能给出另一棵同分树，见[原版平分复现](tree-validation.md#四种拓扑的独立例子)。两者要求二叉分裂。`--topology majority` 只采用支持度严格高于 0.5 的分支，平分时会保留多分叉。X 原版的多数共识只在图形界面公开。

`--target target.tree` 直接使用一个单树文件，默认选中 `target` 方法。不能与其他搜索方法连用。独立目标树不计入样本，目标独有分支的支持度为 0，均值或中位数模式保留该节点原高度并标记缺失。`--reference ref.tree` 另作比较，`--tree-summary` 的 `reference` 给出目标、参考及共同内部分支数。

## 定高和属性

| 参数 | 含义 |
|---|---|
| `--heights mean` | 对恰好存在该后代集合的样本取均值 |
| `--heights median` | 对同一条件样本取中位数，偶数取中间两值的中点 |
| `--heights ca` | 在每棵样本中求目标节点所含叶的最近共同祖先，再平均其高度 |
| `--heights keep` | 保留 MCC、MSCC 或用户目标的原高度 |

父节点高度减去子节点高度给出新的枝长。各节点独立定高后可能出现负枝长，结果保留该值，`negative_edges` 记录目标树后序下标。FX 模式把绝对长度小于 10⁻¹⁶ 的叶枝识别为潜在直接采样祖先，按叶身份区分相同后代集合的祖先结构。该语义不能与 FX 的 CA 定高连用。如果零长叶代表普通分叉，可指定 `--no-sa`。

`--limit-frequency P` 和 `--limit-count N` 为性状注释的最低支持度及观测数，默认 0 和 1。过滤不会移除树的分支。支持度、条件高度和按全部样本求得的 CA 需要分开解释。X 模式的高度摘要由独立阶段产生。FX 的 `height` 是条件均高，`CAheight_mean` 是仅在有足够变化时输出的共同祖先均高。

- `--hpd-intervals 0.5,0.95,0.99` 选择高度 HPD 质量，默认 0.95。先按原精度排序，窗口大小取质量乘样本数并四舍五入，选宽度最小的窗口，同宽取第一个。`--hpd-limit N` 默认 1，X 默认 10。常量省略分布字段。
- `--kde` 开启正态核密度曲线。Sophy 默认至少 200 个值，`--kde-limit` 改变门槛。`--kde-count` 默认划分 100 段，含两端共 101 点。X 10.6.0 实际将 `--kde-count` 当作曲线的样本数门槛，固定输出 101 点。它的 `--kde-limit` 只与未公开的 KDE 区间计算有关。设置任一参数都会启用 KDE。
- 二维性状在两个分量均变化时支持联合轮廓。`--hpd2d 0.80` 显式设定质量，`--no-hpd2d` 只保留边际区间。Sophy 和 FX 默认 0.80。X 命令行把 80 当作分数传入，导致联合轮廓被略过。复现 X 图形界面时请显式指定 0.80。
- `--force-discrete` 在 Sophy 中将整数词形按分类性状处理。X 默认这样处理整数。FX 的读取器把常规数字属性转为浮点值，此开关影响实际整数类型，例如根的零长度。并列众数一起输出，类别和对应概率成对保留。
- 节点属性与入边属性分别返回 `attributes` 和 `edge_attributes`。`observations` 和 `warnings` 提示各性状实际出现次数与缺失。Sophy 按实际出现的数值汇总。X 和 FX 在部分缺失时保留原版数值数组中的零槽，判断性状是否变化则只检查实际观测值。FX 另按第一次出现时的字段类型处理。

## 大树和内存

先根据记录中可能变化的部分选择方式。以下示例中的 `scratch` 是已存在且有足够空间的项目内目录。

| 目标与输入 | 选择方式 | 对结果范围的影响 |
|---|---|---|
| 树拓扑固定，日期、边长和属性继续采样 | `--fixed-topology` | 核验整棵树，分支支持度均为 1，保留全部高度、边长和性状样本 |
| 拓扑多样，候选分支总数远高于单树节点数 | `--external`，采用 MCC 或 MSCC | 目标搜索保留所有候选，完成后只索引目标分支 |
| 已有独立目标，后验树可以不一致 | `--external --target target.tree` | 免去搜索，直接在每棵后验树中查目标分支，仍计算真实支持度 |
| 要求全部少数分支或逐树八项距离 | 普通索引，必要时另加 `--low-memory` | 保留完整分支目录，需确保其可装入内存 |
| 单个分支的后验样本很多 | `--low-memory` 可与固定模式或外排模式之一合用 | 对连续分区逐个排序，仍使用全部样本的精确中位数与 HPD |

### 固定拓扑

对确知拓扑固定的后验使用以下形式。`--fixed-topology` 会跳过候选评分，逐棵精确核验叶名、分支和直接祖先身份，允许兄弟交换。如果指定了 `--target`，所有保留样本都要与该目标相符。任何冲突都会终止并标明原始链和树序号。CA 与条件高度在此时使用同一组精确数据。常规 MCC 或 MSCC 路径也会在完整计数已证明拓扑固定时采用该简化。

```sh
sophy annotate --fixed-topology --topology mcc --heights mean \
  --memory-limit 1073741824 --temp-limit 17179869184 --temp-dir scratch \
  --format native --nexus-header --tree-summary fixed-summary.json \
  posterior.trees -o fixed.tree
```

显式固定拓扑时，程序先轻量扫描状态以应用每条链的烧入和抽稀，再读取第一棵保留树建立模板。该次读取在目标记录结束后立即停止。指定独立目标时直接使用给定模板。随后一次属性扫描逐棵比较，读取器采用串行方式保持单棵树的内存规模，节点归约仍可多线程运行。分区数增加不会引起按分区反复扫描原始树文件。除非另外请求 `--metrics`，无需再遍历后验树。

自动识别时程序在常规分支计数中保留第一棵树的分支编号和原始长度。只有节点数相等且所有分支身份相符，才会复用该树，跳过再次定位首树、所有候选重评分和逐树共同祖先搜索。若期间发现拓扑变化，程序释放此模板并按选定方法继续。显式固定模式遇到变化直接报错，不能把该选项当作跳过树检查的开关。

### 外排选择

对拓扑高度多样的样本，`--external` 在临时目录按分支分区并外排。MCC 和 MSCC 用精确成员检查后得到的计数评分，按原始树及后序顺序归并以保持平分规则。指定用户目标也可直接按目标匹配。该模式只报告目标分支，不能与 `--clade-report`、`--metrics` 或 `--fixed-topology` 同用。普通原生树输出在分支索引超过内存预算的三分之一且没有要求完整分支表或逐树度量时，可自动进入外排。`settings.external` 显示实际选择。

```sh
sophy annotate --external --topology mcc --heights ca \
  --memory-limit 2147483648 --temp-limit 137438953472 --temp-dir scratch \
  --format native --nexus-header --tree-summary external-summary.json \
  variable.trees -o external.tree
```

外排首先保存每棵树按深度优先顺序访问叶的排列，以及每个内部分支的常数长度记录。遇到相同指纹和大小时，若最小、最大编号和叶数已严格证明集合相等，可直接计数。其余情况逐叶核验候选集合，直接采样祖先的身份独立比较。频数重排回原始样本和树内顺序再评分。全程不保存整套树或逐节点的全叶位图。

`settings.external` 和 `settings.fixed` 显示实际使用的策略。`branches` 记录观测到的不同内部分支数，`branch_scope` 标出统计范围。外排搜索能报告后验全体内部分支总数，输出的详细分支行仅覆盖目标。外排配合独立目标时，只能报告目标中实际观测到的分支数量。HIPSTR、MrHIPSTR 与严格多数共识需常规分支索引，不能请求 `--external`。JSON 和 TSV 会默认保留少数分支，因此不会自动切换到仅记录目标的策略。

### 精确分区和资源估算

`--low-memory` 限制每批完整节点分布的大小。批次过多时，程序在同一次属性扫描中按目标后序分区保存二进制双精度数和原始注释。各分区分别回读一次，排序后立刻编码并释放已完成的节点字段。因此改变内存预算不会引入抽样或近似分位数。

启用 `--low-memory` 时，每组完整节点的预计工作集上限为 192 MiB。每个节点的数值序列都要容纳其所有样本，特殊情况下，单个节点可超过 192 MiB，但仍须满足总内存预算。该模式还会关闭常规 MCC 或 MSCC 的候选缓存。未证明固定拓扑时，程序可再扫描一次候选树以选优。它不会让超出内存的全体分支目录自动变小。对分支特别多的输入，优先考虑外排。

估算临时目录时，记 `L` 为叶数、`N` 为保留树数、`V` 为目标节点数、`B` 为分区数、`J` 为所有保留树的内部节点总数。二叉树有 `V = 2L − 1`，`J = N(L − 1)`。以下按字节估算原始数据，未包含文件系统分配粒度、属性字符串与最终输出文件。

| 阶段 | 估算方法 |
|---|---|
| 外排选择 | 叶序列为 `4NL`，首轮分支记录为 `28J`，回排频数为 `12J`。旧排序段与新段合并时可能同时存在，预留 `4NL + 80J` 可覆盖这三类记录的重叠 |
| 固定拓扑的分区 | 高度及分区计数为 `8NV + 4NB`。Sophy 和 FX 还要为每个父子横跨分区的节点额外存 `8N` |
| 一般拓扑的分区 | 各样本与目标匹配的每个节点存 20 字节，X 为 12 字节，另加 `4NB`。CA 定高另需存 `8NV` |
| 属性与输出 | 每个原始属性串有长度记录，同一节点上的多个属性另有索引。结果逐节点编码，常驻字节上限取内存预算的十二分之一和 256 MiB 中较小者，超出部分暂存到磁盘 |

外排选择结束后会释放这部分临时空间，再开始注释分区。以 10 万叶、1 万棵二叉树为例，固定拓扑高度本身约需 16 GB。常规外排选择中的叶排列和两轮排序记录若按上表保守分配约需 84 GB。这里使用十进制 GB。这些是容量计算，实际使用量与分支匹配比例、注释多少和分区方式有关。

预算参数可直接用字节。临时目录必须存在、可写且有足够空间。超出 `--temp-limit` 或可用空间时会保留错误信息并清理本次私有临时文件。可减少并行度、换用容量更大的临时目录或调整预算后重试。

`--tree-summary summary.json` 中的 `passes` 包含轻量计数、定位到单棵树的读取和全文件分析，`batches` 为节点分区数。`selection_peak_bytes` 和 `reduction_peak_bytes` 记录选择与归约各阶段的临时空间峰值，`temp_peak_bytes` 取两者较大值。`partition_cleanup` 为 `removed` 表示已成功移除临时分区目录，`not_needed` 表示未创建该目录。`index_bytes` 和 `batch_estimate_bytes` 是分支索引及最大分区的内存估计。实际进程峰值应另用系统监测工具记录。

## 选择导出内容

| 文件 | 用途 |
|---|---|
| `--format native -o out.tree` | NEXUS 代表树。`--nexus-header` 增加翻译表，Sophy 和 FX 还包括 TAXA 块，FX 自动带头 |
| `--format json` | 分支数组。根包含在内，普通表省略叶。`count`、`total`、`support`、`mean`、`ca`、`on_target`、`height` 和 `length` 分开给出 |
| `--format tsv` | 同一分支表的文本形式，缺失数值为 `NA`，属性列是 JSON |
| `--tree-output out.tree` | 表格之外另存代表树 |
| `--clade-report all.tsv` | 额外输出含少数分支的支持度表 |
| `--tree-summary summary.json` | 生效选项、逐链状态范围、采样间隔变化、索引和分区规模、参考树比较、异常及目标支持度统计 |
| `--metrics distances.tsv` | 各保留树相对定高后的代表树的八项距离 |

`target_credibility` 统计含根的内部节点。`equal_one` 给出支持度恰为 1 的计数。`strictly_above` 对 1、0.99、0.95 和 0.5 均使用严格大于，以便审计 X 原版的打印规则。

`--compact-clades` 用节点编号、直接子节点编号和叶名字典代替反复展开全部后代。超过 4,096 个叶，或所有分支后代数之和超过 2,000,000 时自动启用。紧凑模式无需为每个少数分支额外寻找所有树上的 MRCA。需要查询某组叶的 CA 时，可将其放入目标树并指定 `--heights ca`。

逐树距离按 Branch Score、Clade Height、Kendall–Colijn 三个参数 0、0.5 和 1、单侧 Robinson–Foulds、Rooted Branch Score、Steel–Penny 排列。Sophy 增列链、序号和状态，允许多分叉。X 保留其二叉树约束、原始树序号和两项历史排序规则。大树逐叶对度量需要平方量级工作，只有显式请求时才计算。

## 多链拓扑 ESS

`treetrace` 按每条链独立计算。每棵树取不含叶和根的有根分支集合。对称 RF 距离为两个集合的对称差大小，`x_one_sided_rf` 是样本集合相对参考集合的单侧差。未指定 `--reference` 时使用第一条链第一棵保留树。分叉数不同时，单侧差未必等于对称距离的一半。

对含 n 个样本的链，令 D 为对称 RF 距离。把所有 i 小于 j 的 D² 相加并除以 n(n−1) 得到树空间方差 V。滞后 k 的 `lag_squares` 是同一条链中相隔 k 个保留样本的距离平方和，配对数为 n−k。相关值等于 1 减去该滞后的平均距离平方除以 2V。找到第一对和不为正的相邻相关值，截断点为这对中的后一个位置。ACT 等于 1 加上从滞后 1 到截断点前相关值之和的两倍，ESS 等于 n 除以 ACT。短链、零方差和非正 ACT 另见 `reason`。退化时不能将满样本数解释为有效混合。

`--block-size N` 控制距离分块宽度，默认 64。链内计算上三角，链间覆盖完整笛卡尔积。`between` 保存各链对的距离分布，`clades` 按最大链间频率差排列，未出现的分支补零。`--clade-sources` 可从分支 ID 查回全部链号、序号和状态。`--matrix` 才会额外写出完整矩阵，空间与运行时间均可能很大。

`treetrace --fixed-topology` 逐棵验证全部保留树与第一棵保留树的拓扑一致，根的采样祖先身份也在核验范围内。`--reference` 仅用于距离轨迹，无需与后验相同。常规诊断自动共享内容相同的排序分支列表，`distinct_rf_topologies` 记录不同的 RF 分支集合数量。若某两条链各自保持固定拓扑，仅需计算一次两者间的距离，分布中仍完整加权计入所有链间配对。`--low-memory` 将距离分块的归并限制为一个工作线程。

诊断的紧凑模式在 JSON 中提供 `taxa` 和 `children`，据此从分支 ID 逐层恢复后代。`--clade-report` 的紧凑 TSV 逐行给出 `children` 对象，字符串是叶名，数字是内部子分支的 `clade_id`。按 ID 解析时允许前向引用。`sampled_ancestor` 列单独标出直接祖先。

## 终端界面与服务

CLI 和 TUI 复用同一计算库与参数模型。可用 `--save-config run.json` 保存配置，在 `sophy tui --config run.json --save-config replay.json` 中查看结果，`r` 重算预览，`x` 执行并写出，`e` 保存可重放配置，`q` 退出。重放前请改用空闲输出路径，包括附加报告。

`sophy annotate --services` 列出内置的 FX 拓扑和高度服务。`--version-file version.xml` 可按 XML 服务类型和类名选择允许的内置服务。未知服务名会触发错误。CCD0 和 CCD1 是独立的外部插件，Sophy 0.0.1 不动态加载它们。各原生日常入口、默认值及已知上游问题见 [参数与用例矩阵](tree-matrix.tsv) 和 [对照说明](tree-validation.md)。
