# 09　BEAST 工具布局、交互性能与论文插图

这是对任务 08 的增量。原始 kit、科学口径、源文件兼容性与性能验收标准均保留。独立检查项见 [交互验收表](../specs/interactions.tsv)。

## 使用方式

- 左栏依次进入 LogCombiner、Tracer、TreeAnnotator、LogAnalyzer、Live Monitor 和 Demography。左上角 Sophy 返回首页，Settings 在左下角。切换工具保留上下文。
- 按 [Tracer 源码对照](../docs/tracer-interactions.md) 在 Trace Files 下放置紧凑 Traces 表，右侧依次显示 Estimates、Marginal Density、Joint-Marginal 与 Trace。默认显示摘要和后验分布，按需展开 Detail。
- 共享多选，支持正反向拖选、边缘滚动、Shift 区间、Ctrl 或 Command 离散选择、全选与方向键。拖动只更新选区，松开后再更新计算。逐文件 Burn-in、Combined 和独立链均须验证。
- 合并和树注释提供常用原版控件，增强选项折叠。统一菜单字色与底色，保留墨冰深浅主题。切换动效支持关闭和跟随系统减少动态效果的偏好。
- Rust 同源导出 SVG 和可选中文字的矢量 PDF。按 tidyplots 的颜色、白底、细轴与外向刻度排版。横轴只允许水平和垂直，不隐藏长参数的数字后缀。

## 证据

使用未经修改的真实日志进行端到端测试。仅在 Tracer 拒绝不等间隔状态时另建状态重编号副本，保留原始对照并校验非状态列逐字节一致。报告计算机负载、程序版本、统计口径、采样次数、交互起止点、分位数、文件读取与内存变化。将建议目标的未达项逐项单列，禁止以任务提交时间替代画面更新。

保存原生各工具截图、拖选和页面切换录屏、导出审查、数值一致性与失效恢复记录。原始输入仅限在临时目录内按源路径读取或使用匿名快照，截图和报告不得暴露样本标签、路径、序列或凭据。
