# Linux 解压包隔离验收

在对应的候选源码工作树中运行。使用新的输出目录，保留此前失败记录。

```sh
python3 tools/unpacked_check.py \
  --archive dist/sophy-linux-x86_64.tar.gz \
  --out reports/evidence/unpacked
```

主机端验证驱动需要 Python 3.10 或更新版本、`pyte` 和 `/usr/bin/bwrap`。驱动优先从项目 `.local/python` 加载终端解析器，也可以使用主机 Python 的模块搜索路径。不要使用 Python 的 `-O` 模式。已在 Linux x86_64 和 Bubblewrap 0.9.0 上验证隔离机制，需要可用的非特权用户命名空间、pidfd、`/proc` 和系统 glibc 运行库。无需 sudo。无法建立或核对隔离时检查失败，工具不会更改宿主机设置。

## 隔离范围

1. 归档只允许 `sophy-linux-x86_64/` 一个顶层目录，成员必须是普通文件或目录。解压到项目 `scratch/` 中的一次性目录。拒绝路径越界、重复成员、链接、特殊文件和常见开发缓存。检查两个 Linux x86_64 ELF 程序的执行权限，核对夹具与示例文件的候选源码哈希。
2. 每条命令单独进入 Bubblewrap，使用独立的用户、挂载、PID、网络、IPC 和主机名空间。进程看到 `/release`、最小设备目录、独立临时目录、进程文件系统、动态加载器、`libc`、`libm` 和 `libgcc_s`。输入文档、夹具和程序只读挂载，生成文件写入本次解压副本。没有挂载宿主机的解释器、原分析工具、主目录或依赖缓存。
3. 在真实 `worker --stdio` 等待下一条输入时，从外部核对其可执行文件、命名空间、根目录、环境变量及映射库。运行监控示例时再次核查目标身份，用绑定该进程的 pidfd 发送 SIGINT。记录首帧、两条链的配对数及退出码 130。

## 验证内容

- 从包内 `docs/README.md` 读取 POSIX 命令块，合并续行后直接按参数执行。首行的 PATH 设置在隔离环境中等价为 `/release/bin`。同时检查行内 Linux 终端示例。新增命令必须有对应的结果核查，未覆盖时失败。
- 验证版本、全部子命令帮助、五种 shell 补全、worker 协议及 EOF 退出。对七份 `docs/examples/*.json` 逐一运行，核对已知统计量、轨迹点、合并数量、分支集合、RF 配对数、人口史格点和监控状态。另核对配置保存与重放的字节一致性。
- 通过实际 PTY 启动空白 TUI 和示例工作区，发送帮助、查看重放命令、设置目标、执行导出及退出按键。检查终端属性恢复，并将 TUI 轨迹导出与相同配置的 CLI 结果逐字节比较。
- 对文档中代指用户文件的名称生成小型合成输入。`a.log` 和 `b.log` 各有 100 条记录，首状态 0，间距 1000。两份同名树链逐状态配对。`fixed.trees` 沿用第一条固定拓扑树链，`posterior.trees` 使用包内五树夹具。检查全部 180 个绘图点、PDF 文件结构、SVG 路径、逐链烧入、180 条合并映射以及两种注释模式的支持度和高度。这里的文件结构检查是发行包运行证据，图形数值验收另见[绘图核验](figure-audit.md)。

## 桌面程序

在同一目录单独运行下列命令。驱动再次解压原始包，使用宿主机上的 Xvfb、DBus 会话和 WebKitWebDriver 驱动真实的 Tauri 窗口。

```sh
bash tools/desktop-test.sh tools/desktop_unpacked.py \
  --archive dist/sophy-linux-x86_64.tar.gz \
  --out reports/evidence/desktop-unpacked
```

应用的挂载命名空间只提供只读发行包、Linux 图形运行库及字体配置、显示和会话套接字、临时主目录及 WebKit 所需的 bwrap 与 xdg-dbus-proxy。保留 WebDriver 使用的本地回环连接。宿主机的 Python 验证程序在隔离区外。该检查依赖 Debian 系 x86_64 图形库目录布局。

测试从包内导入 10 和 20 条记录的两条链，设置 20% 烧入，检查剩余 8 和 16 条记录及界面上的 18 个数值字段。将真实导出与同一包中 CLI 在相同轨迹宽度下的结果逐字节比较。最后复核原归档及每个包内文件的摘要。结果在 `desktop-unpacked/summary.json`。Windows、macOS、源码重建、离线回归和完整基准另行验收。

## 读取结果

`summary.json` 记录归档、程序、驱动及文档摘要，列出重放命令、每个用例的期望值、实测值、退出状态和原始输出位置。`inventory.json` 给出包内文件的相对路径、模式、长度和 SHA-256。`cases/` 保存命令输出、协议请求、PTY 码流、终端帧和示例导出。路径相对于候选项目根。含本机路径的诊断只记录摘要。

退出码 0 且 `summary.json` 的 `status` 为 `PASS` 才表示本项通过。`runtime` 只标识运行检查。检查结束时还会重新核对源归档和输入摘要，若成员包含本机用户目录或项目绝对路径，整体失败，`private_path_members` 只列出相关包内文件名。请在候选构建阶段重映射路径，并对新包重新运行。此检测覆盖当前机器的路径标记，发布审查还须独立检查文件来源、许可和其他隐私内容。
