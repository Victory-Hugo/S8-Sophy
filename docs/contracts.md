# Sophy 0.0.1 服务契约 v1

应用只调用 sophy_service::run(&Request, &Context, &mut dyn Write)。序列化结构见 crates/model。每条链是一个输入，按参数次序从 1 编号。index 从 0 开始，state 为原始 i128。Row.values 含状态列，names 同宽。链号与分段和原始状态共同确定样本。禁止按配对文件行号对齐。输入格式独立于计算模式。按链覆盖优先于全局烧入，其后抽稀，最后按需重编号。显式百分比在合并时 X 四舍五入，其余向下取整。默认烧入和状态语义以操作和版本为准。

子模块暴露 SPECS 和 run，服务层负责主输出文件原子提交、线程池、标准输入暂存及原始参数校验。SPECS 中名字为小写连字符，无前缀。空 value 对应开关，options 保存字符串 true，其他值为 UTF-8 文本。Spec.help 说明单位、范围及默认行为。各模块拒绝无效组合，并只向 w 写主结果。附加文件使用 sophy_model::atomic。Json 为分析默认输出，Tsv 为表格，Native 为完整原生文件，合并默认输出原生文件。链多输入顺序稳定。预览与正式分析使用同一计算路径。取消通过 Context::check，进度通过 Context::update。

日志入口 sophy_io::load，树入口 sophy_io::newick，平坦后序 Node 的 children 为下标，length 为到父节点枝长，label 已按来源翻译。调用方通过服务层及核心类型使用，不依赖任何应用。
