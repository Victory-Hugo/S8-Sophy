# 异步列查询和导入检查

本地桌面与 SSH 上的 `sophy worker --stdio` 共用 v1 会话。以下示例展示内部请求，标准输入输出通道对返回值使用原有 `{"ok":true,"result":...}` 或 `{"ok":false,"error":"..."}` 包装。每次请求及响应各占一行，原有 `columns` 同步入口可继续使用。

## 读取列名

```json
{"op":"columns_start","task":{"action":"trace","inputs":["a.log"]},"offset":0,"limit":100,"search":"rate","timeout_ms":30000}
```

- 启动时返回 `{"id":1099511627776}` 这样的标识。调用方须使用实际返回值，重连后重新启动查询。
- `offset` 从 0 开始，超出匹配范围时原样返回并给出空数组。`limit` 默认为 100，范围为 1 到 1000。`search` 默认为空，按转小写后的名称子串匹配，排除状态列。`total` 是分页前的匹配数。每个名称对应的 `indexes` 值是移除状态列后、筛选前从 0 开始的位置。
- 日志目录按分析模式和后缀规则选择，合并任务按发现顺序或粒子编号选择。只保留首个匹配路径，同时检查粒子完整性及分析任务的链编号。表头计入注释和空行，解压后最多读取 `min(memory_limit, 4 MiB)` 数据。
- 发现路径的进度 `discover logs` 按遍历步骤计数，包括打开根路径、遍历目录项和返回上层目录。`read log header` 以解压后字节为单位。两者总量未知。`filter columns` 以参数列计数。

## 轮询、取消和重试

```json
{"op":"columns_poll","id":1099511627776}
{"op":"columns_cancel","id":1099511627776}
```

轮询可重复读取。`status` 为 `running`、`ready`、`failed` 或 `cancelled`，仅成功时有 `result`，仅失败时有 `error`，排队时 `progress` 可以为空。示例使用虚构的参数名。

```json
{"id":1099511627776,"status":"ready","elapsed_ms":1.5,"progress":{"stage":"filter columns","done":2,"total":2},"error":null,"result":{"names":["clock.rate"],"indexes":[1],"total":1,"offset":0,"delphy":false}}
```

每个会话有一项当前元数据查询，启动新查询会替换前一项。对旧标识的轮询与取消返回 `stale column job ID`，不影响新查询。取消当前项得到 `{"cancelled":true}` 并清除该项结果。失败可直接更正请求后重发。分析、导出和监视任务有独立的生命周期，使用各自的 `poll` 和 `cancel`。

`timeout_ms` 默认 30000，范围为 1 到 300000，从受理开始计时，包含排队。超时返回 `failed` 和 `metadata scan timed out`。取消、替换、超时及会话释放均会阻止迟到的结果发表。操作系统中已经阻塞的文件调用要到返回后才能退出，轮询和取消无须等待它结束。每个会话最多两个读取线程，以便其中一个阻塞时接替处理新请求。两个都阻塞时只保留最新的一项待处理请求，其超时仍然生效。

## 导入前逐文件检查

```json
{"op":"inspect_start","task":{"inputs":["a.log","b.log","posterior.trees"]},"offset":0,"limit":256,"timeout_ms":30000}
```

`inspect_start` 与 `columns_start` 使用同一个当前元数据任务。它也返回 `id`，使用 `columns_poll` 和 `columns_cancel` 查询或取消。进度 `inspect inputs` 按本页文件计数。这一步只读选定的来源。任务里已有的输出路径不会触发写入，也不会自动正式导入或开始分析。

`offset` 是原输入列表里从 0 开始的位置。`limit` 默认 256，允许 1 到 256。超出文件列表时返回空页。下一页使用原来的 `task`，把 `offset` 加上本页的 `files.length`。返回结果中 `total` 表示候选输入总数。分多页检查时，参数集合与建议链编号只针对本页，不跨页推断。

| 返回字段 | 含义 |
| --- | --- |
| `files` | 保留原输入顺序，包括无法读取、格式未知和目录项。每项有从 1 开始的原始 `index`、`path`、`warnings` 和 `error` |
| `kind`、`source` | 类型有 `log`、`tree`、`directory`、`unknown`。按文件内容解析，支持多成员 gzip，扩展名不决定格式。`state` 和 `Sample` 提示 BEAST X 或 BEAST 2 风格，同时包含 `numMuts` 和 `likelihood_really_logG` 时标为 Delphy 特征。树以 NEXUS 或 Newick 标示。格式特征不能证明具体写入工具或版本 |
| `chain`、`segments`、`segment_count` | 本页日志和树分别从 1 编号，其他类型为 `null`。重启分段仅是文件内部的候选边界。每段给出从 1 开始的 `index`、`reason`、首末状态和记录数。最多列出前 32 段，`segment_count` 包含预览内所有段 |
| `first_state`、`last_state`、`records`、`complete` | 首末状态为精确十进制字符串。无显式状态的树返回 `null`。`records` 是预览中验证过的记录数。`complete=false` 时末状态和计数都只覆盖已确认的前缀 |
| `intersection`、`difference` | 本页所有识别成功的日志表头除去状态列后，以大小写敏感的精确名称计算交集，以及并集去掉交集后的差异列，保持名称首次出现的顺序 |
| `columns`、`missing`、`extra` | 本文件参数数、并集中本文件缺失的列、本文件拥有但未被所有日志共享的列。`missing` 与 `extra` 只适用于已识别日志 |
| `warnings`、`error` | 页级和文件级警告分别返回。单文件读取或解析失败保留该行和已确认信息，允许更正或移除此项后重试。目录保留为候选，需选择具体文件或在分析中启用递归发现 |

`segments[].reason` 的取值为 `start`、`header`、`rollback` 或 `duplicate`。重复表头后首条记录可能标记段界，回退与重复状态优先标明。正向步长变化只发出警告。请确认相邻文件是否属于同一来源、分片的顺序以及日志与树的状态对应关系。检查不会将分片当作独立链计算统计量，也不会按文件名拼接记录或配对。

每页预览分配至多 `min(memory_limit, 32 MiB)` 的解压数据额度，未处理文件平分剩余额度。单文件最多 4 MiB、4096 条记录。大文件可用 `limit=1` 单独检查。开放的树块、未写完的尾部、检查期间发生变化的文件都会提示复核。该额度约束读取前缀，解析器、名称索引和序列化另需内存。完整分析仍由正常计算任务读取原数据。

页级名称列表分别最多显示 1000 项，单文件 `missing` 和 `extra` 各最多 64 项，合计还受转义后响应字节限制。相应的 `intersection_total`、`difference_total`、`missing_total`、`extra_total` 在 `sets_complete=true` 时表示实际数量。名称被截短时，可用仅含一个文件的 `columns_start` 请求逐页查看参数。超过 131072 个不同参数名或 8 MiB 唯一名称时会返回 `sets_complete=false`，交差集及其计数字段在这种情况下均不可用于判断，请拆分输入组后重试。
