# Sophy 0.0.1 的 JSON 契约

这里提供 [JSON Schema Draft 2020-12](https://json-schema.org/draft/2020-12/schema) 的本地模式。四份文件使用各自的 `urn:sophy:schema:名称:v1` 标识，所有引用都在单个文件内解析，校验无需联网。`v1` 指数据契约版本。软件版本、输入方言和统计兼容口径各自独立。

| 模式 | 每次校验的对象 |
|---|---|
| [request-v1](request-v1.schema.json) | 一份可重放的请求，含 `version` 和 `action` |
| [result-v1](result-v1.schema.json) | 一次命令的 JSON 主结果，监控按帧校验 |
| [progress-v1](progress-v1.schema.json) | 一条核心进度、CLI 阶段进度或任务结束事件 |
| [timings-v1](timings-v1.schema.json) | 启用 `--timings` 时的一条计时记录 |

## 从示例开始

在含有 `tests/fixtures/inputs` 的项目根目录运行下面的命令。示例只读取合成夹具，使用一个计算线程，标准输出为 JSON。将 `target/release/sophy` 换成实际可执行文件也可以。

```sh
target/release/sophy analyse --config docs/examples/analyse.json
target/release/sophy trace --config docs/examples/trace.json
target/release/sophy combine --config docs/examples/combine.json
target/release/sophy annotate --config docs/examples/annotate.json
target/release/sophy treetrace --config docs/examples/treetrace.json
target/release/sophy demography --config docs/examples/demography.json
target/release/sophy monitor --config docs/examples/monitor.json
```

| 配置 | 预期结果和定位字段 |
|---|---|
| [analyse](../examples/analyse.json) | BEAST X 按 `stats4.log` 的 4 个样本算出 `median=2` 和 `hpd95=[1,100]`。单链的 `diagnostics.rhat` 为空，`reason` 说明需要至少两条链 |
| [trace](../examples/trace.json) | 第一行的 `layers` 记录曲线分组和点数，`preview` 中有 10 点，最后一点为 `[9000,100]` |
| [combine](../examples/combine.json) | BEAST X 逐链丢弃 2 行和 10 行，保留 103 行。增加 `--compat beast2` 后保留 104 行 |
| [annotate](../examples/annotate.json) | `["A","B"]` 在 5 棵树中出现 3 次，条件平均高度 `mean=2`，共同祖先高度 `ca=3.2` |
| [treetrace](../examples/treetrace.json) | 5 棵树有 10 对。跨链的 6 对中，根树对称 RF 距离 0 和 4 各有 3 对 |
| [demography](../examples/demography.json) | `n0=x` 的常数模型产生 7 个时间点，各点的均值为 14.5，中位数为 5.5 |
| [monitor](../examples/monitor.json) | 两链分别有 10 和 20 行，诊断使用共同前缀各 10 行，`discarded=[0,10]`。每 5 个保留样本记录一次历史点 |

### 保存与重放

```sh
target/release/sophy analyse --config docs/examples/analyse.json --compat beast2 \
  --save-config effective.json --progress=json --timings
target/release/sophy analyse --config effective.json
```

上例的中位数变成 3，95% HPD 为 `[1,3]`。`--save-config` 写入覆盖后的请求，包括线程数、字节预算和临时目录。该文件没有内嵌原始数据。输入、输出和临时路径都从进程工作目录解析。请保留相同输入，重放有文件输出的任务时指定新的输出路径。已有结果受写入保护，生效配置文件本身也须使用新路径。监控可以另加 `--snapshot-config frozen.json`，用已读字节数与 SHA-256 固定每个输入的前缀。重放此文件会复查前缀。

## 请求字段与版本迁移

- 标准请求显式给出 `"version": 1` 和命令名。`inputs` 是有序路径数组，只有 `annotate` 开启 `services` 时可省略或为空。`-` 表示标准输入，最多一次，监控须使用文件。CLI 支持带默认字段的简写配置，交换与归档请使用完整的 v1 格式。
- 旧版 `"version": 0` 支持顶层 `"burnin_percent": 10`。读入时会将其迁移为 `"burnin": {"percent": 10}` 并升级到 v1。两种字段同时出现会被拒绝，即便 `burnin` 为 `null`。v0 应先经程序迁移并保存，再用 v1 模式校验。未知版本和未知顶层字段会被拒绝。
- `input_format` 控制读取方言，可选 `auto`、`delphy`、`beastx` 和 `beast2`。`compat` 控制分析口径，可选 `sophy`、`tracer`、`beastx` 和 `beast2`。`tracer` 适用于参数分析、轨迹、人口史和监控。
- `burnin` 可为 `null`，或在 `samples`、`percent`、`states` 中选择一个整数值。`null` 由命令和模式选择默认值。`states` 使用原始状态下界并保留边界。`chain_burnin` 的键为从 1 开始的十进制链编号，如 `{"2":{"samples":3}}`。BEAST X 的 `combine` 另支持字符串选项 `x-burnin-percent`，如 `"14.5"` 会先舍入成 15%，再按每条链的长度舍入丢弃行数。此时全局 `burnin` 需留空。链级设置优先于全局设置。`thin` 从 1 开始。目录展开、采样间隔和版本舍入规则详见[核心契约](../contracts.md)。
- `memory_limit`、`temp_limit` 使用整数字节数。`threads` 范围为 1 至 1024。`options` 的键去掉命令行前缀 `--` 并保留连字符。值均为**字符串**，例如 `{"preview":"true"}`、`{"bins":"7"}`。`columns` 仍为顶层字符串数组。

[options-v1.tsv](options-v1.tsv) 按命令给出选项名 `name`、占位符 `value` 和程序内帮助 `help`。空占位符表示布尔开关，非空占位符描述参数的书写形式。通用字段见请求模式。`analyse`、`trace`、`demography` 共用一套选项清单，两个树命令也共享清单。可用性还受动作、版本、输入列、模型和选项组合约束。比如 `matrix` 只用于 `treetrace` 分析。模式涵盖基本结构、部分互斥和依赖关系，具体表达式、展开后的链编号、磁盘权限、内存预算与输入一致性仍由程序校验。可在本地查询程序内清单。

```sh
printf '%s\n' '{"op":"catalog"}' | target/release/sophy worker --stdio
```

## 解读主结果

主结果沿用各命令的数组或对象结构。使用请求的 `action` 选择 `result-v1.schema.json#/$defs/命令名`，例如 `#/$defs/treetrace`。顶层 `anyOf` 接受七种动作的合法结果。`analyse` 和普通 `trace` 的统计行结构相同，不能只凭输出推断命令。下面的 Python 片段从本地模式选择某个动作，校验已读取的完整结果。

```python
import json
from pathlib import Path
from jsonschema import Draft202012Validator

def validate_result(action, value):
    schema = json.loads(Path("docs/schema/result-v1.schema.json").read_text(encoding="utf-8"))
    choices = schema.pop("anyOf")
    ref = {"$ref": f"#/$defs/{action}"}
    if ref not in choices:
        raise ValueError("unknown Sophy command")
    Draft202012Validator({**schema, **ref}).validate(value)
```

- `analyse` 和 `trace` 返回统计行数组。链编号从 1 开始，`combined=true` 的合并统计行用 0。`raw`、`removed`、`retained` 和 `count` 依次表示原始行数、烧入移除行数、选择后行数和该列有效值数。`first_index` 与 `last_index` 从 0 开始。`act_unit` 给出自相关时间单位。步长变化时请查看 `irregular`、`input_step` 和 `step_states`。`state_origin` 是轨迹图横坐标减去的原始状态基准。统计计算使用完整保留序列，`preview` 可缩减点数。
- `trace --workspace` 返回按参数和链排序的 `workspaceRows`。独立的 `trace --workspace-index` 返回 `workspaceIndex`，适合填充 Tracer 参数表和文件列表。这两种模式只支持 JSON。示例、算法和传输上限见[参数轨迹工作区](../trace-workspace.md)。
- `combine` 启用 `"preview":"true"` 且格式为 `json` 时返回逐链摘要。直接合并会写日志或树数据流。即使选择 `--format json` 也要显式启用预览才能把主输出当作 JSON 读取。
- `annotate` 通常按分支返回数组，`clade` 存后代标签。紧凑格式使用 `taxon` 或 `children` 和分支 `id`。`height` 和 `length` 在不属于目标树的分支上可为空。`attributes` 和 `edge_attributes` 按输入属性名扩展。`treetrace` 返回一个对象，`chains` 记录链内诊断，`between` 记录链间计数，`clades` 记录分支频率。两个树命令的服务查询返回服务类型、名称、实现名组成的三元组数组。
- `demography` 每条链、每个模型分别报告时间网格、单位、输入映射和 `points`。常规网格的空点没有均值和分位数。`time-density` 用 `mean` 表示概率密度，空区间的密度为 0，`median`、`lower` 和 `upper` 均为 `null`。
- `monitor` 每帧含 `chains`、`parameters` 和 `cutoffs`。使用 `--follow` 时按换行分帧，每行独立校验。`generation` 标记帧次序。`observed_seconds` 是当前监控进程的已运行时间。`elapsed_seconds` 是用户给出的保留样本时长，缺失时 `ess_per_hour` 为空。跟踪输入异常请检查单链 `status`、`error` 和 `pairing`。指定 `--curve-points N` 时，选择末状态最大的保留链，从其中抽取最多 N 个实际诊断截止状态，包含最后的保留状态。每个截止点使用相应完整前缀。N 的范围为 1 到 512，与 `--curve-every` 互斥。

### Tracer 工作区和参数表

以下两条命令使用相同的选择条件，分别读取参数表和图形。第一条每批只投影一列，第二条同时查看两列在指定原始状态区间内的轨迹。

```sh
target/release/sophy trace --workspace-index --column-batch 1 --threads 1 \
  --burnin-samples 0 --column theta --column flat docs/examples/missing.tsv
target/release/sophy trace --workspace --workspace-columns --threads 1 \
  --burnin-samples 0 --column theta --column flat --workspace-range 0..60 docs/examples/missing.tsv
```

- `--workspace-index` 每列返回一条记录。未指定列时沿用第一条链的表头顺序。每条记录的 `chains` 按输入顺序给出 `chain`、`raw_count`、十进制字符串 `raw_last_state`、生效的 `burnin`、`removed` 和 `retained`。每链和每列均有 `count`、`mean`、`median`、`sd`、`mcse`、`hpd95`、`ess`、`ess_reason`。只有列级附上 `ess_method`。
- `--workspace` 要求显式选择一列。加 `--workspace-columns` 后可重复给出一至八个不同的 `--column`。结果先按列的请求顺序排列，同一列再按链号排列。每列的 `chain=1` 行含 `workspace.summary`、`diagnostics` 和 `ess_sum`，其余链只返回各自结果。单列可以选择 `--panel density` 导出密度图。多列图形文件用普通 `trace` 面板导出。
- `--workspace-range START..END` 接受带符号的原始整数状态，包含两端，可以只查看一个状态，如 `--workspace-range 5000..5000`。它只限制 `burnin_segments` 和 `segments` 的取点范围。全域 `state_min`、`state_max`，保留样本、密度和统计量保持不变。状态字符串可超过 JavaScript 安全整数范围，接收方应按原值保存。
- 工作区的 `workspace.summary` 与索引的列级统计使用同一批有效样本。合并均值、中位数、样本标准差和 HPD 使用全部有效观测值。独立链的均值 MCSE 按各链有效样本量占比加权，取加权误差平方和的平方根。经典 ESS 按链相加。链级指标不可用时请保留空值，查看 `ess_reason` 和工作区警告。跨链诊断使用范围见 `diagnostics.state_ranges`。

### 绘图预览和分批请求

```sh
target/release/sophy trace --panel density --column x --pool-marginals --threads 1 \
  --burnin-samples 0 tests/fixtures/inputs/stats10.log tests/fixtures/inputs/stats20.log
target/release/sophy trace --panel trace --column x --plot-slots 2,7 --threads 1 \
  --burnin-samples 0 tests/fixtures/inputs/stats10.log tests/fixtures/inputs/stats20.log
```

第一条命令保留两条链的统计行，追加 `chain=0` 的合并行。图层只绘制 30 个样本的合并分布。`--pool-marginals` 支持 `density`、`kde`、`histogram`、`box`、`violin`、`interval` 和 `estimates`。这种合并不假定跨链存在统一时间顺序，合并数值行的 ACT、ESS、MCSE 均为 `null` 并附警告。需要各链 ESS 之和时使用工作区或参数索引。

第二条命令让两个文件保持原链 2 和链 7 的图例、颜色与线型。数据行的 `chain` 仍为 1 和 2。`--plot-slots` 按输入顺序提供互不重复的正整数，每文件一个。边际图按参数分批时可用 `--plot-columns START/TOTAL` 保持全选时的图层配色，例如第 9 至 11 列写作 `--plot-columns 9/11`，并显式传入这三列。起点从 1 开始，不能超出总列数。`--numeric-kde` 在 `density` 面板将整数参数绘成数值密度曲线，保留整型推断、频数表和全部统计量。

普通轨迹面板首行的 `layers` 列出所有图层，包括原始点数和 `x_labels`、`y_labels`。`preview` 最多包含前 64 个图层，超过上限时 `preview_omitted_layers` 给出省略数量。每个预览的 `paint` 提供十六进制 `color`、线型 `dash` 和透明度 `alpha`，并与正式矢量图共用配色。普通曲线的 `points` 使用 `[x,y]`，`cells` 为 `null`。矩阵和气泡图的 `cells` 与预览点一一对应，每项为填充色和文字颜色组成的二元数组。

| 图层 | `points` 中的一个点 | 索引与缺失值 |
|---|---|---|
| `correlation` | `[index, r]` | `index = 行号 × 列数 + 列号`。从 0 开始。常量或缺少成对观测值可使 `r` 为 `null`，应显示为不可用 |
| `bubble` | `[index, probability]` | `index = x 序号 × y 标签数 + y 序号`。概率为 0 表示该组合未出现 |

### 空值与精度

JSON 禁用 `NaN`、`Infinity` 等非标准字面量。离线日志的 `missing_reasons` 仅在 `missing>0` 时出现，分别统计 `absent`、`nan`、`negative_infinity`、`positive_infinity`。全缺失列的 `count=0` 且 `warnings` 包含 `no finite observations`。分类统计行可以省略数值指标。常量列与样本不足时，检查 `warnings`、`diagnostics.reason` 或树链的 `reason`。遇到空值或省略字段时应保留其语义。可用下面的合成数据复核四种缺失原因与严格拒绝路径。

```sh
target/release/sophy analyse --format json --burnin-samples 0 docs/examples/missing.tsv
target/release/sophy analyse --format json --burnin-samples 0 --missing error docs/examples/missing.tsv
```

第二条命令预期退出码为 3。流式监控要求选中列均为有限数值。若状态超过 64 位整数表示范围，离线轨迹统计的状态字段可用十进制字符串表示。树、人口史与监控也可能直接返回大整数。请用无损整数解析器处理状态值，避免 JavaScript 双精度数在 `2^53` 以上丢失相邻状态之间的区别。

## 进度、异常与验证

`--progress=json` 将阶段信息逐行写入标准错误。核心事件包含 `stage`、`done` 和 `total`，未知总量为 `null`。CLI 扩展字段 `unit` 表示计数单位，`elapsed_s` 以秒为单位。每个阶段可以有自己的总量，任务结束事件的 `unit` 为 `tasks`。`--timings` 会额外写出 `success` 和 `timings_ns`，后者是事件名与单调时钟相对纳秒的二元组数组。早期参数错误可能没有进度事件。错误诊断文本也会出现在标准错误，请与结构化行分开读取。不要仅凭收到最后一条进度就接受可能不完整的管道结果。

| 退出码 | 含义 |
|---|---|
| 0 | 成功 |
| 2 | 命令行、配置或请求参数错误 |
| 3 | 输入、输出或其他运行错误 |
| 4 | 资源限制 |
| 5 | 计算或数值错误 |
| 130 | 取消 |

检查工具需要 Python 3.10 及以上版本和支持 Draft 2020-12 的 `jsonschema`。使用新目录或空目录保留证据。

```sh
python3 tools/check_schemas.py --exe target/release/sophy --out reports/evidence/schema
```

检查程序会核对模式、实际选项表、全部示例、配置迁移、CLI 覆盖、冻结快照、工作区及其索引的一致性、监控截止范围、异常退出、缺失原因和多个刻意破坏的结果。额外的合成日志覆盖超大整数状态、精确缩放、局部极值、多参数分页、合并分布、整型 KDE、矢量图配色、相关矩阵空值和气泡图的零概率。每次重放比较完整 JSON，只忽略监控的 `observed_seconds`。`summary.json` 保存输入与程序 SHA-256、逐命令参数、退出码、输出摘要和各项计数。进度事件数可能受调度影响。模式只约束结构与可表达的局部条件，不能单独证明统计值、计数总和、拓扑对应关系或数值精度正确。
