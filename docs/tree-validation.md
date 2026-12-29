# 树分析的参照和验收方法

面向使用者的命令说明见 [后验树与拓扑诊断](tree-guide.md)。[上游入口清单](tree-discovery.tsv) 按版本和源文件行定位，[参数与用例矩阵](tree-matrix.tsv) 给出每个入口的默认值、Sophy 参数、输出及独立用例号。这里说明如何重建差异证据。测试驱动所用的 Java 和 Python 不参与生产计算。

## 参照边界

| 参照 | 源码固定点 | 验证入口 | 许可文件 |
|---|---|---|---|
| BEAST X 10.6.0 | [8691cf4](https://github.com/beast-dev/beast-mcmc/tree/8691cf47e94334cb0548aed45da269955d78422c/src/dr/app/tools/treeannotator) | 发行包 `dr.app.tools.treeannotator.TreeAnnotator`，含 Swing 对话框 | 项目根的 LGPL 2.1 文本，另见文件头和 NOTICE |
| BEAST.app 2.7.8 | [37c7cf0](https://github.com/CompEvol/BeastFX/tree/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/treeannotator) | 发行包 `beastfx.app.treeannotator.TreeAnnotator`，含 JavaFX 控件和服务 | `LICENSE.txt`，LGPL 2.1 |
| BEAST.base 2.7.8 | [a40b83d](https://github.com/CompEvol/beast2/tree/a40b83d4076119321e465b62df556afcd33385ff) | 与上述 FX 包配套的树解析和数据模型 | `COPYING`，LGPL 2.1 |
| Delphy 论文的树 ESS 程序 | [d070e71](https://github.com/broadinstitute/delphy-2026-paper-data/tree/d070e71c2ebc85cc6260f6b28b3597bac9c03086/tree_ess) | 原仓库 `calc-tree-ess`，逐条链调用 | 项目根 `LICENSE`，MIT，版权归 Broad Institute |

Sophy 的计算由 Rust 独立实现。参照工具只在本地差异测试时启动。FX 的发行 jar 与启动环境分别登记，测试使用附带 JavaFX 的 BEAST 2.7.7 启动环境和 launcher，实际 TreeAnnotator、服务、解析器来自指定的 2.7.8 发行包。`manifest.json` 保存运行时版本输出、jar、脚本及受测二进制的摘要。不得把启动器版本记成计算库版本。

## 重跑

以下命令从项目根执行。需要主工程已准备好的 `references` 目录。图形界面验证另用 JDK 的 `javac`、`xvfb-run`、Swing 和 JavaFX。每次运行使用新输出目录，旧目录保留用于差异追溯。

```sh
cargo test --locked -p sophy-tree
cargo clippy --locked -p sophy-tree --all-targets -- -D warnings
cargo build --locked --release -p sophy
python3 tools/tree_validation.py --sophy target/release/sophy \
  --references references --out reports/tree-run --gui
python3 tools/tree_reference.py references/delphy-tree-ess
python3 tools/tree_ess_compare.py --sophy target/release/sophy \
  --delphy references/delphy-tree-ess/target/release/calc-tree-ess \
  --out reports/tree-ess-run
```

`tree_reference.py` 只下载指定提交的 `tree_ess/src`、Cargo 清单和许可文本，对目录树与每个文件复核 Git 对象摘要。在项目专用目录内用锁定依赖构建。已有经核验的参考二进制可直接作为 `--delphy` 参数使用。

`tree_validation.py` 通过 `--only` 接受正则表达式，例如 `--only '^(X-CA|FX-LOW-SHORT)$'` 适合缩小复现范围。正式覆盖须运行完整集合。差异驱动在开始时检查上游入口清单、矩阵和测试程序之间的双向覆盖。每个入口都需给出实际默认值、CLI、TUI、前提、边界、输出和证据。每个用例都须至少映射一个入口。`cases.json` 记录包含以下内容。

- `id` 对应用例，`discovery_ids` 是入口清单中的关联编号。
- `inputs` 给出输入和独立目标、参考或版本文件，`input_sha256` 固定内容。`sophy_argv` 与 `argv` 均省去可执行程序名，保留输出参数。`output` 为主输出，`auxiliary` 为附加产物。退出或无输入这类上游界面动作没有数值重放命令。
- `reference` 和 `sophy` 各自记录实际命令、退出状态、超时标记、标准输出和标准错误。`comparison` 记录双方树摘要、叶和分支集合差异、字段计数、最大误差和首批差异。`retained` 和 `effective` 记录筛选与最终配置。
- `release_entry` 为 `DIRECT` 时，数值直接来自该上游入口。若为 `REPRODUCED_UPSTREAM_EXCEPTION`，程序必须先复现指定版本的原始错误，再使用明确记录的等价入口或独立枚举产生数值参照。`independent_release` 记录第二条命令及等价依据。这些情况不能计作该入口直接生成了树。
- `UNREGISTERED_RELEASE_SPELLING` 记录源代码或帮助中提到、实际参数表未注册的拼写。程序先断言原版拒绝该键，再用同版本实际开放的等价参数验证结果。它和原版计算异常分别计数。
- `REPRODUCED_RANDOM_SPLIT_TIE` 对应 X 的 HIPSTR 与 MrHIPSTR 原版平分行为。保留原始无种子调用，再用 `tools/tree_tie.java` 向同一发行包的 `MathUtils` 传入六个固定种子，其他参数不变。`seeded_releases` 保存全部进程记录，`observed_release_outcomes` 保存每次的拓扑和输出摘要。每次结果均要通过完整枚举核验。只有实际出现了两种并列最优解，且 Sophy 选中首项并与相应的原版树全字段一致时才通过。
- TUI 重放使用同一组输入和配置，所有主输出与附加输出改用新路径。应对照导出的原树、表、状态和字段，另存终端操作日志。原版图形驱动只负责上游验证。

矩阵中的相对证据根目录由运行者指定。例如将上游输出设为 `<bench>/tree-ref`，将终端重放设为 `<bench>/pty`。按 `case_ids` 分别查找 `tree-ref/cases.json` 的 `id` 和 `pty/<case_id>/case.json` 的 `status`。前者的 `reference.stdout` 与 `reference.stderr` 指向原版控件、日志及输出，`comparison` 保存实际比对。后者的 `outputs` 给出 `cli`、`core`、`tui` 各自文件名与摘要，非数值检查则见 `scope`。如需逐个检查，另有 `tree-ref/<case_id>/result.json` 和每项的原始日志。矩阵索引提供重放方式，只有实际产生的状态记录才能作为验收结果。

`tools/tree_gui.java` 启动实际发行包主类，读取真实控件默认值、候选列表和联动状态，再切换选项、触发文件选择与 Run 或 Quit。Swing 输入另走拖放路径。JavaFX 同时检查文本输入和实际打开、保存对话框。每例在独立的虚拟显示运行，禁止显示服务监听 TCP。完成依据包括控件动作、原版日志和独立语义比较。

## 独立核对

`tools/tree_compare.py` 自行分词，每份文件应用本地翻译表，用排序后的后代叶集匹配节点。严格检查叶和分支增减，再分开比较节点字段、入边字段、枝长、内部标签和缺失项。缺失和多余的分支分别保留叶集摘要。FX 采样祖先模式还逐一匹配精确零长的直接子叶及其父分支，避免浮点容差掩盖身份差异。单独调用比较器时用 `--sampled-ancestors` 打开这一检查。分类概率与对应类别一起排序。二维边界按片分组，消除重复闭合点，统一方向和起点后比逐点坐标。常规数值采用绝对误差不超过 `1e-10 × max(1, |参照值|)`，首批夹具按 `1e-12`。导出轮廓另按原版显示精度核查。二进制内部计算的分支支持度、离散计数和输入顺序不依赖格式化结果。

`tools/tree_ess_compare.py` 用四叶的三个二叉拓扑直接枚举每个分支集合和所有 RF 距离。逐条链检查总对数、距离直方图、每个滞后的配对数与平方和、方差、相关值、截断位置、ACT 和 ESS。先单独核验 Delphy，再检查完整跨链笛卡尔积、频率补零、矩阵各单元、参考距离轨迹及原状态到分支的映射。含单例、恒定拓扑、不同长度、互斥拓扑和同频不同顺序。对零方差或不足两棵样本，Delphy 会给出满样本 ESS，Sophy 明确给出退化原因。

`crates/tree/tests/properties.rs` 固定种子生成 1,000 组双链、各自翻译映射、烧入与抽稀。先独立构造后代集合、条件高度与共同祖先高度，再对照普通和低内存的全部字段。其余核心测试覆盖故意指纹碰撞、组内子拓扑变化、严格半数、原版采样祖先约束、固定拓扑冲突、跨分区父节点、临时空间不足及清理。低内存与并行路径使用同样的精度和保留样本。

### 四种拓扑的独立例子

`-OPT` 的 50 棵树包含四种候选。用 AB 表示后代恰好为 A、B 的分支。具有 AB 和 ABC 的树有 17 棵，具有 AB 和 ABD 的有 6 棵，具有 AB 和 CD 的有 5 棵，具有 AC 和 ACD 的有 22 棵。AB 的支持度为 0.56，ABC 为 0.34，AC 和 ACD 各为 0.44。根的支持度为 1。

- 乘积 `0.44 × 0.44 = 0.1936` 高于 `0.56 × 0.34 = 0.1904`。MCC 和 HIPSTR 应当选 AC、ACD。
- 求和 `1 + 0.56 + 0.34 = 1.90` 高于 `1 + 0.44 + 0.44 = 1.88`。MSCC 应当选 AB、ABC。MrHIPSTR 为保留多数分支 AB，也选后者。报告的分数另按实际对数可信度核对。
- `-OPT-REVERSE` 反转全部树，核对最优分支集合、第一次取到该值的原始序号和状态。`-NOVEL` 用六个叶、四棵树分别提供两个最优子树，完整最优树从未在同一条记录出现。

另有两棵树的 `-TIE` 和 `-REVERSE`。MCC 和 MSCC 以输入顺序解决平分。X 的 `BiClade` 通过 `HashSet` 遍历分裂，`FingerprintCladeKeys` 为叶分配运行时随机值。`HIPSTRTreeBuilder` 虽声明平分逻辑，实际只会在分数严格增加时更新选项。这使得完全相同的平分输入也可能有多种原版输出。用 10.6.0 发行包种子 1 和 2 可分别得到 AC、BD 与 AB、CD 两个最优组合。Sophy 对这种情况始终保留最先观察到的分裂，对正序和倒序分别核验。随机性属于上游行为，额外对照并不放宽分支匹配或数值阈值。

## 发行版差异与边界

| 入口 | 核验方式和处理 |
|---|---|
| X CLI 双烧入 | `X-BURN-BOTH-TREES`、`X-BURN-BOTH-STATES` 分别让树数和状态门槛更严格，核对原始索引、状态、最终保留数及全部输出字段 |
| X CLI `-limitCount` | 参数说明写 1，实际命令行从 0 初始化，GUI 也传 0。核对 `X-DEFAULT` 和 `X-LIMIT-COUNT-ZERO` 的最终设置 |
| X 未注册拼写 | 帮助示例的 `-tf` 对应实际 `-tt`，实现中的 `-limit` 对应 `-limitFrequency`，`-heights mrca` 对应 `-heights ca`。`-forceDiscrete` 的声明已注释，X 默认整数分类仍然启用 |
| X GUI 严格半数 | `X-GUI-HALF` 用 AB 与 CD、AC 与 BD 各一棵。X 以大于等于 0.5 收集共识候选，种子 1 时 `BiClade.getChildClades()` 返回空指针并中断。测试逐一枚举这四个互斥分支，核对每叶在两棵树上的完整路径，独立写出 `enumerated.tree` 作为严格多数的四叉树参照 |
| X CLI `-hpdIntervals` | 10.6.0 解析器声明该键后读取了另一个键，实际仍用 0.95。`X-HPD-CLI` 固定实际行为，`X-GUI-TREES` 与 `X-GUI-KDE` 验证显式多水平区间 |
| X CLI 的 `-kdeCount` 和 `-kdeLimit` | `AnnotateHeightsAction` 用前者判断曲线样本数下限，曲线为 101 点。后者用于未公开的 KDE 区间。按 9、10、11、99、100、101、199、200、201 分别核查。GUI 的曲线门槛是 200 |
| X 二维默认 | `X-2D-DEFAULT` 核查命令行常量 80 导致的省略，`X-2D` 显式指定 0.80 并检查多片轮廓 |
| X 可信度 | 原始报告所谓 1.0 的一行实际执行严格大于 1.0。`target_credibility` 分开保存原定义和恰等于 1 的计数 |
| X CA 并行 | 原版默认线程池对 `all.trees` 同样的五棵树可出现 `ConcurrentModificationException`，堆栈进入 `CladeSystem.collectCladeHeightsByClade`。用 `-type mcc -heights ca` 复现。命令行数值参照固定 `-threads 1`，保留默认和指定多线程的独立用例。`X-GUI-CA` 直接验证共同祖先入口。`X-GUI-KDE` 若在同一位置复现并发异常，保留异常日志，再逐棵验证 201 棵树的每个后代集合都一致、烧入后仍有 200 棵，以同一 GUI 和相同 HPD 设置的条件均值等价复核完整曲线。此时每次观察的条件高度都等于共同祖先高度 |
| X 两项距离 | 原版 Branch Score 遗漏部分排序后的末尾分支，Clade Height 使用哈希桶遍历找到的第一个包含分支。兼容模式保留该顺序语义，Sophy 科学模式取完整并集与真正的 MRCA。两套值独立断言 |
| FX 采样祖先 | `FX-SA-MIX` 和 `FX-NOSA-MIX` 使用同样三棵树，AB 分支上直接祖先依次为 A、B、A，高度为 1、1、3。启用识别时 A 的支持度为 2/3，条件均高为 2。关闭后合并同一叶集，支持度为 1，条件均高为 5/3。分别核对身份、分支、得分、均值和完整注释 |
| FX `-lowMem true` | `FX-LOW-SHORT` 用原始单行翻译表复现 `MemoryFriendlyTreeSet` 异常。随后保持所有树记录和编号映射不变，仅按分行形式提供翻译表，重新调用同一发行版 |
| FX GUI 输入校正 | `FX-GUI-NEGATIVE` 确认负百分比改为零。`FX-GUI-MALFORMED` 确认不可解析字符回到 10% 和 0.0。Sophy 明确输入对应的有效值，非法数值本身会被拒绝 |
| FX GUI 用户目标 | `FX-GUI-TARGET` 在原生文件选择器指定目标。`TAGui` 没有设置用户树服务读取的 `targetInput`，原版报告未指定目标。另一参照使用相同文件和 keep 定高调用 FX CLI |
| FX 服务与参数 | 布尔量显式跟 `true` 或 `false`。`-version_file` 后用 `-file` 划分输入列表。`--version-file` 只按 XML 中正确的服务类型和 provider 类名允许内置实现，不执行任意类 |

## 外部插件

[CompEvol CCD v1.1.0 的服务清单](https://github.com/CompEvol/CCD/blob/f2f7b8cfff7df639e80381e7b7da28562ca03bff/version.xml) 声明的最低 BEAST.base 和 BEAST.app 版本为 2.7.7。它独立于 2.7.8 的七个内置服务。此标签根目录没有单独的 LICENSE 文件，未复制或分发其代码。登记如下，`v0.0.1` 的边界测试要求明确拒绝，未宣称实现插件估计量。

| 独立任务 | 标识 | 上游 provider | 当前验收 | 实现前仍需核验 |
|---|---|---|---|---|
| TREE-EXT-CCD0 | CCD0 | `ccd.tools.CCD0PointEstimate` | 未装插件时选择失败，不能回退到 MCC | 需独立对照按分支频率扩展的 MAP 估计、罕见分支和未采样拓扑 |
| TREE-EXT-CCD1 | CCD1 | `ccd.tools.CCD1PointEstimate` | 未装插件时选择失败，不能回退到 MCC | 需独立对照分裂频率估计、并列处理和目标分数 |

[CCD 的提供者定义](https://github.com/CompEvol/CCD/tree/f2f7b8cfff7df639e80381e7b7da28562ca03bff/src/ccd/tools)还包括 `CCD2`、`CCD0Approx` 和 CCD 提供的 `HIPSTR`。`--services --include-plugins` 显式登记全部五个提供者的名称、状态与类名，选择器另检查完整服务描述。Sophy 的 HIPSTR 来源是 X 的公开方法，FX 兼容模式不将插件选择映射到 X。
