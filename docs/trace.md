# Sophy 0.0.1 轨迹、诊断和人口史

## 从同一条链开始

在项目根目录执行下面的命令。`tests/fixtures/inputs/stats4.log` 只有 4 行，足够看出各版本的中位数和区间差别，不能用来判断收敛。输出文件请选用尚未存在的路径。

```sh
sophy analyse --compat beastx --burnin-states 0 --format tsv \
  --fields column,count,mean,sd,mcse,median,hpd95 tests/fixtures/inputs/stats4.log
sophy analyse --compat beast2 --burnin-percent 0 --format tsv \
  --fields column,count,mean,sd,mcse,median,hpd95 tests/fixtures/inputs/stats4.log
sophy trace --compat tracer --panel trace --hide-burnin \
  --panel-data points.tsv --pdf trace.pdf --save-config view.json \
  tests/fixtures/inputs/stats4.log
sophy tui --config view.json
```

上面两份数值报告中 X 的中位数为 2，95% HPD 为 [1, 100]。FX 的中位数为 3，95% HPD 为 [1, 3]。第三条命令同时导出矢量 PDF 和每个图形坐标。最后一条命令在终端中打开同一配置。要再次正式导出，请在设置中换用新文件名。

命令 `analyse`、`trace`、`demography` 共用输入与选择规则。`--input-format` 指示数据来源，`--compat` 选择分析口径。默认 `sophy` 采用科学分析口径，`tracer` 对应 Tracer 1.7.2，`beastx` 对应 BEAST X 10.6.0，`beast2` 对应 BEAST.app 2.7.8 的 LogAnalyser。人口史可选 `sophy` 和 `tracer`。默认结果为 JSON。`--format tsv` 适合复制进表格。`analyse --format native` 用于和原版文字报告对照，舍入后的表值不适合继续计算。

在 TUI 用 `Tab` 或 `f` 打开参数，选择后按 `Enter` 编辑。`i` 加载文件，`d` 移除，`v` 选列，`c` 切换口径，`B` 编辑烧入，`r` 重读并预览。`t` 查看原始结果，`e` 保存任务，`x` 依照当前文件设置正式导出，`?` 查看按键。输入多个文件时以参数顺序作为链号，链号从 1 开始。重载或修改参数后重新运行，清空 `filter` 字段即恢复无条件后验。

## 选择记录与列

```sh
sophy trace run1.log run2.log --column rate --column height \
  --burnin-percent 10 --chain-burnin 2:samples:500 --thin 2 \
  --types 'rate=real,height=real' --filter 'rate=0.01..0.5;group=red|dark blue' \
  --raw-trace raw.tsv --selected-trace retained.tsv --format tsv
```

- 重复 `--column NAME` 可指定输出顺序。`--tag a,b` 在 FX 口径按首文件中列的次序排列。不同文件先按名字重排，缺所选列时停止。`--independent` 允许异构日志分别汇报。目录搭配 `--recursive` 按文件名字典序递归查找 `.log`、`.txt`、`.p`、`.log.gz`、`.txt.gz`。X 默认递归，只查找 `.log` 和 `.p`。
- `--until-state S` 包含原始状态不大于 S 的记录。按链设置 `--chain-burnin ID:states:N`、`ID:samples:N` 或 `ID:percent:N` 会覆盖全局烧入。`--burnin-samples N` 跳过 N 条记录，`--burnin-percent P` 跳过记录总数乘 P% 后向下取整的条数。超过可用记录时停止。
- 等步长日志在 X 和 Tracer 模式下使用 `--burnin-states B` 跳过 `floor(B/采样步长)` 条，即使初始状态非零也如此。X 完整报告与 Tracer 默认以末状态的十分之一作为烧入状态数，X 短报告默认为 0。Sophy 和 FX 默认舍弃前 10% 记录，显式状态阈值则保留从首个 `state ≥ B` 开始的记录。FX 原版 `-b` 表示百分比。
- 检出同时含有 `numMuts` 和 `likelihood_really_logG` 的 Delphy 日志时支持严格递增的不等间隔状态。若间隔改变，所有模式都从首个 `state ≥ B` 开始，`initial_step` 只表示首次间隔，`input_step` 和 `step_states` 为空，ACT 的单位为保留记录数。常规日志若状态回退、重复或改变步长，请先拆分和检查。
- `--rename 'theta=Posterior scale,beta=Rate'` 可修改摘要、表格和图中显示的参数名。选择列、覆盖类型、筛选、计算边际似然时都用原始名称。改名行的 JSON 字段 `source_column` 保留来源。名称不得为空白、控制字符、重复名称或 `state`、`sample`、`chain`、`index` 等保留名。
- 先去除烧入，再从第一个保留值开始每 `--thin N` 条取一条，最后对每条链采用相同的 `--filter`。分号连接的条件同时成立才保留，类别用竖线列举，范围 `a..b` 包含端点，任一端可留空。筛选可引用未展示的列。`--raw-trace` 导出所选列的原始文字值，`--selected-trace` 只导出实际保留值。两者均带链号、从 0 开始的原行索引和精确原始状态。
- `--types` 可指定 `real`、`integer`、`categorical`、`boolean`、`time`、`auto`。含空格的类别需在输入中按字段保存。仅有数字的标签如 `001` 请显式声明 `categorical`，避免数值化丢失前导零。整数列限制在 ±(2⁵³−1) 以内。日期列接受十进制年份或 `YYYY-MM-DD`，公历 1 月 1 日为整数年，闰年分母为 366。
- 空字段、`?`、`NA`、`NaN`、`Inf` 等按缺失处理。有缺失时，JSON 的 `missing_reasons` 分列空缺、NaN、正无穷和负无穷的次数。科学计数法可用于精确整型状态及实数列，超出浮点范围的数字字面量会报告行号。默认按列排除缺失，联合图仅保留成对有效值。`--missing error` 要求所选参数无缺失。`retained` 是筛选后行数，`count` 是该参数有限值个数，`missing` 是二者之差。`removed` 只计烧入。`first_state` 和 `last_state` 记录选择边界，超出 64 位的整数以十进制字符串保留。
- `--threads N` 限制并行数。`--column-batch N` 对匹配列的纯摘要分批重读，保留完整时序和排序精度。此时不要请求 PDF、SVG 或面板数据。内存不足时优先减少所选列，必要时调小列批次或增大 `--memory-limit`。分批过程中请保持输入不变。

## 统计量和诊断

默认每链每参数一行。`--fields` 设置长 TSV 字段及顺序，嵌套字段用点号访问。`mean` 为均值，`sd` 为样本离散程度，`mcse` 为考虑时序相关的均值标准误。`variance` 是 `sd` 的平方。`min`、`max`、`q1`、`median`、`q3`、`cpd95`、`hpd50`、`hpd95` 分别给出极值、四分位数与区间。几何均值 `geometric_mean` 要求所有值严格为正。`cpd95` 为 2.5% 和 97.5% 分位数。HPD 在独立的排序缓冲上取指定个数的最短窗口，等宽取最先出现的一窗。

| 口径 | 方差 | p 分位数的排序位置，从 0 计 | HPD 窗口样本数 |
|---|---|---|---|
| Sophy | 分母 n−1，补偿求和 | (n−1)p 线性插值 | ceil(np) |
| X 和 Tracer | 分母 n−1 | ceil(np)−1 | round(np) |
| FX | 平方均值减均值平方 | floor(np) | floor((n−1)p)+1 |

X 和 Tracer 的常量列在原版中有零分位数、零区间及不可用的 ACT 等特殊值。X 还采用相对误差判断近常量。FX 的大偏移量可能使方差出现相消。请查阅 `warnings`，并用 `sophy` 检查原始数据。整数和分类列提供 `frequencies`、`mode`、`mode_frequency`、`mode_probability`、`unique`、`credible95`、`complement95`。按频率降序累加到覆盖至少 95%，同频时分类沿用初见顺序，整数按数值排序。

传统自协方差以 n−滞后 为分母。积分从零阶开始，每次加入相邻奇偶两阶之和的两倍，首个非正对终止。X 和 Tracer 使用小于 min(2000, n−1) 的滞后，FX 和 Sophy 使用小于 min(2000, n) 的滞后。`last_lag` 为实际纳入的最后一阶，`cutoff` 为首个拒绝对的偶数阶。`act` 以 `act_unit` 为单位，等间隔时单位是状态，不等距的 Delphy 输出以保留记录计。条件筛选和缺失会造成间断，传统指标仍按名义步长计算，结果同时提示这一点。

```sh
sophy analyse --compat beastx --short --std-err --ess --hpd \
  --marginal likelihood --seed 20261229 --format native run1.log
sophy analyse --compat beast2 --tag rate,height --oneline --format native run1.log run2.log
sophy trace run1.log run2.log --column rate --common-prefix --combined \
  --diagnostic-step 100000 --panel diagnostics --metric rhat \
  --panel-data convergence.tsv --pdf convergence.pdf
```

X 的边际选项按 `2 × (log likelihood 的样本方差 − 均值)` 求 AICM，并对 1000 组有放回重采样结果计算标准误。`--seed` 控制确定性重采样序列。FX 完整原生报告可加 `--prefix`。`--quiet` 关闭此模块的进度报告。

首链行的 `ess_sum` 汇总逐链传统 ESS。`--combined` 在各链采样步长相同时另加 `chain=0` 的传统拼接结果。`diagnostics` 保留独立链身份，至少需要两条链，每链至少 4 个有限样本。默认不截断不等长链。`--common-prefix` 明确选择各链烧入后等长的公共前缀，结果报告 `used`、`discarded` 和实际状态区间。分裂时保留每链首尾等长两半，奇数长度舍弃中间一项。

- `rhat_rank` 为秩归一化分裂 R̂，`rhat_folded` 对相对中位数的绝对偏差作同样处理，`rhat` 取两者较大值。
- `ess_bulk` 使用秩归一化序列。`ess_tail` 取 5% 下尾和 95% 上尾指示序列 ESS 的较小值。`mcse_mean` 使用原始均值 ESS 与样本标准差。不可估的项为 `null`，具体原因见 `reason`。
- `--diagnostic-step` 按原始状态间隔产生诊断序列。每次报告目标状态及各链实际达到的截止状态。`--metric` 可选 `ess`、`rhat`、`rhat_rank`、`rhat_folded`、`ess_bulk`、`ess_tail`、`ess_mean`、`mcse_mean`。
- 如需 `ess_per_hour`，同时传入按链排列的 `--runtime-seconds 7200,6900` 和 `--runtime-source`，说明怎样扣除重启及暂停。仅填写保留区间的实测持续时间。未提供时保持不可用。

## 图表、坐标和导出

```sh
sophy trace run1.log --column rate --column height --panel scatter \
  --style points --translucent --sample 200 --panel-data paired.tsv --svg paired.svg
sophy trace run1.log --column rate --panel acf --lags 100 \
  --panel-data acf.tsv --pdf acf.pdf
```

`--panel-data` 输出图层的完整数值表，含组别、坐标及可用的状态、计数、带宽、区间等信息。`--pdf` 导出嵌入文字的矢量 PDF，`--svg` 导出可编辑的 SVG。两者均可在无显示器服务器上生成。`--title` 设置标题，`--plot-font` 补充 TrueType 或 OpenType 字体。缺少字符会报告错误，中文可选择支持中文的字体。

| `--panel` | 参数类型与解读 |
|---|---|
| `estimates`、`interval` | 数值频率图或多参数区间图，分类用频率柱图。`--group-style interval` 使用最小值、95% HPD、均值、中位数及最大值 |
| `density`、`kde` | 对数值使用高斯核密度。density 默认按频率展示离散整数，加 --numeric-kde 可将整数作为数值绘制。`--bandwidth` 用参数自身单位。默认 h = 1.06 × min(sd, IQR / 1.34) × n⁻⁰·²，IQR 为零时用 sd。常量可手动指定正带宽。`--density-grid` 为 64 至 65536 的二次幂，默认 512，绘制点数可与卷积网格不同 |
| `histogram`、`bar` | 连续直方图的高度为组频数除以总数与组距，默认请求 100 组。Tracer 按坐标轴刻度选择实际组数。`--relative` 使密度或直方图最高点为 1。离散柱图显示原标签和概率 |
| `violin`、`box` | 小提琴图为镜像密度。Sophy 箱体取四分位数，须端取距箱体 1.5 倍四分位距内的最远实测值。Tracer 用 95% HPD 和全距 |
| `joint`、`scatter`、`bubble`、`group`、`correlation` | 两个连续变量用散点，两个离散变量用联合频率气泡，一离散一连续用分组分布，多个连续参数用相关矩阵。`--show-points` 叠加配对点。`--group-style` 可选 `box`、`violin`、`interval` |
| `trace` | 横轴按原始状态。`--display-burnin`、`--hide-burnin` 只改变图上烧入前缀的可见性，Tracer 默认显示。`--style line` 或 `points` 控制画法 |
| `acf` | 每一阶的协方差、相关系数及有效配对数。`--lags N` 控制展示上限，默认 1999，估计截断点仍由实际序列决定 |
| `diagnostics` | 配合 `--diagnostic-step` 和 `--metric` 查看随原始状态变化的指标 |

散点图可选 `--style cross`、`--style points`、`--translucent`。`--sample-only` 或 `--sample N` 减少显示点，`--preview-width N` 设置终端预览点数，N 至少为 4。仅显示抽样不会影响统计量或精确数据表。要改变统计样本请用烧入、`--thin` 或条件筛选。`--x-range MIN..MAX`、`--y-range MIN..MAX` 指定可见范围。`--group-by trace|file|both` 决定颜色分组。`--legend` 取 `none`、`top`、`top-right`、`right`、`bottom-right`、`bottom`、`bottom-left`、`left`、`top-left`。

分面与缩放只改变矢量图。用 `--plot-layout parameter` 按参数分面，同一参数的多链共享坐标。用 `--plot-layout layer` 单独绘制每层，或用 `--plot-layout overlay` 叠加相容图层。若量级不同，分面通常更便于比较。例如在同一份日志中比较三个频率参数，可执行

```sh
sophy trace --panel histogram --column frequencies1 --column frequencies2 \
  --column frequencies3 --burnin-percent 10 --plot-layout parameter \
  --legend top --pdf frequencies.pdf --svg frequencies.svg combine-chain.log
```

`--plot-layers 1,3` 只画第一、第三层，保留两层原有颜色。图层序号从 1 开始，顺序见结果的 `layers`。选定图层后，`--plot-x-ranges`、`--plot-y-ranges` 按画面从上到下给出各面的可见范围，如 `--plot-y-ranges 0..4000,0..3000`。每面需要一个范围。Trace 分面使用原始状态编号指定 X 轴范围。筛选图层和变更坐标不会改变 `--panel-data` 或统计表。

两条链各选择一个参数时，`--panel joint` 自动配对。多链多列的联合图生成按链和列区分的交叉矩阵。只在原始状态相同且成对有限时纳入统计，散点表的 `index`、`peer_index` 对应两份文件的原始行号。每格记录有效配对数。Sophy 使用标准 Pearson 系数，Tracer 1.7.2 额外乘以 (n−1)/n，因此其非退化对角线也会略小于 1。

Tracer 连续散点预览默认取两列较小的传统 ESS 向下取整并限制在 20 至 500 之间，最多使用实际配对数。`--full-points` 关闭此抽样。终端宽度仍限制显示点数，精确表始终保留全部配对点。

### 配色和字体

- 每个矢量图的数据矩形保持 1∶1。页边单独留出标题、轴标签和图例所需的空间。多面板各自保持正方形。单独指定 X 轴和 Y 轴范围不会改变这一比例。
- 交互图与矢量图共用内置的 `figure-style.json`。按文件着色的 Tracer 视图使用固定链号，勾选部分文件时不会重排颜色。若要在命令行重放，可传 `--plot-slots 2,7` 表示两个输入分别沿用链 2 和链 7 的颜色与线型。普通分组图仍由 `--group-by` 选择分组方式。仅绘制部分边际曲线时，可以用 `--plot-columns 9/12` 表示第一条曲线是完整选择中的第 9 条，整个选择共有 12 条。该选项仅用于取色和选择线型。
- PDF 和 SVG 采用 tidyplots 0.4.0 的白纸、黑色细轴和外向刻度。横轴标签优先水平显示，放不下时整组垂直排列。两至五组沿色板等距取色，例如两组取蓝色和朱红。默认六色为 `colors_discrete_friendly`，第 7 至 11 组接续 `colors_discrete_seaside`。依次为 `#0072b2 #56b4e9 #009e73 #f5c710 #e69f00 #d55e00 #8ecae6 #219ebc #023047 #ffb703 #fb8500`。更多分组在锚点之间插值并辅以线型，建议拆图查看。
- 气泡概率按图层最大值归一，使用`colors_continuous_mako` 的等距锚点 `#0b0405 #251729 #382a54 #413f80 #395d9c #357ba2 #3497a9 #3eb4ad #60ceac #a9e1bd #def5e5`。
- 相关矩阵固定在 −1 到 1，使用`colors_diverging_spectral` 的等距锚点 `#5b53a4 #3f77b5 #439bb5 #64c0a6 #8cd1a4 #b5e1a2 #daf09a #f1f9a9 #fefebd #feeda1 #fed683 #fdb768 #f99153 #f36b43 #df4e4b #c52c4b #a20643`。
- 内置 Noto Sans Regular 来自 Debian `fonts-noto-core 20201225-2`，文件 SHA-256 为 `89c3c497f618fdaa0b2d1e98fef93582f28c71debd2c4a8cdf41f190ced2909d`。[SIL OFL 1.1 许可](../crates/trace/assets/NotoSans-OFL.txt)随字体提供。额外字体由用户或本机提供。

## 人口史

以下示例使用合成输入。验证脚本的 `fixtures` 函数只生成已知参数和四个虚构叶的树。可在没有 Java 或 R 的环境中直接执行。

```sh
python3 -c 'from tools.trace_history import P, fixtures; fixtures(P("demo.log"), P("demo.trees"))'
sophy demography demo.log --model exponential --map n0=n0,rate=rate \
  --root-height rootHeight --max-height median --bins 100 --pdf exp.pdf
sophy demography demo.log --model skyline --trees demo.trees \
  --populations linearPop --groups bGroupSizes --change linear \
  --max-height 8 --format tsv --pdf skyline.pdf
sophy demography demo.log --model temporal --overlay constant,exponential,time-density \
  --density-column transition --age-of-youngest 2026-01-01 \
  --time-range 2018..2026 --max-height 8 --center median --solid-interval \
  --panel-data overlay.tsv --pdf overlay.pdf
sophy demography demo.log --model temporal --time-range 0..8 --bins 23 \
  --overlay '[{"model":"time-density","density-column":"transition"},{"model":"time-density","density-column":"transition2"}]'
```

最后一条命令对应桌面端两次 **Add Time Density**。需要重复同一模型或分别指定列时，给 `--overlay` 传入 JSON 数组，每个对象表示一条曲线。重复的名称按顺序加上 ` #2`、` #3` 等后缀。参数模型用 `map`，如 `{"model":"constant","map":"n0=n0"}`。Skyline 可指定 `groups`、`skyline-populations`、`change` 和 `growth-rate`。时间密度必须指定 `density-column`，可选 `absolute-dates`。字段值均为字符串，包括 `"true"` 和 `"false"`。数组中的曲线共享原始日志、筛选、时间网格和配对树，逐曲线的字段不应再作为全局选项提供。同一模型只用一次且共用映射时，仍可使用逗号分隔的简写。

`--model` 默认 `constant`，也可用逗号分隔多个模型。`--model temporal --overlay ...` 固定为同一时间轴，多链采用第一条链的网格。默认 100 个网格点，`--bins` 范围为 2 至 2000。每个后验样本单独求轨迹，逐格汇总 `count`、`mean`、`median`、`lower`、`upper`。没有样本贡献的格子保留空值。`--center mean` 可将默认中位线换成均值，`--solid-interval` 填充上下界之间的区域。

`--map` 指定模型中的参数角色。优先采用显式绑定，随后尝试不区分大小写的完整列名和后缀。若某个角色有多个可能的列，请显式指定并核对 JSON 中的实际映射。表达式可为列名、`exp(C)`、`log(C)`、`neg(C)` 或 `const:VALUE`。`n0` 是现时规模，`rate` 是每时间单位增长率，`doubling` 是倍增时间，等效增长率为 ln(2) 除以倍增时间。回溯高度 h 从 0 起算，指数模型为 N(h) = n0 × exp(−rate × h)。分时期模型在切换点连续。逻辑斯蒂参数 `shape` 表示 t50，科学模式要求 rate × t50 大于 ln(2)。

| 模型 | 角色，按选择器参数排列 |
|---|---|
| `constant` | n0 |
| `exponential` | n0, rate |
| `exponential-doubling` | n0, doubling |
| `logistic` | n0, rate, shape |
| `logistic-doubling` | n0, doubling, shape |
| `expansion` | n0, proportion, rate |
| `expansion-doubling` | n0, proportion, doubling |
| `constant-exponential` | n0, transition, rate |
| `constant-logistic` | n0, ancestral, rate, shape |
| `constant-exponential-constant-size` | n0, ancestral, transition, duration |
| `constant-exponential-constant-rate` | n0, rate, transition, duration |
| `exponential-exponential` | n0, rate, transition, ancestral-rate |
| `exponential-logistic` | n0, rate, shape, transition, logistic-rate |
| `boom-bust` | n0, rate, spike, spike-time |
| `two-epoch` | n0, rate, n2, rate2, transition。Sophy 用连续性确定第二期起始规模，忽略 n2 |
| `three-epoch` | n0, rate, rate2, rate3, transition, transition2 |

### 人口史图形

使用 `sophy demography --model skygrid --compat tracer --burnin-percent 10 --center median --solid-interval --pdf skygrid.pdf combine-chain.log` 复现桌面 Analysis 菜单中新建的 Tracer 方式。命令行的默认兼容模式仍是 Sophy。Tracer 方式使用日志节点，在对数尺度汇总并取指数，原生 Sophy 使用等距网格和逐样本截点。模型、时间范围和截点共同决定节点数量。

SkyGrid 对正值默认采用以 10 为底的纵轴。可用 `--population-scale linear` 或 `--population-scale log` 切换。非正值会使图形退回线性纵轴。用 `--center mean` 查看均值。默认分别绘制区间上下界，`--solid-interval` 填充二者之间的区域，`--hide-interval` 只保留中心线和根高标记。区间显示开关不改变输出表中的上下界。

### 时间与树配对

`--age-of-youngest` 默认为 0。`--direction auto` 在最年轻样本年龄大于 0 时选择历法轴，显示时间 = 最年轻样本时间 − h。`--direction backward` 使用回溯轴，显示时间 = h − 最年轻样本时间。`--direction calendar` 可强制使用历法轴。`--time-range MIN..MAX` 必须按显示坐标升序给出，日期可写作十进制年份或公历日期。

`--root-height NAME` 绑定相对根高。未给定时先识别 `rootHeight` 等列，必要时采用配对树从根到最新叶的路径长度。`--max-height` 可指定数值或 `lower`、`median`、`mean`、`upper`。上下限来自根高的 95% HPD。Sophy 默认上界，Tracer 通常默认下界，SkyGrid 取上界。Tracer 的常量根高可指定 `--max-height mean`。Delphy 的 `age(root)` 为历法年份，不能直接充当相对根高。分支长度、各时期长度和最年轻样本时间必须采用相符的单位。

- `skyline`、`skyride`、`lineages` 要求 `--trees a.trees,b.trees` 与输入链一一对应。按链号、重启段、原始状态配对，在去除烧入和筛选前检查完整输入。树名必须带原始状态，禁止仅按行号配对。默认 `--pairing strict` 遇缺失或错位时报错，显式 `--pairing intersect` 只使用交集并报告两边缺失数及首个冲突。重启链需明确按记录数或百分比烧入。
- Bayesian Skyline 用 `--groups` 指定按时间排列的正整数组大小，合计必须覆盖全部合并事件。`--change stepwise` 每组需要一个规模，`linear` 和 `exponential` 需要比组数多一个规模。`--growth-rate` 返回每段的对数规模之差除以时长。曲线上下界取逐格 2.5% 和 97.5% 分位数。
- GMRF Skyride 用 `--skyride-populations` 提供与合并事件一一对应的对数规模。SkyGrid 用 `--skygrid-populations` 提供至少两个对数规模，`--cutoff` 可为固定数值或列名，默认 `skygrid.cutOff`。Skyline 用 `--skyline-populations`。三者均支持简写 `--populations`，参数可为从 1 开始的数字后缀前缀或逗号分隔的列清单。
- `lineages` 逐格计算谱系数并计入异时采样。`time-density` 用 `--density-column` 指定时间观测列，默认按相对高度转换。Sophy 的 `--absolute-dates` 表示该列已是绝对日期。密度除以有效记录总数和组距，显示范围外的样本不重新分配质量。

兼容口径保留了部分原版特殊行为，例如 Tracer 的指数 Skyline 不产生有效网格值。请先读结果中的 `warnings` 和[验证记录说明](trace-validation.md)。完整对应关系见[功能表](trace-matrix.tsv)。
