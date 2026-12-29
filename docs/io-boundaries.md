# LogCombiner 入口与异常行为核查

[入口矩阵](io-matrix.tsv) 按来源版本和入口编号列出默认值、命令、TUI 参数、输出和用例。[发现清单](io-discovery.tsv) 逐项给出固定提交、文件及行号。这里说明有条件启用的操作、相同名称的不同含义和不宜照搬的上游错误。

## 核查范围

| 参照 | 版本 | 解析器实际接受的选项拼写数 | 矩阵 CLI 条目 | 矩阵图形界面条目 |
|---|---|---:|---:|---:|
| BEAST X | 10.6.0 | 19 | 31 | 15 |
| BEAST.app | 2.7.8 | 14 | 26 | 17 |

选项拼写数包含别名。矩阵还分开记录烧入取整、列宽检查、输出行为和互斥条件。无参数启动的上游窗口仅用于验证。Sophy 在本版本提供 CLI 和 TUI。

- X 的 `LogCombiner.java` 第 881 至 892 行注册十个选项，各有短名，只有 `-strip` 没有短名。Swing 窗口没有时间缩放和注释剥离开关。第 574 行的 `rescaleTree` 为未被调用的私有方法，原版有效命令 `-trees -scale 2` 保留原枝长。用例 `X-tree-scale` 比较每条边。
- FX 的 `LogCombiner.java` 第 44 至 109 行解析参数，`-h`、`--help`、`-burnin`、`--burnin` 等均纳入核查。读取阶段按第一行是否以 `#NEXUS` 开头选择树路径。原版图形界面的文件类型还决定选择器过滤条件。Sophy 在普通日志和 NEXUS 之外支持裸 Newick、BOM 和多行语句。
- FX 的 `logcombiner.fxml` 第 47 至 49 行保留旧的 `resampleCheck` XML 注释。实际使用 `resampleCombo` 的三个选项。数值框在 No resampling 下禁用，选中另两项之一才启用。控制器第 264 至 270 行在输入无法转为整数时显示错误。Sophy 要求抽稀间隔为正。
- FX 粒子模式只取第一个日志文件名，在 `particle0` 至 `particleN-1` 下逐个查找。Sophy 要求显式的正粒子数和一个文件名，以免其他输入被忽略。
- X 新加文件的烧入值为 0，可切换状态数、记录数及百分比。FX 新行默认为 10%，可以多选。两个窗口都在没有选中行时禁用删除。FX 的 Fill down 需至少选中两行，只把首个选中行的值复制到所选行。测试驱动实际打开文件选择器、拖放、添加、删除、提交逐行编辑，并通过 Run 或 OK 写文件。Quit 与 Cancel 单测不产生输出。
- X 输出名显示框只读，路径取自文件选择器。FX 在没有选择器结果时接受非空手输路径，已有选择器结果优先。FX 的 Renumber output states 复选框没有设置单位间隔，`--fx-gui-renumber` 复现该行为。对应 CLI 的 `-renumber` 会设置单位间隔。

## 需要分别判定的结果

| 输入或操作 | 参照行为 | Sophy 处理 | 复现实例 |
|---|---|---|---|
| 不同分片把同一编号映射到不同标签 | X 和 FX 的直接合并都可能沿用第一份翻译表 | 分文件还原标签，按后代集合核对，重编码后由原版重读 | `X-translate`、`FX-translate` |
| 日志原状态为 0、1000、1000 | X 原样输出重复值，FX 输出 0、1000、2000 | 默认拒绝重启或重复。显式分段并重编号时可导出原始映射 | `X-repeat`、`FX-repeat` |
| X 指定 1200 状态重采样，首个正状态为 1000 | 诊断频率错误，进程可能仍返回 0 | 拒绝并保留错误位置，文件输出不提交 | `X-resample-invalid` |
| X 对小写 e 或带正号的 E 指数使用 `-scale 2` | 原版可生成相邻的两个指数，如 `5E-1e-3` | 阻止损坏输出，提示使用十进制或 Sophy 模式 | `X-unsafe-exponent` |
| X 缩放因子为 0 | 逆向缩放列可能写出无穷大 | 只接受正有限因子 | `X-scale-zero` |
| 同时指定两种烧入或抽稀 | X 明确以错误退出。FX 对互斥抽稀打印异常后可能仍返回 0 | 拒绝冲突参数 | `X-burnin-conflict`、`FX-frequency-conflict` |
| 重采样周期为 0，或 FX 每隔 0 条保留 | 周期为 0 可能导致除零异常，`-includeEvery 0` 可被当作未启用 | 统一拒绝非正间隔 | `X-zero-interval`、`FX-zero-interval`、`FX-every-zero` |
| FX 粒子目录完整 | 原版主流程完成写入后再调用 `printCombinedLogs`，空数组引起异常 | 完成一次写入，逐字节比较已写结果，单列原版异常 | `FX-particles` |
| FX 缺粒子目录，或只给粒子数 | 缺目录打印异常。无 `-dir` 时忽略 `-n` | 缺目录拒绝。兼容模式无目录时给出忽略警告 | `FX-particle-missing`、`FX-particles-ignored` |
| 烧入后无数据、空文件、缺列或缺输入 | 可能产生仅表头、部分输出或空文件，退出码不足以判断 | 预览可显示零保留，正式合并总保留为零时不提交。结构不兼容直接报错 | 两版的 `discard-all`、`empty-input`、`mismatch`、`missing` |

X 与 FX 的原生十进制转换均受格式精度限制。Sophy 兼容模式单独处理整数、十进制中点、二次幂边界和次正规数的序列化。若要求保留任意精度输入的原始拼写，应选择无变换导出，单文件可用 `--lossless`。超过参照程序整数范围的状态仍用 i128 精确处理，Sophy 不模拟整型回绕。

## 离线复验

在项目根、固定参照安装和待验发布程序均已就位后运行。每次指定一个新的证据目录。

```sh
python3 tools/io_compare.py --out reports/evidence/io-full
python3 tools/io_inventory.py --evidence reports/evidence/io-full \
  --out reports/evidence/io-inventory.json
python3 tools/io_decimal.py --out reports/evidence/io-decimal
```

- `io_compare.py` 执行 118 个用例，含 12 次上游窗口操作。82 个有效数据用例执行来源映射、独立解析和原版重读，其中 80 个要求原生输出逐字节相同。两组翻译表缺陷要求原版偏差重现，并确认 Sophy 输出与各自输入的叶集合和拓扑一致。其余用例分别断言帮助、取消、冲突或错误处理。
- `io_inventory.py` 从两个本地 Git 参照的固定提交验证源码字节及行号，提取真实参数拼写、Swing 控件和 XML 中实际生效的 JavaFX 控件，检查矩阵映射。带 `--evidence` 时还核对完整用例集、环境与产物摘要、图形操作记录及已知异常。不带该参数只检查静态覆盖。
- `io_decimal.py` 生成 140,805 条带唯一来源标识的合成记录，分别执行 X 与 FX 十进制、X 缩放、X 缩放并转十进制和 X 单位缩放。五组共 704,025 条，要求表头和每条记录逐字节相同。可加 `--before 旧版程序路径` 记录旧版首个差异、最大差异、影响条数及最小复现输入。差值只用于定位，任何字节差异都不会被误差阈值豁免。
