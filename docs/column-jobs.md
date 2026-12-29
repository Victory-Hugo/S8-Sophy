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
