# Sophy v0.0.1 首批兼容性测试

**Sophy: scalable posterior analysis for Bayesian phylogenetics**  
Summaries of Phylogenies

这些小型合成输入用于尽早找出版本差异。七个日志文件检验统计量和烧入取整，三个树文件检验目标拓扑、节点高度和跨文件的叶标签映射。测试数据不含用户的研究样本。

## 如何使用

1. 以预期表每行作为一个参数化测试。所有路径相对于 inputs 目录。X 对应 BEAST X v10.6.0，FX 对应 BEAST.app v2.7.8 的版本更新提交。两个配置独立验证，输入来源和计算配置分别指定。
2. 在 Rust 核心库读取相同输入，再从 CLI 与 TUI 调用同一任务。先核对原始记录及节点后代集合，再核对数值。此包中计数、标识及端点应精确一致，树高与比例允许绝对误差 1e-12。
3. 正式发布前，用固定的原始发行包重跑完整命令并记录版本、参数和输出。单独验证 Tracer v1.7.2 的实际发布包。若程序与这里的局部计算有差异，先查输入识别、默认参数及输出精度，并记录结论。

## 统计量

读取 expected-statistics.tsv。取实数列 x，烧入 0 条，不抽稀。stats4 和 stats4-shuffled 的时序不同，中位数和 HPD 应相同。这个断言不适用于 ESS。stats20 是两种 95% HPD 算法给出相同端点的对照。

X 取第 ceil(n/2) 个次序统计量，95% 区间包含 round(0.95n) 个样本。FX 取第 floor(n/2)+1 个次序统计量，95% 区间包含 floor(0.95(n−1))+1 个样本。两者均取最短窗口，等宽时保留首个。这里的序号从 1 开始。

## 逐文件烧入

读取 expected-burnin.tsv。每个 burn 文件独立去掉 10%，不抽稀。首列为从 0 开始的原始状态，间隔为 1000。first_source_state 表示重编号前的第一条保留状态，可用数值列 x 乘以 1000 核实。X 四舍五入，FX 整数除法截尾。另可把 burn15 和 burn100 作为两个文件按顺序处理，逐文件核对 x 值序列与来源。

## 树的语义

先读 all.trees，然后按顺序读取 part1.trees 和 part2.trees。显式指定烧入 0、保留全部、MCC 拓扑和无支持度过滤。两条路径必须给出相同的五棵有根树。第二个分片交换了 Translate 编号与名称的对应关系。比较时按翻译后的名称识别后代集合，忽略兄弟分支左右顺序。

- expected-trees.tsv 含多数和少数拓扑的所有非叶分支。对注释后单棵代表树只检查 on_mcc = 1 的行。AB 表示后代集合 {A, B}，其余同理。
- 显式选用 MCC 时，目标拓扑为 ((A,B),(C,D))。这个拓扑出现三次，两条非平凡分支各获 3/5 支持。根高均为 5。分数并列时，此例只断言拓扑及汇总结果。
- AB 作为单系群出现时的节点高为 1、2、3，均值为 2。另两棵树中 A 和 B 的最近共同祖先是根。按所有树计算共同祖先平均高度为 (1+2+3+5+5)/5 = 3.2。两个模式分别运行。共同祖先高度改变时，分支支持度仍为 0.6。

## 证据与复核

日志两表来自 OpenJDK 21 中对上游排序、分位数、HPD 窗口和烧入取整代码片段的独立运行。测试程序直接从日志提取 x 或计数，跳过 Java 程序的文件解析和格式化。java-probe.txt 记录了运行结果。树表依据合成树的分支及高度独立计算。完整上游程序、Tracer 界面及性能尚未测试。

| 来源 | 对应代码 |
|---|---|
| X 统计 | [TraceDistribution](https://github.com/beast-dev/beast-mcmc/blob/v10.6.0/src/dr/inference/trace/TraceDistribution.java#L217-L239) 与 [DiscreteStatistics](https://github.com/beast-dev/beast-mcmc/blob/v10.6.0/src/dr/stats/DiscreteStatistics.java#L266-L335) |
| FX 统计 | [版本标记](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/version.xml) 与 [LogAnalyser](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/tools/LogAnalyser.java#L327-L343) |
| X 烧入 | [LogCombiner](https://github.com/beast-dev/beast-mcmc/blob/v10.6.0/src/dr/app/tools/logcombiner/LogCombiner.java#L474-L497) |
| FX 烧入 | [LogCombiner](https://github.com/CompEvol/BeastFX/blob/37c7cf073f2d64617cddca42f6897c65db6c2c19/src/beastfx/app/tools/LogCombiner.java#L143-L186) |

