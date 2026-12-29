# 上游入口证据复核

`tools/entry_evidence.py` 核对 Tracer、BEAST X 与 BEAST.app 两版 LogAnalyser、LogCombiner 和 TreeAnnotator 的入口。逐项追溯原版、Rust 核心、CLI 与真实终端。独立的启动界面、工程测试、初始 97 项、真实数据及正式基准由总验收另外计数。

## 运行

应先完成同一候选版本的原版驱动、命令重放及真实终端测试。使用 Python 3.10 或更新版本。脚本只读取本机保存的上游输出，不会重新启动 Java 或提交基准。

```sh
python3 tools/entry_evidence.py --root reports/evidence/oracles \
  --reports reports --negative-controls
```

`--source` 指向含 `docs`、`specs`、`references`、原始运行目录和候选二进制的项目根。省略时使用当前目录。`--root` 相对于 `--source`，`--reports` 相对于当前工作目录。跨工作树检查应选择自己的输出目录。若原可执行文件已经迁移，重复使用 `--binary REL_PATH` 指向保留副本。只有与运行时记录的 SHA256 完全相同的副本可以作为构建证据。入口记录沿用实测提交，不会用当前检出版本重新标记先前结果。

主目录中的 `upstream-runtime.json`、`upstream.lock.tsv`、`build.json` 和 `commands` 标识测试环境、实际类库、构建及命令。每个子目录应来自同一轮验收。

| 目录或文件 | 检查内容 |
|---|---|
| `trace-ref` | 发行包启动、选项别名和拒绝条件、未舍入 Java 对照值、界面状态、底层图形坐标 |
| `trace-replay` | 对照轨迹入口矩阵，确认请求、选项与实际 CLI 输出 |
| `history` | 逐点核对人口史时间、均值、中位数、上下界以及不可用值，另查图层、导出和独立窗口 |
| `io`、`inventory.json`、`decimal` | 解析器和控件、原始记录映射、类别和树后代、版本原生序列化、原软件回读、无效输入阻断 |
| `tree-ref` | 目标树、保留样本、分支与属性、祖先、轮廓、种子并列项、原版异常及其独立替代依据 |
| `pty` | 真实按键、画面、终端恢复、各端输入和所有输出、PDF 页数和渲染指纹 |

`ess-ref`、`real.json` 与 `io-audit` 覆盖增强功能及实际资料核验。其结果不进入这份按上游入口编号的计数。

## 判读

1. `discovery.tsv` 合并三份版本清单，检查七组引用、唯一编号、菜单名和代码位置。`entries.tsv` 附带前置条件、默认值、输出契约、界面路径、用例、状态和证据哈希。取其 `id`、`status`、`commit`、`evidence`、`sha256` 五列即可按编号并入总表。
2. `evidence/entry/<ID>.json` 的 `drivers` 保存可复跑的整套命令及标准流摘要。`oracles` 指向对应版本的一手结果、比较方法和原始行号。图表或人口史的原版差异测试有独立参数，`replay` 列出矩阵实际调用。只有显式匹配的网格才标注 `matching_grids`。Rust 测试名用于定位补充代码，不代替原版观测。
3. `hosts` 保存实际终端按键、画面摘要、请求和导出。`oracle_to_hosts` 将复验程序产生的候选输出与三端一一对应。三端的每个主输出和附加输出字节相等。X 短表在首列写绝对文件名，CLI 对照日志将项目根替换为点号。脚本只在连接这两类记录时做同样的首列替换，三端原始导出仍逐字节核对。
4. `identical_exports` 计入成功写出的三端结果。`rejected_all_hosts` 要求三端均拒绝且没有残留文件。`pre_request_guard` 表示 CLI 在构造请求前拒绝，TUI 空输入防护另查。`interface_only` 记录帮助、关闭、禁用控件等无数值结果的操作。后两种情况均不宣称运行了数值核心。
5. `unreachable.tsv` 合并 [Tracer 限定项](trace-unreachable.tsv) 和 [补充清单](entry-unreachable.tsv)。某些行为只涉及一个拼写、旧控件或平台专属操作。例如注释掉的统计汇总动作和可操作的数据表导出共享同一相关编号。请按该表的 `entry` 与 `scope` 判断适用范围，不能把这些注释行加进总分母或整体扣除一个可用菜单。
6. `entry-summary.json` 按上游版本与功能类别计数。复用的 PTY 案例按唯一编号计一次。异常类型按关联入口计数，同一条目可能出现多个异常。入口 `PASS` 表示已验证约定行为，包括预期拒绝和已证实的不可达条件。它不表示故障入口能给出有效数值，也不表示发布、GUI 或性能验收已通过。

`--negative-controls` 在正常复核完成后，分别在内存中改变原版均值、密度图坐标、TUI 抽稀值、终端画面、核心 PDF、人口史输出、合并映射及代表树。八项均须触发预期拒绝，随后重新读取原文件验证没有变化。结果写入 `entry-negative.json`。入口缺失、哈希不符、阈值超限或故障未检出时，进程以非零状态退出。请保留原始失败目录和相应记录，重新运行受影响的对照后再生成总表。
