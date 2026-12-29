# 日志和后验树的读取与合并

`sophy combine` 一次处理同一种文件。日志和树分别合并。若后续需要把它们配对，请先保留原始状态或导出两个来源映射表。两类文件的输出行号没有配对含义。

## 先预览，再写入

以下命令在项目根执行，假设已将 `target/release` 加入 PATH。示例输出放在当前目录，已有目标会被拒绝。

```sh
sophy combine --preview --burnin-percent 10 \
  tests/fixtures/inputs/burn15.log tests/fixtures/inputs/burn100.log

sophy combine --chain-burnin 1:percent:10 --chain-burnin 2:samples:20 \
  --renumber --audit selected.tsv -o merged.log.gz \
  tests/fixtures/inputs/burn15.log tests/fixtures/inputs/burn100.log

sophy combine --trees --burnin-percent 0 --renumber --mapping origins.tsv \
  -o merged.trees tests/fixtures/inputs/part1.trees tests/fixtures/inputs/part2.trees

sophy combine --lossless -o copy.log tests/fixtures/inputs/burn15.log
sophy combine --burnin-samples 0 --resample 3000 --resample-start 1000 \
  - < tests/fixtures/inputs/burn15.log
```

- 默认输出原生日志或 NEXUS 树。未指定 `-o` 时数据写标准输出，进度与错误发往标准错误。管道中途报错时，调用者要丢弃已经收到的部分结果。
- 输入自动识别 gzip。输出文件后缀为 `.gz` 时压缩。`--lossless` 校验单个文件并复制解压后的原始字节，包括 BOM、换行形式与末行状态。它要求没有筛选、重编号、格式转换或列选择。与 `--preview` 同用时，只校验并报告完整输入的统计信息。
- `--preview` 输出 JSON。`--format tsv` 可改为简表。每链可见输入、烧入、抽稀、保留数量，首末状态与输出编号，分段数、间隔变化及警告。JSON 还记录采用的烧入规则和锚点。预览仍验证完整输入。正式导出在全部链均无保留记录时拒绝提交。
- 两种预览格式的 `source_width` 为原始列数或叶数，`width` 为输出列数或叶数。`order` 按输出次序列出对应的本链原始下标，从零开始。日志包含状态列。树使用本链 Taxlabels 或首次翻译表的标签次序，若两者均无则按首次读到的叶次序，表中翻译代码可在块间变化。例如输出需要 A、B、C，输入标签按 B、C、A 排列时，映射为 `[2,0,1]`。已确认的 Delphy 日志在 `delphy_columns` 中按输出列序注明字段含义。
- `--mapping PATH` 只列保留样本。`--audit PATH` 还列出烧入与抽稀丢弃的样本，两者互斥。命令行显式指定这两种文件之一时，预览也会写出该文件。字段 `output` 与 `index` 从 0 编号，分别表示全局输出和本链输入序号。`chain` 与 `segment` 从 1 编号。`state` 和 `output_state` 分别为原始及输出状态。`byte` 是文件解压后从 0 开始的记录偏移。`reason` 取 `kept`、`burnin` 或 `thin`。
- `sophy tui --action combine` 打开交互入口。`i` 新增输入，`f` 进入 Settings 设置 `compat`、`chain-burnin`、`preview` 等。`chain-burnin` 用逗号分隔，例如 `1:percent:10,2:samples:20`。`r` 运行，`o` 选择路径，`x` 导出，`!` 查看命令，`e` 保存重放配置。

## 文件选择与校验

位置参数从左到右决定链号。`--discover DIR` 按排序后的路径查找 `chain.log`，同时指定 `--trees` 可查找 `chain.trees`。目录遍历不跟随子目录符号链接。粒子模式接受一个文件名，按数值次序查找 `particle0` 到 `particleN-1`，缺失任意目录或源文件就报错。

```sh
sophy combine --discover --preview run-directory
sophy combine --trees --discover --preview run-directory
sophy combine --compat beast2 --particle-dir run-directory --particles 4 \
  --renumber chain.log -o particles.log
```

日志第一列须为 `state` 或 `Sample`，大小写不限。支持制表符、逗号、分号或空白分隔，支持带引号的单元、UTF-8 BOM、CRLF、注释和完全相同的重复表头。状态以带符号 128 位整数解析，可使用精确表示整数的科学计数法。非整数、溢出和矛盾步长有定位错误。普通日志发生回退、重复或步长变化时，默认拒绝合并。`--split-restarts` 需要同时指定 `--renumber` 或 `--renumber-step`，并在映射表记录新的分段。

第一份日志给出输出列序。其余输入按名称重排。空表头、重名、缺列、不同类型、冲突的单位声明以及混合普通日志与 Delphy 语义均报错。`--column` 可重复指定参数，状态列始终保留。`--categorical group,site` 允许列内同时使用数字和文字标签。空单元、`NA`、`N/A`、`null`、`?` 和 `.` 作为未定类型的缺失标记保留。

若日志在表头前声明单位，`# units: years` 表示整表采用同一个声明。逐列填写时用 `# units` 后接制表符，再按文件中的列序填写单位，仍以制表符分隔。状态列的单位可以统一省略。Sophy 按参数名核对各链单位，重排列或只导出部分列时同步调整单位行。例如下表只导出 `rate` 后，单位行保留 `steps` 和 `per-year`。没有声明时无法从数字推断单位，输入者需要确认各链一致。

```text
# units	steps	years	per-year
state	height	rate
0	25	0.005
1000	26	0.004
```

树解析器按词法状态跨行识别分号。注释和引号内允许出现分号与逗号。支持多块 NEXUS、Taxlabels、Translate、双单引号转义、嵌套注释、数组和裸 Newick。显式无根标记、重复叶或缺叶报错。按来源解释翻译表，再对齐到首文件标签。未修改的节点与边注释按原始位置复制。没有显式状态的树可以按输入次序处理，配对接口会拒绝它们。

静态日志接受最后一条语法完整但没有换行的数据。动态日志仅在换行出现后提交一条记录。静态树要求每条有分号且 NEXUS 块已关闭。跟随模式只提交完整的树语句。只读快照可用 `newick::Decoder::finish_snapshot` 判断最后一个 trees 块是否缺少 End，未闭合引号、注释或半棵树始终单独报错。

## 烧入、抽稀和编号

每链先应用 `--chain-burnin` 覆盖或全局烧入，接着抽稀，最后按输入顺序写出并按需重新编号。全局只选 `--burnin-states S`、`--burnin-samples N`、`--burnin-percent P` 中的一种。状态阈值保留等于 S 的记录，样本数表示从链首移去的条数。百分比的分母为本链总记录数。15 条和 100 条分别去掉 10% 时，X 共保留 103 条，FX 与 Sophy 共保留 104 条。

| 模式 | 默认烧入 | 百分比舍入 | 按状态重采样 | 默认输出状态 |
|---|---|---|---|---|
| `sophy` | 10% | 向下 | 每链首个过烧入状态，可用 `--resample-start` 指定绝对起点 | 单文件保持状态，多文件从零开始按间隔衔接 |
| `beastx` | 0 条 | 逐链 Java Math.round | 每链首个过烧入状态，间隔必须是首个正状态的整数倍 | 从零开始，链内按原差值，跨链按间隔衔接 |
| `beast2` | 10% | 向下 | 原状态对间隔取模，以 0 为锚点 | 从零开始，采用推断或指定的间隔 |

`--thin N` 从烧入后的第一条起每 N 条取一条，`--thin-offset K` 可先跳过 K 条。`--resample S` 以状态为单位。`--include-every N` 在 FX 中复现原版状态周期规则，在其余模式中按条数取样。三种抽稀设置互斥。若同时要求保留原始状态和重编号，任务会拒绝执行。`--keep-states` 要求各链的保留状态严格递增、不重叠。`--renumber` 自零起逐条加一，`--renumber-step S` 改用指定的正间隔。无法可靠推断的单样本链或不同间隔可选择显式重编号。

Sophy 默认跨链衔接采用抽稀后的间隔。原始间隔为 6 时，按条每 2 条保留 1 条，间隔为 12。若改为按状态每 9 步取样，满足原始网格和指定周期的相邻状态相差 18，即 6 和 9 的最小公倍数。两种筛选后的多链结果都可作为等距日志读回。使用 `--keep-states` 时链间的原始空档会保留下来，等距分析应先按原链分开处理。

## 大文件和内存

按状态阈值或记录数烧入时，解析器可以边读边写。按百分比烧入需要先统计每条链的总记录数，再应用筛选规则。进度阶段 `index records` 和 `combine records` 均按已处理的输入记录计，包含最终被烧入或抽稀的样本。程序在两次读取之间和提交前检查文件身份、大小及修改时间。正在追加的输入请通过监控功能导出固定截止点的快照。

对于多条链的百分比烧入，程序在资源允许时并行检查各文件，再按输入次序写入。如果初次扫描已逐字段确认日志为普通数值 TSV，第二遍可以直接复制无需修改的值。若每棵树都已完全解析、标签按标准编号并且各链名称次序相同，第二遍可按保留的语句位置读取。位置索引总预算上限为 8 MiB。遇到非标准格式、需要数值变换、超出索引预算等情况时，按流式路径解析。单条日志或一棵完整的树仍需放入可用工作内存。

## 两个原版的差异

Sophy 的 `--compat` 独立于 `--input-format`。兼容选项使用 `sophy combine --compat beastx` 或 `sophy combine --compat beast2`。输出文件统一通过 `-o` 指定。完整参数和原版图形界面路径见 [入口矩阵](io-matrix.tsv)，对应的源码提交和位置见 [发现清单](io-discovery.tsv)。

- BEAST X 10.6.0 的 `-b` 以状态计，`-bt` 以条数计。`-bp 14.5` 对应 `--x-burnin-percent 14.5`，先将百分比舍入到 15，再按各链记录数舍入。`-t`、`-d`、`-r`、`-s`、`-n` 分别表示树、十进制、状态抽稀、缩放和重编号。
- X 的 `-scale F` 只处理指定列中带小数点的数字。`clock.rate` 和 `skyline.popSize` 前缀列除以 F，`treeModel.rootHeight` 乘以 F。与 `-decimal` 同时给出时，其他列也保持原拼写。原版没有把 `-scale` 应用于树枝长。`-trees -strip` 去掉节点和边属性，等号前的树级属性仍保留。Sophy 原生模式另支持缩放树枝长，日志还识别 `rootHeight`、`TreeHeight`、`treeLength`、`clockRate` 和 `meanRate`。
- BEAST.app 2.7.8 的 `-b` 是整数百分比，`-n` 指粒子数，无 `-dir` 时该值被忽略。一个 `-log` 可给多个文件，也可重复 `-log`。`-decimal` 改日志单元格式，树中数值拼写保持原样。
- FX 的 `-includeEvery 2` 会先保留首条，再根据第一对过烧入状态推断周期。若原始状态为 1000、2000、3000、4000，则保留来源状态 1000、2000、4000。与 `-renumber` 同时指定会阻止周期初始化。这一组合不会按条数抽稀。要得到稳定的按条数抽稀，可用 `--thin 2 --renumber`。
- FX 原版图形界面的 Renumber output states 被勾选时仍沿用推断间隔。专用 `--fx-gui-renumber` 复现此行为，`--renumber` 请求单位步长。
- 两版原程序的原样树合并路径都可能把第一份翻译表套用到其他分片。Sophy 分别解析每个文件并按标签重编码。粒子目录对照中，FX 会在写完文件后再次尝试输出并抛出异常。测试记录单列这个异常。

## Delphy 的日志和树

固定参照为 Delphy 提交 `806e4fdc98e044217a001d3bc8c70bbd28538146` 的 `core/beasty_output.cpp` 与 `core/dates.cpp`。自动识别要求日志含 `numMuts` 和 `likelihood_really_logG`。强制 `--input-format delphy` 会校验这两个字段。原始列名保留，未知附加列不推断日历原点。

| 字段 | 含义与读取方式 |
|---|---|
| `state` 或 `Sample` | MCMC 原始状态，按整数解析 |
| `numMuts` | 计数 |
| `likelihood_really_logG`、`treeLikelihood_really_logG` | Delphy 的 logG，不能解释成标准 BEAST 似然 |
| `posterior_for_Delphy`、`prior_for_Delphy` | 保留 Delphy 口径 |
| `rootHeight`、`treeModel.rootHeight`、`TreeHeight` | 本次抽样中最晚叶的线性年份减去根的线性年份 |
| `age(root)`、Sample 表中的 `height(叶)` | 日历年份 |
| state 表中的 `age(叶)` | 相对于本次最晚叶的线性年差 |
| `treeLength`、枝长及边上 mutations 时间 | 经过的天数除以 365，突变时间从父节点起算 |
| `clock.rate`、`clockRate`、`meanRate`、分组时钟与增长率 | 每年速率 |
| `exponential.popSize`、`ePopSize` | 输出按年计 |
| `skygrid.logPopSize*`、`skygrid.cutOff` | 前者为按年计的对数规模，后者为年数。保留已输出的网格次序、`skygrid.isloglinear` 和 `skygrid.precision` |

源码中的第 0 天为 2020-01-01。线性年份先向下取整到整天，再按所在年实际天数计算年内比例。因此从第 0 天到第 366 天，线性年份差为 1，树枝长为 366 / 365。端点日期不确定时，以该条记录对应的实际抽样端点为准。Sophy 不会强行消除这两种计时方法之间的差异。

本地扩展日志存在严格递增而间隔交替的状态。已识别 Delphy 表头时按原始序号保留这些记录，预览的 `interval_changes` 和警告说明变化。重复或回退仍产生分段。日志与树通过 `(chain, segment, state)` 匹配，同键冲突报错。匹配数除以两侧各自总数可分别得到覆盖率。首个缺树或缺日志的键用于定位。不要对两个不同记录频率的文件先独立重编号再配对。

## 验证与重放

[入口和异常核查](io-boundaries.md) 说明上游差异、启用条件，以及在离线环境中运行完整矩阵和极值测试的方法。

```sh
cargo test --locked --offline -p sophy-io
cargo clippy --locked --offline -p sophy-io --all-targets --no-deps -- -D warnings
python3 tools/io_compare.py --case X-percent10005 --case FX-every
python3 tools/io_compare.py --scope gui
```

对照脚本使用项目 `references/` 中已固定的原版发行包和 JDK，图形操作在独立 Xvfb 实例内进行。省略筛选执行全部用例。每次写入新目录，记录二进制摘要、原始参数、标准流摘要、来源映射、独立解析检查和原版回读。单例 JSON 中的 `sophy_argv` 可用于重放，标准输入来源另见 `sophy_stdin`。取消、帮助、拒绝损坏输入和原版缺陷各用对应断言，不作为普通的数值一致案例。

在有既有本地输出的开发机上，还可以执行下面的匿名核查。它只读取约定数据根下已存在的 `chain.log` 和 `chain.trees`，不执行采样。每对按原始字节截止点生成项目内隔离副本，先验证已提交的树语句。若仅缺少 End，只给临时静态副本补写。原始副本还用于核对监控配对。读回逐列比较数值，逐棵比较后代集合、枝长、节点与边注释。报告使用链编号、计数、截止点和摘要值，不保留样本名、用户路径或原始数据。

```sh
cargo build -p sophy-io --example audit_inputs --locked --offline --release
python3 tools/io_audit.py
```
