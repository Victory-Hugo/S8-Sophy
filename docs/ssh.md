# 用 SSH 在服务器上运行 Sophy

桌面端通过本机 OpenSSH 启动服务器上的 Sophy CLI。每次连接使用一个独立的工作进程，桌面端可以查询列名、提交任务、查看进度和结果页、监控文件、取消任务或导出。服务器只需已有的 SSH 服务和匹配版本的 Sophy CLI，无需额外监听端口。

## 连接前

1. 在本机终端运行 `ssh -V`，确认系统 OpenSSH 可用。桌面端优先使用 Linux 或 macOS 的 `/usr/bin/ssh`，Windows 的 `System32\OpenSSH\ssh.exe`。若缺失，将在系统的可执行文件搜索路径中查找。确保搜索路径可信。
2. 使用已获授权的服务器账户和公钥。密钥如有口令，请先在受信任的本机 SSH 代理中解锁。桌面端不接受密码、交互式验证或粘贴的私钥。
3. 先通过独立渠道向管理员核对主机密钥指纹，在系统 OpenSSH 中登记可信主机。首次连接没有可信记录时，Sophy 会拒绝连接。密钥变更时请停止连接，重新核实服务器身份。Sophy 不会自动接受新密钥、替换旧密钥或改写 SSH 配置。
4. 确认远端安装了对应平台的 Sophy CLI **0.0.1**，远端账户对该程序有执行权限。下面的检查示例假设已配置受信任的主机别名 `lab`，且程序在远端 `~/bin/sophy`。请替换为自己的别名和路径。

```sh
ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes lab "~/bin/sophy --version"
```

请仅使用可信的系统 SSH 配置。自定义端口、身份文件和跳板机通过本机 OpenSSH 配置中的别名管理，逐跳核验主机密钥。配置内的 `Match exec`、`ProxyCommand` 等指令可能运行本机程序，跳板机也可能有独立的验证策略。Sophy 对目标连接关闭密码提示、伪终端、代理转发、X11 转发、端口转发和连接复用。

## 在桌面端连接

从欢迎页选择 **Connect via SSH**，或打开 **Settings** 中的 **Compute location**。填写下面两项，点击 **Connect via SSH**。连接成功后，当前位置会显示服务器名称。

| 输入 | 示例 | 约束 |
| --- | --- | --- |
| SSH host | `lab`、`user@lab`、`user@192.0.2.1`、`user@[2001:db8::1]` | 可用别名、主机名或 IP。不能填写 `ssh://`、密码、端口后缀或其他 SSH 选项 |
| Executable | `sophy`、`./bin/sophy`、`~/bin/sophy`、`/opt/sophy/bin/sophy`、`C:/Apps/sophy.exe` | 仅填远端程序路径。非交互登录环境下建议使用绝对路径 |

可执行文件名允许 `sophy` 或 `sophy-` 加字母或数字开头的版本标识，可带 `.exe` 后缀。路径段仅支持 ASCII 字母、数字、点、下划线和连字符，不能以连字符开头或以点结尾。支持 `~/`、`./`、根目录和 Windows 盘符前缀，不能使用空格、引号、`..`、环境变量或命令参数。`~/` 需要远端登录 shell 支持。桌面端固定追加 `worker --stdio`，随后查询目录并检查程序版本及协议版本 `1`。检查通过后才切换计算会话。

**连接后请使用服务器路径。** 在 **Enter paths** 中输入远端文件路径。输入文件、导出路径和计算选项中的附加文件均由服务器进程解析。相对路径以远端进程工作目录为准。原始输入文件不会自动上传，导出文件留在服务器。任务参数、文件名、列名、进度、请求的结果页和业务错误会通过 SSH 传输。

项目 JSON 仍在本机打开和保存，其中包含 SSH 目标、路径和设置，请按研究数据要求保管。打开远端项目之前，请先连接到保存项目时使用的同一 SSH 目标，别名拼写也要一致。打开本机项目前请先点击 **Disconnect**。

## 断线和故障处理

| 现象 | 处理方式 |
| --- | --- |
| `host key is untrusted` 或 `host key changed` | 经独立渠道核对指纹，并检查别名指向的服务器与端口。不要关闭主机密钥检查 |
| `authentication failed` | 核对用户、别名、选用的密钥及代理解锁状态 |
| `worker unavailable` | 检查远端路径、执行权限和非交互登录环境。优先提供绝对路径 |
| `Invalid SSH worker reply` 或版本不匹配 | 使用与桌面端相同版本的 CLI。确保非交互登录脚本不向标准输出写入横幅、提示或调试文字 |
| `request too large` 或 `response too large` | 缩小选择范围，按页查询或直接在服务器导出 |
| 超时、网络中断或连接关闭 | 先检查网络和远端输出，再重新连接并按需重新提交。断线前的导出可能已完成 |

连接失败时，桌面端只提供分类后的 OpenSSH 提示，不回显 SSH 标准错误原文。来自工作进程的业务报错会原样显示，修正参数后可继续使用当前连接。协议异常或通信超时会关闭会话，Sophy 不会自动重放请求。若 **Compute location** 仍显示服务器名称，先点 **Disconnect** 再重新连接。重连建立新进程，旧任务编号和预览页失效。

退出或断开时，桌面端关闭管道并回收自己的 OpenSSH 子进程。远端工作进程在读到输入结束后取消当前任务并释放资源。网络中断后，服务器识别断开的时间取决于 SSH 连接状态。需要明确确认取消时，请在断开前先取消任务并等待响应。

## 通信约定

同一连接按顺序交换单行 UTF-8 JSON。每次请求只对应一条响应，末尾追加换行符。请求上限 4 MiB，响应上限 8 MiB，换行符单独计算。请求直接传输 JSON 对象，成功响应包含 `ok` 和 `result`，业务错误包含 `ok` 和 `error`。标准输出专用于协议。桌面端拒绝无效 JSON、截断帧、超限响应和不符合约定的响应结构。

OpenSSH 连接超时为 10 秒，首次查询目录最多等 15 秒，后续单次请求最多等 45 秒。保活间隔为 15 秒，最多允许连续两次无响应。耗时任务由工作进程后台计算，桌面端轮询进度，单次请求超时与任务总时长无关。

## 开发验证

在项目根目录使用已缓存 Rust 依赖的 Cargo、Python 3、系统 OpenSSH、AsyncSSH、cryptography 和本地 Sophy CLI 运行下列命令。`--out` 需指定项目内尚不存在的新文件，也可省略。

```sh
python3 tools/ssh_check.py --worker bin/sophy --out reports/evidence/ssh-loopback.json
```

脚本先在独立临时 Cargo 项目中离线编译桌面端的同一份传输模块，运行单元测试和模拟子进程测试。后者覆盖阻塞读写、错误流压力、畸形帧、超限、断线和退出回收。`--mock-only` 只运行以上部分，报告会标明省略了真实 SSH 回环。

完整验证在 `127.0.0.1` 临时端口启动隔离的 AsyncSSH 服务，使用一次性 Ed25519 主机密钥和客户端密钥、独立配置和临时信任文件。客户端禁用现有代理和代理命令。服务只接受固定的工作进程命令，通过指定的本地 CLI 处理合成日志，无需系统 SSH 账户。六轮覆盖未知主机、主机密钥变化、错误客户端密钥、成功会话、中断和重连。成功会话检查列名搜索、带大整数状态号的预览分页、导出逐字节一致、旧页失效、取消监控及退出回收。测试比较配置与信任文件的前后摘要，退出时清理临时目录。

本次回环在 Ubuntu Linux x86-64 上运行。Windows 和 macOS 尚未做原生回环验证。测试没有访问实际研究服务器或读取研究样本。

| 本次验证工具 | 来源与许可 | 用途 |
| --- | --- | --- |
| OpenSSH 9.6p1，Ubuntu 3ubuntu13.20 | [OpenSSH Portable](https://www.openssh.com/portable.html)，系统软件包所列 BSD 三条款及其他许可 | 系统客户端 |
| Python 3.10.19 | [Python](https://www.python.org/)，PSF License | 离线验证脚本 |
| AsyncSSH 2.10.1，Ubuntu 2ubuntu0.1 | [AsyncSSH](https://github.com/ronf/asyncssh)，EPL-1.0 | 隔离回环服务 |
| cryptography 46.0.4 | [cryptography](https://github.com/pyca/cryptography)，Apache-2.0 或 BSD-3-Clause | 回环测试依赖 |
| typing_extensions 4.15.0 | [typing_extensions](https://github.com/python/typing_extensions)，PSF-2.0 | 测试环境依赖 |

测试中将 Ubuntu 的 `python3-asyncssh_2.10.1-2ubuntu0.1_all.deb` 解压到项目临时目录，SHA-256 与发行版软件包索引中的 `2159b2990d4240198d1e299a66dd6b7924cb56ddbad1b57a058e910b7e569a9f` 一致。该版本配合上述 cryptography 在导入时有两项弃用警告，报告只保留警告类别。测试服务和 Python 依赖均不随桌面端打包。
