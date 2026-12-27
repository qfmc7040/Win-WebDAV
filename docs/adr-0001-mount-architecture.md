# ADR-0001：WinWebDAV v1 挂载架构与冻结公共 API 契约

| 项目 | 内容 |
| --- | --- |
| 状态 | 已接受并冻结（Accepted / Frozen） |
| 日期 | 2026-12-26 |
| 决策范围 | v1 挂载后端选型、workspace 边界、核心公共 API、错误模型、CLI/GUI 调用边界、磁盘状态格式 |
| 关联需求 | [docs/requirements.md](requirements.md)（REQ-WINWEBDAV-V1） |
| 后续实现 | t3 工程骨架与 API 落地；t4 core + CLI；t5 GUI；t6 验证；t7 README；均以本文为准 |
| 变更规则 | 第 8、9 节中的公共名称、签名、错误码与输出格式冻结。实现者不得静默改签名或语义；发现不可实现或需扩展时先通知队长并同步修订本文与需求/测试，不能只改一侧 |

> 本文不包含业务实现代码。第 8、9 节的 Rust 签名是供编译期对齐的契约声明，方法体由实现任务完成；“建议模块”不是强制文件布局。

## 1. 决策摘要

1. **挂载后端采用 Windows 自带的 WebClient（WebDAV 重定向器）+ WNet API**：Rust 通过 <code>mpr.dll</code> 的 <code>WNetAddConnection2W</code> / <code>WNetCancelConnection2W</code> / <code>WNetGetConnectionW</code> 等把 HTTPS/HTTP WebDAV URL 映射为盘符；不自研文件系统，不捆绑内核驱动。
2. **不选 WinFsp / Dokan**：二者都需要额外内核驱动与安装，当前用户非管理员，且与“单文件主程序、只依赖系统组件”的交付约束冲突；收益不足以抵消风险与范围膨胀。
3. **Rust + 纯 Win32 原生 GUI**：<code>winwebdav-app</code> 使用 <code>windows-sys</code> 等纯 Rust FFI，不引入 WebView/Electron 等重型运行时；release 的 <code>WinWebDAV.exe</code> 是单一可执行文件，无控制台窗口，无额外 DLL/资源目录。CLI 是独立控制台程序 <code>winwebdav-cli.exe</code>。
4. **三层 crate 边界**：<code>winwebdav-core</code>（库，封装 WNet、DPAPI、URL/盘符/配置/状态与编排，可 mock 测试）← <code>winwebdav-app</code>（GUI）与 <code>winwebdav-cli</code>（CLI）。GUI/CLI 只调用 core 公共 API。
5. **安全默认值**：HTTPS 默认；<code>http://</code> 必须显式 <code>allow_http</code>，成功时返回 <code>InsecureHttp</code> 警告，GUI 需确认、CLI 需 <code>--allow-http</code> 并打印警告。默认不保存密码；显式记住时以当前用户 DPAPI 加密；CLI 密码只能来自 stdin、环境变量或已保存配置。
6. **只断开自己建立的映射**：托管记录（<code>mounts.json</code>）证明归属；外部映射（含机器已有 Z:）只读展示，<code>unmount</code> 永远不触碰。唯一性、顺序与状态写入规则见 §6、§7、§8.6。
7. **验证分两层**：本地 HTTPS 夹具做可重复主验证与负例（L1）；授权真实 123pan 服务做最终脱敏兼容性复核（L2）。不含任何真实凭据。

## 2. 背景与约束

### 2.1 目标

在 Windows 资源管理器中把 WebDAV 显示为网络驱动器，Rust 实现，交付可运行 <code>WinWebDAV.exe</code>、CLI、测试与文档。用户实际诉求是：普通权限可用、安全处理密码、能挂载能卸载、不破坏现有映射、可重复验证。

### 2.2 任务输入提供的环境事实（冻结时未重新探测）

| 事实 | 对架构的影响 |
| --- | --- |
| Windows 11 x64 build 26300；当前用户非管理员 | 不能依赖安装驱动/服务/写 HKLM；用户态 WNet 是自然选择；v1 实测仅限此环境 |
| WebClient 服务 Running/Automatic，NetworkProvider 顺序含 webclient | 原生 WebDAV 重定向器已可用，是当前最省权限与交付成本的路径 |
| 已有 <code>Z:</code> 的 123pan WebDAV 映射 | 证明本机存在外部网络映射；产品必须发现并保护它，测试只用其他空闲盘符 |
| 未安装 Rust/MSVC/MinGW；github.com、rsproxy.cn 可达；crates.io/static.rust-lang.org 直连超时 | 工具链属于构建阶段自举（t3），不改变运行时架构；应选纯 Rust 依赖和用户级 GNU 工具链，不能要求 MSVC |
| Git 自带 <code>openssl.exe</code>，有 Python 3.15.3 | 本地 HTTPS 夹具与临时证书可用现有工具生成；不引入额外服务依赖 |
| LICENSE 已有未提交的换行差异，仓库仅一个初始提交 | 属既有状态，不得修改、提交或混入交付 diff |
| 授权真实服务 <code>https://webdav.123pan.cn/webdav</code> 仅供测试，凭据不得落文档 | 形成 L2 脱敏兼容性复核；不改变产品默认配置或凭据边界 |

### 2.3 设计约束

- 非管理员、无内核驱动安装、无系统服务/注册表修改；产品只做用户态与当前用户配置写入。
- 单文件主程序、无第三方运行时 DLL；构建应能在无 MSVC 的 GNU 工具链完成（最终以 t3/t6 实际结果为准）。
- 所有网络访问由 Windows WebClient 完成；应用不实现 WebDAV HTTP 协议。
- 凭据最小暴露：只在内存、DPAPI 密文与 WNet 调用边界出现，不进入 argv、配置、日志、错误、UI 回显。
- 测试不得触碰 Z:，临时映射、进程、证书必须可清理。

## 3. 备选方案比较

### 3.1 方案 A（选定）：Windows WebClient 重定向器 + WNet API

调用链：应用 → <code>mpr.dll</code> WNet → Windows WebClient（网络提供程序/WebDAV 重定向器）→ HTTPS/HTTP WebDAV 服务器。Windows 把映射挂到指定盘符，资源管理器、Win32 文件 API 与普通程序看到的都是标准网络驱动器。

- **优点**
  - 系统自带，无需安装驱动/服务/额外运行时，普通用户即可映射盘符（已有 Z: 即由本机系统能力建立，但本产品不会依赖或操作它）。
  - 主程序可保持小而纯：只需 Rust 业务代码 + Win32 FFI；交付一个 <code>WinWebDAV.exe</code>。
  - WebClient 负责 WebDAV 协议、HTTPS（Windows 证书与 Schannel 信任链）、认证策略和 Explorer 集成；应用不重复造协议栈，也减少 TLS/解析漏洞面。
  - 失败范围限于用户映射与当前进程；没有内核态代码，稳定性/安全风险远低于自研文件系统驱动。
- **缺点/限制**
  - 强依赖 WebClient 服务与组策略/注册表值：服务未运行则不可用；<code>BasicAuthLevel=1</code> 时 HTTP Basic 会被系统阻止；默认约 50 MB 单文件上限；服务器需满足 WebClient 的协议习惯。
  - 对锁、缓存、断线、扩展属性、MOVE/COPY 等由 WebClient 与服务器决定，应用可控粒度有限，错误码可能是提供程序扩展码。
  - 多个 WebDAV 映射共享当前用户的 WebClient 会话/凭据缓存，可能出现凭据冲突；应用只能如实报错。
- **结论**：在“非管理员 + 单文件 + Windows 桌面网络驱动器”的约束下，这是最小可行且风险最低的方案。限制可通过默认 HTTPS、清晰错误、文档与测试矩阵管理，不需要也不应改系统策略来绕过。

### 3.2 方案 B：WinFsp 用户态文件系统

- **思路**：应用实现 WebDAV 客户端与 WinFsp 文件系统回调，经 WinFsp 的内核驱动把虚拟卷呈现给 Windows。
- **优点**：完全控制协议、认证、缓存、锁、文件大小与元数据；不依赖 WebClient 策略，可作为“本地盘”或网络盘呈现。
- **不选原因**：需要安装 WinFsp 运行时与内核驱动（通常管理员/安装包并重启或加载驱动），与当前非管理员、无系统改动、单文件交付直接冲突；需要自研完整 WebDAV 客户端/缓存/错误恢复，工作量与攻击面大幅增加，且本机未安装该运行时（未实测）。对 v1 的核心目标是过度设计。

### 3.3 方案 C：Dokan 用户态文件系统驱动

- **思路**：类似 WinFsp，通过 Dokan 内核驱动和用户态库暴露文件系统，可标记网络文件系统。
- **优点**：用户态实现协议、可定制网络盘属性、可绕过 WebClient 认证策略。
- **不选原因**：同样需要管理员安装驱动/运行时并随产品分发第三方二进制；不满足单文件与最小权限；仍然要自研 WebDAV 客户端；生态、许可与维护风险高于 v1 收益，且本机未安装（未实测）。

### 3.4 其他被否决路径

- **包装 <code>net use</code>/rclone/第三方挂载器**：引入外部依赖、进程间明文密码/argv 风险、错误码不稳定，无法满足单文件与密码经 stdin/env/DPAPI 的边界。
- **Cloud Files API / Projected File System**：面向云同步占位文件，需要注册同步根/服务，不是“标准网络驱动器”且需要管理员或复杂安装，超出 v1。
- **自写网络提供程序 DLL**：需向系统注册网络提供程序并处理 Explorer 名称空间，部署需要管理员/注册表，维护成本高，不选。

### 3.5 方案对比表

| 维度 | A：WebClient + WNet | B：WinFsp | C：Dokan |
| --- | --- | --- | --- |
| 管理员权限/安装 | 不需要；仅调用系统现有能力 | 需要安装驱动与运行时 | 需要安装驱动与运行时 |
| 交付物 | 单文件 Rust 主程序 + 系统组件 | 主程序 + WinFsp DLL/驱动/安装步骤 | 主程序 + Dokan DLL/驱动/安装步骤 |
| 单文件约束 | 满足 | 不满足 | 不满足 |
| 对映射/协议的控制力 | 低—中（依赖 WebClient） | 高（需自行实现） | 高（需自行实现） |
| 认证/文件大小策略 | 受系统策略约束，需文档说明 | 可自定义 | 可自定义 |
| 实现与维护规模 | 小—中：校验、映射、配置、DPAPI、GUI、测试 | 大：完整 WebDAV 客户端 + 文件系统语义 + 驱动分发 | 大：同左 + 第三方驱动 |
| 风险 | 系统策略/服务器兼容性、扩展错误码 | 内核驱动安装、崩溃/数据一致性、范围失控 | 同左，另加维护活跃度/许可评估 |
| v1 结论 | **采用** | 拒绝 | 拒绝 |

> WinFsp/Dokan 未在本机安装或做基准测试；上述比较基于它们的安装模型与自研文件系统的工作量，不声称实测性能或兼容性结论。

## 4. 系统架构

~~~text
+---------------------------+        +-----------------------------+
|  WinWebDAV.exe            |        |  winwebdav-cli.exe          |
|  winwebdav-app            |        |  winwebdav-cli              |
|  Win32 GUI / 工作线程     |        |  参数解析 / stdin / env     |
+-------------+-------------+        +--------------+--------------+
              |  只调用公共 API                   |
              +----------------+------------------+
                               v
+------------------------------------------------------------------+
| winwebdav-core : WebDavService<B: MountBackend = WindowsBackend>   |
|  校验/URL规范化 | 服务编排 | 托管记录 | 配置 | SecretString | 错误映射 |
|  DPAPI 封装（仅内部） | 进程内互斥 | 原子文件写入                     |
+------------------------------+-----------------------------------+
                               | MountBackend trait
                               v
                    WindowsBackend（唯一实现 WNet 的组件）
                               | mpr.dll
                               v
        Windows WebClient 服务 / WebDAV 重定向器（系统组件）
                               | HTTPS（默认）/ HTTP（显式允许并警告）
                               v
                       WebDAV 服务器

本地状态（仅 core 访问）：%APPDATA%\WinWebDAV\{config.json, secrets\<id>.dpapi, mounts.json}
~~~

- UI 只负责控件、校验反馈、后台线程调度与 Shell 打开资源管理器；不直接调用 WNet/DPAPI，不读写状态文件。
- CLI 只负责解析参数、凭据来源读取与格式化输出；不直接调用 WNet/DPAPI，不读写状态文件。
- 挂载流程（正常路径）：GUI/CLI 构造请求 → core 规范化 URL 与凭据/盘符校验 → 解密已保存密码（如有）→ 选择盘符 → WindowsBackend 调用 WNet → 成功后原子写托管记录 → 返回结果；任一步失败按错误模型返回且不留下成功记录。
- 卸载流程：core 查询当前映射 → 与托管记录比对 → 仅匹配时调用 WindowsBackend 取消 → 成功后删除记录。

## 5. Workspace 目录、目标与依赖边界

### 5.1 目标目录结构

以下为 t3 建骨架起的目标布局（当前仅文档存在；不在本任务创建业务代码）：

~~~text
E:\Git Fork\Win-webdav\
├─ Cargo.toml                  # workspace: 三个成员，统一版本/依赖
├─ Cargo.lock                  # 保留并纳入交付
├─ rust-toolchain.toml         # 固定工具链版本/组件（按 t3 实际安装）
├─ .cargo/config.toml          # 项目级可达镜像配置（不改用户全局配置）
├─ .gitignore
├─ crates\
│  ├─ winwebdav-core\
│  │  ├─ Cargo.toml
│  │  ├─ src\lib.rs            # 根级重导出第 8 节全部公共项
│  │  ├─ src\error.rs          # CoreError/ErrorCode
│  │  ├─ src\url.rs            # normalize_url（仅校验/规范化，不联网）
│  │  ├─ src\drive.rs          # DriveLetter/DrivePreference
│  │  ├─ src\secret.rs         # SecretString
│  │  ├─ src\profile.rs        # 配置模型与原子持久化
│  │  ├─ src\backend.rs        # MountBackend/WindowsBackend/BackendConnection
│  │  ├─ src\service.rs        # WebDavService/WinWebDavService
│  │  ├─ src\windows\          # Win32 FFI 封装建议位置（WNet/DPAPI/文件原子替换）
│  │  └─ tests\                # 公共 API 集成测试（临时目录 + mock）
│  ├─ winwebdav-cli\
│  │  ├─ Cargo.toml
│  │  ├─ src\main.rs
│  │  └─ tests\                # CLI 输出/退出码/脱敏
│  └─ winwebdav-app\
│     ├─ Cargo.toml
│     ├─ build.rs              # 可选：仅用于清单/图标等资源，不引入额外运行时
│     └─ src\main.rs 等        # 原生 Win32 GUI
├─ scripts\build.ps1           # release 构建 + 复制 dist 产物
├─ tests\e2e\                  # 本地 HTTPS WebDAV 夹具、证书/进程/映射清理脚本
├─ docs\{requirements.md, adr-0001-mount-architecture.md, test-plan.md, verification.md, review.md}
├─ dist\WinWebDAV.exe          # 主交付物（构建脚本产出）
├─ dist\winwebdav-cli.exe      # CLI 交付物
├─ README.md
└─ LICENSE                     # 不得修改（既有换行差异保持原样）
~~~

<code>src\windows\</code> 等内部模块划分是建议，允许实现者调整内部文件；第 8 节公共项必须在 crate 根（<code>winwebdav_core::*</code>）可直接导入。若资源/清单文件被引入，不得使 EXE 运行时依赖同目录 DLL 或资源文件。

### 5.2 Cargo 目标与产物（冻结）

| crate/package | 目标类型与名称 | Rust 导入名/产物 | 说明 |
| --- | --- | --- | --- |
| <code>winwebdav-core</code> | lib，crate 名 <code>winwebdav_core</code> | <code>libwinwebdav_core.rlib</code> | 可含单元测试/集成测试；不产生用户界面 |
| <code>winwebdav-cli</code> | bin，名称 <code>winwebdav-cli</code> | <code>target\release\winwebdav-cli.exe</code> → <code>dist\winwebdav-cli.exe</code> | 控制台子系统；仅依赖 core 公共 API |
| <code>winwebdav-app</code> | bin，名称 <code>WinWebDAV</code> | <code>target\release\WinWebDAV.exe</code> → <code>dist\WinWebDAV.exe</code> | Windows GUI 子系统（无控制台）；主交付物；仅依赖 core 公共 API + 系统组件 |

- 版本：workspace 初始版本 <code>0.1.0</code>，三包同版本；<code>APP_VERSION</code> 必须来自包元数据，不手写另一份。GUI 标题含 <code>WinWebDAV v{APP_VERSION}</code>；CLI <code>--version</code> 输出 <code>winwebdav-cli {APP_VERSION}</code>。
- <code>scripts/build.ps1</code>：执行 release 构建，成功后创建 <code>dist</code> 并把上述两个 exe 复制到固定位置；任一构建失败须非零退出且不得用旧产物伪装成功。Cargo 构建本身在 <code>target\release</code> 的产物名由 bin 目标名决定。
- 依赖方向：<code>winwebdav-app → winwebdav-core</code>；<code>winwebdav-cli → winwebdav-core</code>；core 不依赖 app/cli，也不依赖任何 GUI 框架。允许依赖纯 Rust 的 <code>serde</code>/<code>serde_json</code>、<code>windows-sys</code> 等（具体版本由 t3 预置并锁定），但不得要求 MSVC、C/C++ 编译器或额外运行时；GUI 必须原生 Win32。
- 公共 API 不暴露 <code>windows-sys</code>、<code>HWND</code>、原始 Win32 句柄或内部 Win32 类型；只使用 std 与下节自有类型。数据目录参数仅出现在构造器的 <code>PathBuf</code> 参数中。

## 6. Windows 挂载后端设计

### 6.1 系统 API 使用范围

- 增加连接：<code>WNetAddConnection2W</code>（必要时读取 <code>WNetGetLastErrorW</code>/扩展错误）。映射为当前登录会话的非持久连接，不写入用户“持久网络驱动器”列表，不自动重连。
- 取消连接：<code>WNetCancelConnection2W</code>；只针对服务已确认归属的盘符。
- 查询连接：<code>WNetGetConnectionW</code> 取得指定盘符当前远程名；错误“未连接/非网络资源”解释为 <code>None</code>。
- 占用检查/枚举：<code>GetLogicalDriveStringsW</code> 与 <code>GetDriveTypeW</code>（<code>DRIVE_REMOTE</code> 等）取得全部逻辑驱动器用于自动选盘与列出网络盘；所需 WNet 枚举/查询辅助函数可用。
- 不调用 <code>net.exe</code>、PowerShell、WScript、外部挂载器；不写入 HKLM/WebClient 参数，不控制服务。

### 6.2 凭据传递（安全边界）

用户名、密码以内存参数传入 <code>WindowsBackend::connect</code>。后端必须通过 WNet/WebClient 支持的 API 参数把凭据交给系统；若具体 WebClient 实现需要临时 userinfo 形式，临时字符串只能存在于调用栈内，调用结束即清零/释放，绝不进入配置、托管记录、日志、错误、命令行或 UI。具体采用哪种 WNet 传参方式属实现细节，但必须经过本地 HTTPS 夹具的真实挂载验证；若系统行为导致无法按契约传递凭据，属于阻塞，应报告队长而非改用明文 argv 或写注册表。

### 6.3 托管归属状态机

- 挂载成功后，core 立即在 <code>mounts.json</code> 写入/替换 <code>{drive, remote_name=规范化 URL}</code> 记录；只有“系统映射成功且记录写入成功”才向调用者返回成功。若系统映射成功但记录写入失败，core 必须尽力 <code>disconnect</code> 回滚并返回 <code>CONFIG_IO</code>；若回滚也失败，错误消息须明确提示该盘符可能仍处于映射状态需检查，绝不能不记录就报告成功。
- <code>list_network_drives</code>：当前系统网络驱动器逐个与记录比对，仅当记录存在、记录 URL 为合法规范化串且 <code>backend.remote_matches(&amp;record.remote_name, &amp;current_raw_remote)</code> 为 true 时 <code>managed=true</code>，否则 <code>false</code>；不因记录缺失而隐藏外部驱动器。列表查询只读，不修改/清理记录；失效记录不影响正确判断，由后续 unmount 清理或在同盘符成功挂载时覆盖，任何情况下都不得据记录断开连接。
- <code>unmount</code>：先查当前连接；无连接 → <code>NOT_CONNECTED</code>（可清理对应失效记录）。有连接但无记录、记录远程名与当前不一致 → <code>NOT_MANAGED</code>，不调用后端 disconnect。匹配才调用后端取消；成功后删除记录并返回结果；失败则保留记录以便重试。外部映射绝不自动删除或重连。
- 成功挂载的映射在应用退出后保持（由 Windows 会话管理），直到用户卸载、注销或重启；应用启动不自动重连。

### 6.4 Win32 错误到 ErrorCode 的必需映射

<code>WindowsBackend</code> 内部应有纯函数把原始 Win32 码映射为冻结错误码，便于无系统副作用地单测。下表为最小必需集合；原始码写入 <code>CoreError.win32_code</code>。

| WNet 调用场景 | Win32 原始码（常量） | ErrorCode |
| --- | --- | --- |
| 建立连接 | 85 <code>ERROR_ALREADY_ASSIGNED</code> | <code>DRIVE_IN_USE</code> |
| 建立连接 | 5 <code>ERROR_ACCESS_DENIED</code>、86 <code>ERROR_INVALID_PASSWORD</code>、1326 <code>ERROR_LOGON_FAILURE</code>、2202 <code>ERROR_BAD_USERNAME</code>、1219 <code>ERROR_SESSION_CREDENTIAL_CONFLICT</code> | <code>AUTHENTICATION_FAILED</code> |
| 建立连接 | 53 <code>ERROR_BAD_NETPATH</code>、67 <code>ERROR_BAD_NET_NAME</code>、1201 <code>ERROR_CONNECTION_UNAVAIL</code>、1203 <code>ERROR_NO_NET_OR_BAD_PATH</code>、1222 <code>ERROR_NO_NETWORK</code> | <code>NETWORK_ERROR</code> |
| 建立连接 | 1204 <code>ERROR_BAD_PROVIDER</code>、1062 <code>ERROR_SERVICE_NOT_ACTIVE</code>、1058 <code>ERROR_SERVICE_DISABLED</code>，或 core 明确诊断 WebClient 未运行 | <code>WEBCLIENT_UNAVAILABLE</code> |
| 建立连接 | 其他任何失败（含无法细分的 1208 <code>ERROR_EXTENDED_ERROR</code>） | <code>MOUNT_FAILED</code>（保留原始码；可读取扩展错误补充中文说明） |
| 取消连接 | 2250 <code>ERROR_NOT_CONNECTED</code> | <code>NOT_CONNECTED</code> |
| 取消连接 | 其他失败（如被占用、拒绝访问） | <code>UNMOUNT_FAILED</code> |

说明：实际 WebClient 返回码可能随 Windows 版本/服务器/策略变化；若网络不可达表现为扩展错误，上层仍得到结构化错误，消息必须说明可能原因与排查方向。实现可以为其他明确原始码补充映射，但不得改变上表已有语义，尤其不能把认证失败误报为成功，也不能把外部映射当作托管映射去卸载。前端只根据 <code>ErrorCode</code> 与 <code>message</code> 展示，不自行解析 Win32 码。

## 7. 本地状态、格式与安全

### 7.1 数据目录

- 默认 <code>%APPDATA%\WinWebDAV</code>（从环境变量 <code>APPDATA</code> 取；缺失或非 Unicode 时相关 I/O 返回 <code>CONFIG_IO</code>）。不存在时在首次写入时创建；只读操作目录不存在视为“无配置/无托管记录”，不自动创建。
- 仅 core 访问该目录。GUI/CLI 不得绕过服务直接读写。文件写入采用“同目录临时文件 + 刷新 + 原子替换”，失败清理临时文件；不得写一半破坏旧文件。v1 不要求跨进程文件锁；单进程内由服务互斥保证顺序。
- 不默认创建日志文件。若实现增加诊断日志，必须只写非敏感事件并脱敏，位置在数据目录内且文档说明；密码、DPAPI 明文、带 userinfo 的 URL 永不记录。错误只在内存/界面/stderr 呈现。

### 7.2 <code>config.json</code>（非敏感配置，schema_version = 1）

~~~json
{
  "schema_version": 1,
  "profiles": [
    {
      "id": "p_0123456789abcdef",
      "name": "团队网盘",
      "url": "https://dav.example.com/dav",
      "drive": "auto",
      "username": "alice"
    },
    {
      "id": "p_fedcba9876543210",
      "name": "实验室",
      "url": "http://192.168.1.20:8080/dav",
      "drive": "W:",
      "username": "bob"
    }
  ]
}
~~~

- 字段：<code>schema_version</code> 整数，当前仅接受 1；<code>profiles</code> 数组，每项必填 <code>id</code>（字符串）、<code>name</code>（去首尾 ASCII 空白后保存）、<code>url</code>（规范化后）、<code>drive</code>（字符串 <code>"auto"</code> 或大写 <code>"W:"</code>，W∈D..Z）、<code>username</code>（去首尾 ASCII 空白后保存）。<b>没有 password 或任何密码派生字段</b>；未知字段读取时忽略，缺失/类型错误/非法值/坏 JSON/不支持的 schema_version 返回 <code>CONFIG_CORRUPT</code> 且不重写原文件。
- id 由 core 生成、对调用者不透明；格式固定为 <code>p_</code> + 16 个小写十六进制字符（用系统随机源生成，碰撞重试），只用于安全文件名 <code>secrets\&lt;id&gt;.dpapi</code>。外部传入的任意 id 只做精确查找，不直接拼路径。显示/排序不用 id 语义。
- <code>has_saved_password</code> 不入文件，由 <code>secrets\&lt;id&gt;.dpapi</code> 是否存在为普通文件派生。保存配置的顺序保持新建追加、更新原位；<code>list_profiles</code> 按 <code>name</code> 的 Unicode 码点升序、同名按 <code>id</code> 升序返回稳定副本。

### 7.3 <code>secrets\&lt;id&gt;.dpapi</code>（仅显式记住密码时存在）

- 明文密码以 UTF-8 字节交给当前用户范围 DPAPI：<code>CryptProtectData</code>，使用 <code>CRYPTPROTECT_UI_FORBIDDEN</code>，不设置 <code>CRYPTPROTECT_LOCAL_MACHINE</code>；可加固定应用附加熵（若加，解密必须同熵，且仍只靠 DPAPI 保护）。密文为 DPAPI 输出的原始二进制 blob，直接写文件，不以 Base64/明文/可逆混淆替代。
- 文件名中的 id 必须来自已加载配置的合法 id；<code>store_password</code>/<code>forget_password</code>/<code>delete_profile</code> 先查找配置，未知 id 返回 <code>PROFILE_NOT_FOUND</code>，不触碰任意路径。目录不存在时在写入时创建。
- 解密 (<code>CryptUnprotectData</code>) 只在 <code>mount</code> 解析 <code>PasswordSource::Saved</code> 时由 core 内部执行，所得密码直接以 <code>SecretString</code> 交给后端，不经公共 API 返回、不序列化。解密失败/密文损坏返回 <code>CREDENTIAL_PROTECTION_FAILED</code>，提示重新输入密码；不自动删除损坏密文（用户可重新记住/取消记住覆盖）。
- DPAPI 保护绑定当前 Windows 用户上下文；换用户/复制密文到其他机器不可解密，属预期限制。

### 7.4 <code>mounts.json</code>（托管映射记录，schema_version = 1）

~~~json
{
  "schema_version": 1,
  "mounts": [
    { "drive": "W:", "remote_name": "https://dav.example.com/dav" }
  ]
}
~~~

- 仅记录本应用成功建立的映射；<code>remote_name</code> 为规范化 URL；<code>drive</code> 为单个大写字母加冒号。一个盘符至多一条；重复挂载同盘符在占用检测阶段失败。文件缺失视为空记录；损坏/不支持版本返回 <code>CONFIG_CORRUPT</code>（对需要归属判断的 list/unmount/mount 写记录操作；不得静默覆盖）。未知字段忽略。
- 测试如需隔离，core 构造器接受临时数据目录；生产 GUI/CLI 使用默认 <code>%APPDATA%\WinWebDAV</code>。测试/文档不得把真实账号密码写入任何数据文件或证据。

## 8. <code>winwebdav-core</code> 公共 API 契约（冻结）

所有下列公共项必须在 crate 根可直接导入（可在子模块定义后 <code>pub use</code>）。所有结构体字段均为 <code>pub</code>，字段名与类型如下；新增/改名/改类型、改变错误语义或排序均属破坏性变更。泛型 struct 的默认类型参数、类型别名与方法归属按下述声明。Rust edition 可用 2021；返回类型 <code>CoreResult&lt;T&gt;</code> 即 <code>Result&lt;T, CoreError&gt;</code>。

### 8.1 常量、基础类型与输入模型

~~~rust
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

pub const APP_NAME: &str = "WinWebDAV";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 合法盘符候选 D..=Z；内部表示保证为大写。私有字段防止构造非法值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DriveLetter(/* private */ u8);

impl DriveLetter {
    /// 接受单个 ASCII 字母，可选一个尾随 ':'，忽略首尾 ASCII 空白，大小写均可；
    /// 规范化必须落在 D..=Z，否则返回 CoreError{code: InvalidDriveLetter}。
    pub fn parse(input: &str) -> CoreResult<Self>;
    /// 返回大写字母 'D'..='Z'。
    pub fn as_char(self) -> char;
}
impl fmt::Display for DriveLetter { /* 固定输出 "W:" 形式（字母+冒号） */ }
impl FromStr for DriveLetter { type Err = CoreError; /* 委托 parse */ }

/// 配置里的盘符偏好；挂载时的目标由 MountRequest.drive 直接表达。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrivePreference {
    Auto,
    Fixed(DriveLetter),
}

/// 当前已连接的网络驱动器（列表项）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkDrive {
    pub drive: DriveLetter,
    pub remote_name: String, // 当前 Windows 报告的远程名（非空）；用于显示
    pub managed: bool,       // true 当且仅当托管记录存在且与当前远程名匹配
}

/// 已保存的配置（返回值，不含密码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub url: String,                  // 规范化 URL
    pub drive: DrivePreference,
    pub username: String,             // 去首尾 ASCII 空白
    pub has_saved_password: bool,     // 仅表示密文文件是否存在
}

/// save_profile 的输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileInput {
    pub id: Option<String>,           // None=新建；Some=更新现有，未知则 ProfileNotFound
    pub name: String,
    pub url: String,                  // 原始输入或规范化形式均可，内部重新规范化
    pub drive: DrivePreference,
    pub username: String,
}
~~~

**SecretString / 密码来源 / 挂载请求与结果**

~~~rust
/// 内存中的敏感字符串。私有字段；Clone/PartialEq/Eq 可用；
/// Debug 必须输出脱敏占位（不得包含原值）；不实现 Display/Serialize；
/// Drop 时尽力清零其独占缓冲区。
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(/* private */ String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self;
    /// 仅供 winwebdav-core 内部与 MountBackend 实现者读取后传递。
    /// 调用者不得记录、打印、持久化或放入错误/命令行。
    pub fn expose_secret(&self) -> &str;
}
impl From<String> for SecretString { /* ... */ }
impl From<&str> for SecretString { /* ... */ }
impl fmt::Debug for SecretString { /* 例如 SecretString("<redacted>")，绝不输出内容 */ }

/// 挂载时密码从何而来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordSource {
    /// 调用者已在内存中持有明文（UI 输入、CLI 从 stdin/env 读入）；可为空串。
    Inline(SecretString),
    /// 使用该配置保存的 DPAPI 密文，由 core 内部解密；调用者永不接触明文。
    Saved { profile_id: String },
}

/// 一次挂载的完整请求。Debug 自动脱敏（Inline 的 SecretString Debug 已脱敏）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountRequest {
    pub url: String,                  // 原始或规范化 URL，服务内部规范化
    pub drive: Option<DriveLetter>,   // None = 自动选空闲盘符
    pub username: String,             // 服务内部去首尾 ASCII 空白后校验非空
    pub password: PasswordSource,
    pub allow_http: bool,             // 仅 http:// 需要为 true；https 下无效果
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountWarning {
    /// 已显式允许的明文 HTTP；提醒凭据/内容可能被窃听。
    InsecureHttp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOutcome {
    pub drive: DriveLetter,           // 实际使用的盘符
    pub url: String,                  // 实际使用的规范化 URL
    pub warnings: Vec<MountWarning>,  // 成功挂载 http 时含 InsecureHttp；https 时为空
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountOutcome {
    pub drive: DriveLetter,
}
~~~

**错误模型**

~~~rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    InvalidUrl,
    UnsupportedScheme,
    InsecureHttpNotAllowed,
    InvalidDriveLetter,
    InvalidCredentials,
    InvalidProfile,
    ProfileNotFound,
    SavedPasswordUnavailable,
    CredentialProtectionFailed,
    DriveInUse,
    NoFreeDriveLetter,
    WebClientUnavailable,
    AuthenticationFailed,
    NetworkError,
    MountFailed,
    NotManaged,
    NotConnected,
    UnmountFailed,
    ConfigCorrupt,
    ConfigIo,
    Internal,
}
impl ErrorCode {
    /// 稳定脚本/日志码：变体名的大写 SNAKE_CASE（见 §8.5 表）。
    pub fn as_str(self) -> &'static str;
}
impl fmt::Display for ErrorCode { /* 输出 as_str() */ }

/// 所有公共失败均用该类型；字段公开可读，外部也可用下方构造器或结构体字面量创建（供 mock 后端/测试）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreError {
    pub code: ErrorCode,
    /// 可直接展示的简体中文单行说明（不含 CR/LF/Tab，不含密码/令牌/完整 userinfo）。
    pub message: String,
    /// 若根因来自 Win32/WNet，保留原始无符号码；否则 None。
    pub win32_code: Option<u32>,
}
impl CoreError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self;
    pub fn with_win32(code: ErrorCode, message: impl Into<String>, win32_code: u32) -> Self;
}
impl fmt::Display for CoreError { /* 仅输出 message */ }
impl std::error::Error for CoreError {}

pub type CoreResult<T> = Result<T, CoreError>;
~~~

- 错误码从 21 个冻结变体中选择，不再有未列出的公共错误类别；内部错误归 <code>Internal</code> 且也须可读（不得把 backtrace/密钥带入）。<code>message</code> 的具体措辞可按场景变化，但必须为简体中文、单行、可操作建议、脱敏；UI 直接展示 <code>message</code>，CLI 输出 code + message。

### 8.2 挂载后端 trait 与 Windows 实现

~~~rust
/// 后端返回的原始已连接网络驱动器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendConnection {
    pub drive: DriveLetter,
    pub remote_name: String,
}

/// 操作系统挂载原语抽象；生产仅 WindowsBackend，测试用内存 mock。
/// Send + Sync：GUI 可在工作线程经 Arc<WinWebDavService> 调用。
pub trait MountBackend: Send + Sync {
    /// 当前已分配的逻辑盘符中属于候选 D..=Z 的全部盘符（本地盘、光驱、网络盘等，去重）。
    fn occupied_drives(&self) -> CoreResult<Vec<DriveLetter>>;

    /// 当前已连接的网络驱动器（原始信息，不计算 managed），按盘符升序返回更佳但服务会再排序。
    fn list_connections(&self) -> CoreResult<Vec<BackendConnection>>;

    /// 查询某盘符当前连接到的远程名；不是已连接的网络驱动器时返回 Ok(None)。
    /// 其他查询失败返回 Err(CoreError)。
    fn query_connection(&self, drive: DriveLetter) -> CoreResult<Option<String>>;

    /// 使用 WebClient 将规范化 url 映射到 drive；用户名已去首尾 ASCII 空白且非空。
    /// 成功必须保证系统映射已建立；失败按 §6.4 映射错误且不留下映射。
    /// 实现不得把密码写入任何持久介质或日志。
    fn connect(
        &self,
        drive: DriveLetter,
        url: &str,
        username: &str,
        password: &SecretString,
    ) -> CoreResult<()>;

    /// 取消 drive 的网络连接。只由服务在归属校验通过后调用。
    fn disconnect(&self, drive: DriveLetter) -> CoreResult<()>;

    /// 判断托管记录中的规范化 URL 与系统当前报告的远程名是否表示同一连接。
    /// 纯比较：不联网、不改状态。本后端以规范化 URL U 成功 connect 且该连接仍存在时，
    /// 对记录 U 必须返回 true（即使 Windows 报告的是与 U 等价的 WebDAV UNC 或其他形式）。
    /// 无法确认等价时必须返回 false（宁可不卸载）。mock 可按 normalize_url 后相等实现。
    fn remote_matches(&self, recorded_url: &str, current_remote_name: &str) -> bool;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsBackend;
impl WindowsBackend { pub fn new() -> Self; /* ... */ }
impl MountBackend for WindowsBackend { /* 真实 WNet/逻辑驱动器实现 */ }
~~~

- 方法参数已经过服务校验：<code>connect</code> 的 <code>url</code> 是规范化且允许的协议，<code>username</code> 非空，<code>password</code> 可能是空串；后端不负责 <code>allow_http</code>/配置/归属判断。
- mock 单元测试必须能记录调用次数、参数（含收到的密码以便验证明文往返仅限测试内部）、返回预设错误或成功、模拟占用/连接列表，从而验证服务在失败/外部映射/竞态/并发下从不误调用 <code>disconnect</code>。

### 8.3 服务入口

~~~rust
/// 应用服务。默认泛型参数与类型别名让 UI 无需书写泛型。
pub struct WebDavService<B: MountBackend = WindowsBackend> { /* private fields */ }

/// UI/CLI 使用的具体类型别名（= WebDavService<WindowsBackend>）。
pub type WinWebDavService = WebDavService<WindowsBackend>;

impl WebDavService<WindowsBackend> {
    /// 生产入口：真实 WindowsBackend + 默认数据目录 %APPDATA%\WinWebDAV。
    /// 目录不存在不报错；不自动创建文件。
    pub fn new() -> CoreResult<Self>;

    /// 真实后端 + 显式数据目录（测试/工具隔离）；目录可以尚不存在。
    pub fn with_data_dir(data_dir: impl Into<PathBuf>) -> CoreResult<Self>;
}

impl<B: MountBackend> WebDavService<B> {
    /// 显式后端 + 数据目录（mock 单测入口）。
    pub fn with_backend(backend: B, data_dir: impl Into<PathBuf>) -> CoreResult<Self>;

    /// 当前已连接网络驱动器，按盘符升序；包含外部映射并正确标注 managed。
    pub fn list_network_drives(&self) -> CoreResult<Vec<NetworkDrive>>;

    /// 挂载（校验→后端→托管记录）；阻塞调用，可在线程池/工作线程调用。
    pub fn mount(&self, request: &MountRequest) -> CoreResult<MountOutcome>;

    /// 仅卸载本应用托管且远程匹配的映射。
    pub fn unmount(&self, drive: DriveLetter) -> CoreResult<UnmountOutcome>;

    /// 列出配置（按 name、id 升序）。
    pub fn list_profiles(&self) -> CoreResult<Vec<ConnectionProfile>>;

    /// 读取单个配置；不存在返回 PROFILE_NOT_FOUND。
    pub fn get_profile(&self, profile_id: &str) -> CoreResult<ConnectionProfile>;

    /// 新建或更新非敏感配置，返回最终保存值（含 has_saved_password）。
    pub fn save_profile(&self, input: &ProfileInput) -> CoreResult<ConnectionProfile>;

    /// 删除配置及其已保存密文；配置不存在返回 PROFILE_NOT_FOUND。
    pub fn delete_profile(&self, profile_id: &str) -> CoreResult<()>;

    /// 用当前用户 DPAPI 加密并原子保存密码；覆盖旧密文；profile 必须存在。
    pub fn store_password(&self, profile_id: &str, password: &SecretString) -> CoreResult<()>;

    /// 删除已保存密文（幂等：没有密文也成功）；profile 必须存在。
    pub fn forget_password(&self, profile_id: &str) -> CoreResult<()>;
}
~~~

- <code>WinWebDavService</code> 必须可 <code>Send + Sync</code>，所有服务方法接收 <code>&amp;self</code>，可在后台线程通过 <code>Arc&lt;WinWebDavService&gt;</code> 调用；<code>mount/unmount/list/配置读写</code> 均可能做文件或网络 I/O（阻塞）。同一实例上的变更操作由内部互斥串行化，不得出现数据竞态；锁中毒等内部故障转为 <code>Internal</code>，不得跨 FFI panic。
- <code>MountBackend::remote_matches</code> 是纯比较，不联网、不写状态。WindowsBackend 必须保证真实 WebClient 报告的远程名（规范化 URL 或与记录等价的 WebDAV UNC 等形式）与托管记录比较时：自己成功建立且仍连接的映射返回 true，否则 false；不能把无法识别的形式猜成 true。L1 挂载后同一进程与重启后的新进程执行 <code>list</code> 均应为 managed，且 <code>unmount</code> 能成功，这是该方法的实测门禁。mock 可按 <code>normalize_url</code> 相等实现。
- 不提供 <code>mount_profile(id)</code> 这类合并入口；CLI/GUI 从 <code>get_profile</code> 取字段后按 §8.6 构造 <code>MountRequest</code>。不提供读取已保存明文密码的 API。

### 8.4 URL 规范化与校验（<code>normalize_url</code>）

~~~rust
/// 纯函数：不解析 DNS、不联网、不读取系统代理。成功返回规范化 URL。
pub fn normalize_url(input: &str) -> CoreResult<String>;
~~~

规则（实现须逐条满足；对应表驱动单测）：

1. 输入须为 ASCII 可见字符串；先去掉首尾 ASCII 空白字符（空格、<code>\t</code>、<code>\r</code>、<code>\n</code>、<code>\x0b</code>、<code>\x0c</code>）。非 ASCII 字符（包括 Unicode 空白、中文域名/路径、IRI）一律不裁剪并判为 <code>InvalidUrl</code>（v1 要求用户改用 punycode/百分号编码）。空串 → <code>InvalidUrl</code>；处理后的内部空白、控制字符、非 ASCII 字符 → <code>InvalidUrl</code>。
2. 协议识别：若去掉首尾 ASCII 空白后以 ASCII 不区分大小写的 <code>http://</code> 或 <code>https://</code> 开头，取其协议；若形如其他 URI 协议（合法 scheme 字符后跟 <code>://</code>，如 <code>ftp://</code>、<code>file://</code>、<code>dav://</code>、<code>smb://</code>）→ <code>UnsupportedScheme</code>；若不含 <code>://</code>（如 <code>example.com/dav</code>、<code>localhost:8443/dav</code>），默认补 <code>https://</code>。补全后其他解析失败归 <code>InvalidUrl</code>。规范化输出的协议为小写 <code>http</code> 或 <code>https</code>。
3. authority 为 <code>://</code> 后到第一个 <code>/</code>、<code>?</code>、<code>#</code> 或字符串末尾之间的部分，必须非空且不得含 <code>@</code>（禁止 userinfo；遇到 <code>https://user:pass@host/</code> 一律 <code>InvalidUrl</code>，凭据只能走专用字段）。
4. host 必须为以下之一，且规范化为小写：ASCII DNS 名（点分标签，每标签 1–63 个字母/数字/连字符、不以连字符开头或结尾，总长 ≤253；<code>localhost</code> 合法；可接受 punycode 形式）、点分十进制 IPv4 字面量、方括号括起的 IPv6 字面量（必须是合法 IPv6，规范化输出可用 <code>std::net::Ipv6Addr</code> 的压缩小写形式并保留方括号）。不允许空 host、空白、zone id、非 ASCII。host 中不含用户信息。
5. 可选端口：host 后仅可跟一个 <code>:</code> 加纯十进制数字（IPv6 必须用方括号以便区分）；省略端口时采用协议默认端口（http 80、https 443）；存在冒号但为空端口串（如 <code>host:</code>）→ <code>InvalidUrl</code>；数值必须在 1..=65535，否则 <code>InvalidUrl</code>；解析为十进制整数并去掉前导零。http 的 80 与 https 的 443 为默认端口，规范化时省略；其他端口保留为 <code>:数字</code>。
6. 路径：authority 后的第一个 <code>/</code> 起为路径；任何 <code>?</code> 或 <code>#</code> 及其后内容（查询/片段）出现即 <code>InvalidUrl</code>。无路径时规范化为根路径 <code>/</code>。路径只允许 RFC 3986 的 pchar 与 <code>/</code>：未保留字符 <code>A-Z a-z 0-9 - . _ ~</code>、子分隔符 <code>! $ &amp; ' ( ) * + , ; =</code>、<code>:</code>、<code>@</code>，以及百分号转义 <code>%HH</code>（两位十六进制，规范化时十六进制字母转大写；不把保留字符的转义解码，不重新编码其他已允许字符）。反斜杠 <code>\</code>、空格、控制字符、双引号、尖括号、<code>[ ]</code>、<code>^</code>、反引号、<code>{ | }</code>、非 ASCII 及其他字符在路径中 → <code>InvalidUrl</code>。
7. 点段：把路径按 <code>/</code> 分段，任何段恰为 <code>.</code> 或 <code>..</code>（含百分号编码解码后等价于点/双点的形式，实现应对 <code>%2e</code> 大小写不敏感解码后检查）→ <code>InvalidUrl</code>；不做路径穿越消解。连续斜杠与空段除以下尾斜杠规则外保持原样。
8. 尾斜杠：根路径保持 <code>/</code>；非根路径删除末尾一个或多个 <code>/</code>（<code>/dav/</code> → <code>/dav</code>，<code>/dav//</code> → <code>/dav</code>）。输出为 <code>协议://host[:非默认端口]路径</code>，无 userinfo、无查询片段；根 URL 带尾斜杠，非根不带。

标准样例（CLI/core 单测必须覆盖）：

| 输入 | 规范化输出 / 错误 |
| --- | --- |
| <code> example.com/dav/ </code> | <code>https://example.com/dav</code> |
| <code>HTTPS://Example.COM:443/dav/</code> | <code>https://example.com/dav</code> |
| <code>https://example.com</code> | <code>https://example.com/</code> |
| <code>http://Example.com:80/</code> | <code>http://example.com/</code> |
| <code>http://127.0.0.1:8080/dav</code> | <code>http://127.0.0.1:8080/dav</code> |
| <code>https://[::1]:8443/dav/</code> | <code>https://[::1]:8443/dav</code> |
| <code>https://example.com/dav/%7euser</code> | <code>https://example.com/dav/%7Euser</code>（保留转义字符，十六进制大写） |
| <code>ftp://example.com/dav</code>、<code>file:///C:/dav</code> | <code>UNSUPPORTED_SCHEME</code> |
| 空串、<code>https://</code>、<code>https://user:pw@example.com/dav</code>、<code>https://example.com/dav?x=1</code>、<code>https://example.com/dav#f</code>、<code>https://example.com:0/dav</code>、<code>https://example.com:65536/dav</code>、<code>https://example.com:/dav</code>、<code>https://例子.测试/dav</code>、<code>https://example.com/a/../b</code>、<code>https://example.com/a%2e%2e/b</code>、<code>https://example.com/a\b</code>、<code>https://example.com/a b</code> | <code>INVALID_URL</code> |

说明：协议允许但为 http 时 <code>normalize_url</code> 仍成功；是否允许实际挂载由 <code>mount</code> 的 <code>allow_http</code> 决定。保存 http 配置允许，但挂载仍需显式允许。profile 的 URL 身份以规范化后的字符串比较。

### 8.5 错误码稳定字符串与语义

| ErrorCode 变体 | <code>as_str()</code> | 触发条件（服务层） |
| --- | --- | --- |
| InvalidUrl | <code>INVALID_URL</code> | URL 语法/字符/端口/路径等不符合 §8.4 |
| UnsupportedScheme | <code>UNSUPPORTED_SCHEME</code> | 带协议但非 http/https |
| InsecureHttpNotAllowed | <code>INSECURE_HTTP_NOT_ALLOWED</code> | 规范化协议 http 且 <code>allow_http=false</code> |
| InvalidDriveLetter | <code>INVALID_DRIVE_LETTER</code> | 显式盘符解析失败或不在 D–Z |
| InvalidCredentials | <code>INVALID_CREDENTIALS</code> | 用户名去首尾 ASCII 空白后为空或含 NUL/其他控制字符；密码含 NUL |
| InvalidProfile | <code>INVALID_PROFILE</code> | 配置名去首尾 ASCII 空白后为空或超过 128 个 Unicode 标量 |
| ProfileNotFound | <code>PROFILE_NOT_FOUND</code> | 指定 profile_id 不存在 |
| SavedPasswordUnavailable | <code>SAVED_PASSWORD_UNAVAILABLE</code> | 使用 Saved 但无密文，或请求的规范化 URL/用户名与配置不一致 |
| CredentialProtectionFailed | <code>CREDENTIAL_PROTECTION_FAILED</code> | DPAPI 加密失败、密文解密失败或密文格式无效；提示重新输入 |
| DriveInUse | <code>DRIVE_IN_USE</code> | 显式或竞态下盘符已被占用/已是系统卷 |
| NoFreeDriveLetter | <code>NO_FREE_DRIVE_LETTER</code> | 自动模式下 D–Z 无空闲 |
| WebClientUnavailable | <code>WEBCLIENT_UNAVAILABLE</code> | 后端返回/诊断确认 WebClient 服务或 WebDAV 重定向器不可用 |
| AuthenticationFailed | <code>AUTHENTICATION_FAILED</code> | 系统报告凭据/权限/凭据会话冲突类失败 |
| NetworkError | <code>NETWORK_ERROR</code> | 系统报告网络路径不可用、断开、无网络等 |
| MountFailed | <code>MOUNT_FAILED</code> | 其他 WNet 建连失败（含未细分扩展错误） |
| NotManaged | <code>NOT_MANAGED</code> | 卸载目标是外部映射、无记录或记录远程不匹配 |
| NotConnected | <code>NOT_CONNECTED</code> | 卸载目标当前不是已连接网络驱动器 |
| UnmountFailed | <code>UNMOUNT_FAILED</code> | WNet 取消失败（占用/拒绝访问等） |
| ConfigCorrupt | <code>CONFIG_CORRUPT</code> | 配置文件/记录 JSON 损坏、字段非法、版本不支持 |
| ConfigIo | <code>CONFIG_IO</code> | 数据目录/配置文件/密文/托管记录读写或替换失败，或 APPDATA 不可用 |
| Internal | <code>INTERNAL</code> | 未归类的内部故障（锁中毒、invariant 破坏）；仍需中文可读，不泄露敏感信息 |

### 8.6 服务方法语义（规范化行为）

**<code>normalize_url</code>**：严格按 §8.4；不访问网络。

**<code>mount(request)</code>** 按下列顺序执行（顺序决定多个错误同时存在时返回哪一个）：

1. <code>let url = normalize_url(&amp;request.url)?</code>。
2. 若 URL 协议为 <code>http</code> 且 <code>!request.allow_http</code> → <code>InsecureHttpNotAllowed</code>；此步不得调用后端。协议为 <code>https</code> 时 <code>allow_http</code> 被忽略（不产生警告）。
3. 用户名去首尾 ASCII 空白；为空、含 NUL 或控制字符 → <code>InvalidCredentials</code>。密码来源解析：
   - <code>Inline(secret)</code>：使用其内容（允许空串，但不允许含 NUL，否则 <code>InvalidCredentials</code>）。
   - <code>Saved { profile_id }</code>：读取配置；不存在 → <code>ProfileNotFound</code>；请求的规范化 URL 与配置 <code>url</code> 不相等，或清洗后用户名与配置 <code>username</code> 不相等 → <code>SavedPasswordUnavailable</code>（不调用后端，防止把已保存密码误发到改动后的服务器/账号）；无密文 → <code>SavedPasswordUnavailable</code>；DPAPI 解密/读取失败 → <code>CredentialProtectionFailed</code>（或无法读取文件的 I/O 归 <code>ConfigIo</code>，消息均不得含密文/明文）。
4. 盘符决策：<code>Some(d)</code>：若 d 已出现在 <code>backend.occupied_drives()</code> → <code>DriveInUse</code>（系统卷占用的候选同样归此类），不调用 connect。<code>None</code>：从 Z 到 D 降序取第一个不在 occupied 集合中的盘符；没有 → <code>NoFreeDriveLetter</code>。occupied 查询失败原样返回其 CoreError。
5. 调用 <code>backend.connect(drive, &amp;url, &amp;username, &amp;password)</code>。失败直接映射返回（如竞态被占用为 <code>DriveInUse</code>），不得写托管记录。
6. 成功则原子写入/替换该盘符托管记录 <code>{drive, remote_name: url}</code>。写记录失败：尽力调用 <code>backend.disconnect(drive)</code> 回滚，并返回 <code>ConfigIo</code>/<code>ConfigCorrupt</code>（记录文件损坏时不得覆盖）；若回滚失败，消息须说明盘符可能仍映射。成功写入后才返回：
   <code>MountOutcome { drive, url, warnings: if http { vec![InsecureHttp] } else { vec![] } }</code>。
7. 挂载过程中若已有旧记录同盘符（不应发生，因为占用会先失败），成功后覆盖为该次实际记录；失败绝不清除旧记录或外部映射。

**<code>list_network_drives()</code>**：取后端原始网络连接，逐个核对托管记录（记录存在、记录的 <code>remote_name</code> 本身是合法规范化 URL，且 <code>backend.remote_matches(&amp;record.remote_name, &amp;current_raw)</code> 为 true 才 managed=true），按 <code>DriveLetter</code> 升序返回；只读，不修改系统映射或任何状态文件。对无法规范化的外部远程名只展示，不 panic。若后端枚举失败返回其错误；托管记录损坏返回 <code>ConfigCorrupt</code>（在已有系统连接时也不得断开它们）。

**<code>unmount(drive)</code>**：
1. <code>backend.query_connection(drive)?</code>；<code>None</code> → 清理该盘符失效记录（若记录文件损坏则忽略清理），返回 <code>NotConnected</code>。
2. <code>Some(current)</code>：加载托管记录（损坏 → <code>ConfigCorrupt</code>，不调用 disconnect）。无该盘符记录 → <code>NotManaged</code>。记录不存在、记录 URL 非规范化合法串，或 <code>backend.remote_matches(&amp;record.remote_name, &amp;current)</code> 为 false → <code>NotManaged</code>。绝不调用后端 disconnect。
3. 匹配 → <code>backend.disconnect(drive)</code>；失败返回该错误（通常 <code>UnmountFailed</code>），保留记录以便重试。成功则从记录中移除该条并原子写回（写回失败时记录可能残留，下次 list 会判定不匹配/无效并清理；不得把已断开说成失败）；返回 <code>UnmountOutcome { drive }</code>。

**<code>list_profiles/get_profile</code>**：无配置/空目录返回空列表或 <code>ProfileNotFound</code>；文件损坏 → <code>ConfigCorrupt</code>；返回的是副本，不含密码。顺序见 §7.2。

**<code>save_profile(input)</code>**：
- <code>name</code> 去首尾 ASCII 空白：空或 Unicode 标量数 &gt; 128 → <code>InvalidProfile</code>；<code>url = normalize_url(&amp;input.url)?</code>（http 允许保存）；<code>username</code> 去首尾 ASCII 空白后须非空且不含 NUL/控制字符，否则 <code>InvalidCredentials</code>（与挂载一致）。
- <code>id=None</code>：生成新唯一 id，追加；<code>has_saved_password=false</code>（新配置不继承任何密文）。<code>id=Some</code>：查找现有配置，否则 <code>ProfileNotFound</code>；更新字段并保留其密文，<b>仅当规范化 URL 或清洗后用户名发生变化</b>时删除旧密文（删除失败则整体返回错误且不留下可用旧密文）。名称/盘符偏好变化不影响密文。id 不可由调用者改为其他已有 id；<code>ProfileInput.id</code> 仅作精准定位。
- 先写密文删除（若需要）再原子写 config，返回最终 <code>ConnectionProfile</code>。无法写配置 → <code>ConfigIo</code>；原配置损坏 → <code>ConfigCorrupt</code>。

**<code>store_password(id,password)</code>**：查配置（不存在 <code>ProfileNotFound</code>），DPAPI 加密 UTF-8 字节并原子替换 <code>secrets\&lt;id&gt;.dpapi</code>。加密/写失败 <code>CredentialProtectionFailed</code> 或 <code>ConfigIo</code>，旧密文若存在保持可用（原子替换）。空字符串也允许保存（可表示确实为空的密码）；调用者无需 trim。成功不改变 config 内容。

**<code>forget_password(id)</code>**：查配置（不存在 <code>ProfileNotFound</code>）；删除密文文件，若不存在直接成功；删除失败（非 NotFound）→ <code>ConfigIo</code>。不修改 config。

**<code>delete_profile(id)</code>**：查配置（不存在 <code>ProfileNotFound</code>）；先删除其密文（若有，删除失败 → <code>ConfigIo</code> 且配置尽量保持不变），再原子写回移除该条目的 config；成功后该 id 的密文不存在、不再可查。

### 8.7 脱敏、Debug 与内存清零

- <code>SecretString</code> 的 <code>Debug</code> 固定输出占位不含内容；不实现 <code>Display</code>、<code>Serialize</code>、<code>Deref&lt;Target=str&gt;</code> 等可能被无意打印/格式化的 trait；只能显式 <code>expose_secret()</code>。其 <code>Clone</code> 产生独立副本，各自 Drop 清零；<code>PartialEq</code> 可用于测试，不用于日志。
- <code>PasswordSource</code>/<code>MountRequest</code> 的自动 Debug 依赖 SecretString 脱敏，输出了解为 <code>Inline(SecretString("&lt;redacted&gt;"))</code> 即可，绝不出现原值。任何核心结构不把密码拼入 <code>CoreError.message</code>、HTTP/URL、文件路径或 Display。
- 密码来源为 <code>Saved</code> 时，明文只在 core 栈/SecretString 短暂存在并传给后端；不返回给 UI/CLI。UI 输入密码框只读取到内存后立即构造 SecretString；CLI 读取 stdin/env 后立即构造并尽快释放原始缓冲。
- <code>SecretString::expose_secret</code> 因 <code>MountBackend</code> 是公共 trait 而必须公开；其文档注释必须警告禁止记录/持久化。内部清零为“尽力而为”，不宣称能抵御同用户管理员/内存转储/恶意调试器。

## 9. <code>winwebdav-cli</code> 契约（冻结）

### 9.1 命令语法

~~~text
winwebdav-cli --help | -h
winwebdav-cli --version | -V
winwebdav-cli list
winwebdav-cli mount <URL> --username <NAME> [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli mount --profile <PROFILE_ID> [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli unmount <DRIVE>
~~~

- 用户名、URL 等值以独立 argv 元素传递；选项可用空格分隔形式（如 <code>--drive W:</code>）；实现可额外接受 <code>--drive=W:</code> 但文档示例用空格形式。除两个顶层 <code>--help/-h</code>、<code>--version/-V</code> 外不要求短选项。未知命令/选项、重复单值选项、缺失必填值/位置参数、URL 模式同时给 <code>--profile</code> 或缺少 <code>--username</code>、<code>--password-stdin</code> 与 <code>--password-env</code> 同时出现，均为用法错误退出码 2。
- <code>mount</code> 两种模式互斥：
  - **直接模式**：位置参数 URL；<code>--username</code> 必填（值由 core 去首尾 ASCII 空白后校验）；<code>--drive</code> 可选，缺省即 <code>drive=None</code> 自动；密码来源见 §9.2，未给来源则 <code>Inline(SecretString::new(""))</code>（空密码）。
  - **配置模式**：<code>--profile &lt;PROFILE_ID&gt;</code>；用 <code>WinWebDavService::get_profile</code> 取 <code>url</code>、<code>username</code>、盘符偏好：未给 <code>--drive</code> 时 <code>Auto → None</code>、<code>Fixed(d) → Some(d)</code>；给 <code>--drive</code> 则覆写。密码来源：给了 stdin/env 则用对应 <code>Inline</code> 覆写；未给则固定用 <code>PasswordSource::Saved { profile_id }</code>（即便无保存密码也交给 core 返回 <code>SAVED_PASSWORD_UNAVAILABLE</code>，CLI 不自行用空密码回退）。
  - 两种模式均把 <code>--allow-http</code> 原样映射到 <code>MountRequest.allow_http</code>（未给为 false）。
- <code>unmount &lt;DRIVE&gt;</code>：位置参数盘符用 <code>DriveLetter::parse</code>；语义校验失败按核心错误 <code>INVALID_DRIVE_LETTER</code> 退出 1（不是用法错误 2）。<code>list</code> 无参数（多余参数用法错误）。
- CLI 不接受 <code>--password</code>、<code>-p</code> 等明文密码选项，也不把 URL/用户名之外的位置参数当密码；未知选项报用法错误且错误文本不回显其后的值。

### 9.2 密码来源精确语义

1. <code>--password-stdin</code>：从标准输入读至 EOF 的全部字节，必须为 UTF-8（否则用法错误退出 2，提示无法解码且不打印内容）；去掉末尾至多一个行结束符：先 <code>\r\n</code> 作为一个整体去掉，否则若末尾为单个 <code>\n</code> 或 <code>\r</code> 去掉该一个字符；其余字符原样（包括空格、Tab、内部换行、非 ASCII 密码）。随后构造 <code>SecretString</code>。EOF 为空即空密码（之后由 core 校验/服务器认证决定）。
2. <code>--password-env &lt;VAR&gt;</code>：读取环境变量 <code>VAR</code> 的 Unicode 值，原样（不去空格/换行）构造 <code>SecretString</code>；变量未定义或值非 Unicode 属用法错误退出 2，不在错误中打印值。空环境变量值为空密码。
3. 已保存配置：见 §9.1，只有 core 解密；CLI 不读取密文文件。
4. 原始 stdin/环境变量/命令行缓冲在构造后不再使用，不做任何回显/记录；错误信息、帮助、版本输出绝不包含密码。

### 9.3 输出、警告与退出码（脚本稳定接口）

- 输出统一 UTF-8 + LF；诊断不进 stdout。除成功结果行、帮助、版本外，不输出其他内容到 stdout；失败时 stdout 必须为空（不得先打印 MOUNTED 再报错）。实现不得输出 ANSI 转义色码。

| 命令/情况 | stdout | stderr | 退出码 |
| --- | --- | --- | --- |
| <code>list</code> 成功 | 每个当前网络驱动器一行：<code>&lt;DRIVE&gt;\t&lt;managed\|external&gt;\t&lt;REMOTE_NAME&gt;</code>，按盘符升序；无连接则零行 | 空 | 0 |
| <code>mount</code> 成功 | 恰一行：<code>MOUNTED\t&lt;DRIVE&gt;\t&lt;CANONICAL_URL&gt;</code> | 空；若为已允许的 http，至少一行警告（见下） | 0 |
| <code>unmount</code> 成功 | 恰一行：<code>UNMOUNTED\t&lt;DRIVE&gt;</code> | 空 | 0 |
| 核心操作失败 | 空 | <code>ERROR\t&lt;ErrorCode::as_str()&gt;\t&lt;message&gt;</code> 一行 | 1 |
| 用法/参数/输入编码错误 | 空 | <code>ERROR\tUSAGE\t&lt;中文单行说明&gt;</code> | 2 |
| <code>--help/-h</code>、<code>--version/-V</code> | 帮助/版本文本 | 空 | 0 |

- <code>DRIVE</code> 用 <code>DriveLetter</code> 的 Display（如 <code>W:</code>）。<code>managed|external</code> 小写固定词；<code>REMOTE_NAME</code> 为服务返回原始远程名。帮助文本为简体中文，须列出全部命令/选项、密码仅可来自 stdin/env/已保存配置、退出码 0/1/2、HTTP 警告、示例（用占位符，不含真实凭据）。
- 警告：当且仅当本次请求规范化协议为 <code>http</code> 且用户传了 <code>--allow-http</code> 时，CLI 必须在调用挂载前向 stderr 打印至少一行：
  <code>WARNING\tINSECURE_HTTP\t&lt;单行中文说明：明文 HTTP 可能泄露用户名、密码与数据，请仅在可信网络使用&gt;</code>。
  若之后挂载成功 stdout 仍只有 MOUNTED 行；若失败则仍有警告行加 ERROR 行。HTTPS 不产生警告。即使 core 自身也会返回 <code>MountWarning::InsecureHttp</code>，CLI 只输出一次为佳（至少一次且不重复刷屏）。<code>--allow-http</code> 配 https 不警告。
- <code>--version</code> 输出恰一行 <code>winwebdav-cli &lt;APP_VERSION&gt;</code>。顶层 <code>--help</code> 退出 0；<code>winwebdav-cli mount --help</code> 可选支持，若实现须退出 0 且展示 mount 用法。
- CLI 不创建/修改/保存配置或密文；<code>mount</code> 仅可能写托管记录，<code>unmount</code> 更新托管记录，<code>list</code> 只读，不清理或改写记录（失效记录由后续 unmount 清理或在同盘符成功挂载时覆盖）。除 core 的挂载网络访问与文件 I/O 外不访问外网/遥测。

## 10. GUI 调用边界（<code>winwebdav-app</code>）

### 10.1 允许与禁止的调用

- **只允许**：<code>winwebdav-core</code> 公共 API（通过 <code>WinWebDavService</code> 与 §8 类型/错误）；Win32 用户界面 API（窗口、控件、Common Controls、DPI、消息循环、字体绘制、剪贴板、Shell 打开资源管理器）、标准库线程/通道/同步。打开资源管理器可用 <code>ShellExecuteW</code> 启动系统 <code>explorer.exe</code> 定位盘符；这是唯一允许的外部进程，且不得带凭据。
- **禁止**：在 app 内直接调用 WNet/mpr.dll、DPAPI、读写 <code>config.json</code>/密文/<code>mounts.json</code>、自己实现 WebDAV/HTTP、调用 <code>net.exe</code>/PowerShell/wscript/外部挂载器、读取进程环境变量取密码或把密码放进命令行。禁止引入 WebView2/Electron/Qt 等需额外运行时的框架。
- GUI 只消费 <code>ConnectionProfile</code> 等返回值，不读取密文，不显示已保存密码明文；<code>has_saved_password=true</code> 时可用占位文字（如“已保存密码（留空沿用）”）而非密码本身。

### 10.2 状态与交互流程（行为边界）

1. **启动**：创建 <code>WinWebDavService::new()</code>；即使返回错误也不崩溃，窗口显示可读错误并允许在修复环境后刷新重试。创建工作线程后请求刷新列表与配置；窗口标题含 <code>WinWebDAV v{APP_VERSION}</code>，不隐藏错误为空白列表。
2. **列表**：显示 <code>list_network_drives</code> 结果的盘符、远程名、归属（托管/外部）；外部项只读且断开按钮禁用或点击由 core 以 <code>NOT_MANAGED</code> 拒绝，前端不得绕过。刷新按钮重新查询；正在加载或操作时可按 FR-13 管理控件状态。
3. **编辑/选择配置**：选择列表中的配置后回填名称、URL、盘符偏好（自动或固定）、用户名、<code>remember_password</code> 勾选状态取 <code>has_saved_password</code>；密码框清空，不读取密文。直接输入时可新建配置；名称空/超长、URL 非法由 core 返回 <code>INVALID_PROFILE</code>/URL 错误，在状态区显示中文消息。
4. **连接**（点击时快照当前字段）：
   - URL 为 <code>http://</code>（按规范化或前缀判断；最终以 core 为准）时先弹中文风险确认：说明明文 HTTP 可能泄露凭据与内容、可能被系统策略阻止。取消 → 不调用服务、不改变映射；确认 → 请求 <code>allow_http=true</code>。HTTPS 不弹该确认。最终若因边界判断失误传了 false 得到 <code>INSECURE_HTTP_NOT_ALLOWED</code>，应提示并可按确认流程重试。
   - 密码框非空 → <code>PasswordSource::Inline(摘取后的内存密码)</code>。密码框为空：仅当当前选中配置存在、<code>has_saved_password=true</code>，且表单的规范化 URL 与用户名与所选配置一致时用 <code>PasswordSource::Saved { profile_id }</code>；否则用 <code>Inline(空)</code>（core 对不匹配的 Saved 仍会拒绝，前端判断只是体验优化）。若名称无效但密码为 Inline，连接仍可进行（不因保存配置失败阻止临时挂载）。
   - 盘符下拉：<code>自动</code> → <code>drive=None</code>；固定项 → <code>Some(DriveLetter)</code>。禁用重复提交，后台线程调用 <code>mount</code>；返回结果经线程安全通道/自定义窗口消息回 UI 线程。
   - 成功后：刷新列表，状态显示已挂载到实际盘符（可能不是用户指定，如自动选择结果）；若请求带 <code>MountWarning::InsecureHttp</code> 或此前已确认 HTTP，在状态区保留可见的 HTTP 风险提示（不仅弹一次确认）。若用户勾选“记住密码”且本次为 <code>Inline</code> 的新输入：在挂载成功后保存配置（必要时先 <code>save_profile</code> 取得 id）再调用 <code>store_password</code>；只有成功挂载后才执行。保存凭据失败不得把已成功挂载说成失败：保留映射并显示“已挂载，但保存密码失败：{message}”。若使用 <code>Saved</code> 且勾选保持不变无需重存；若用户取消勾选，在保存配置/连接成功后调用 <code>forget_password</code> 清除旧密文。连接失败绝不保存新密码。
5. **保存配置**：(新建时 <code>id=None</code>，选中时 <code>id=Some(profile.id)</code>) 调 <code>save_profile</code>；成功后若勾选“记住密码”且密码框非空 → <code>store_password(saved.id, Inline密码)</code>；若未勾选 → <code>forget_password(saved.id)</code>（即使无密文也幂等）；若勾选但密码框为空：旧配置原有密文则保留（除非 core 因 URL/用户名变化已清除），新配置没有可保存密码则提示用户输入密码或不勾选。更新身份后自动清除密文是 core 保证，UI 刷新 <code>has_saved_password</code> 与勾选状态。配置保存与密码保存是两个可分别报告的步骤，不伪装成单一原子操作。
6. **断开**：只对选中且 managed=true 的项启用；后台调用 <code>unmount(drive)</code>；成功刷新列表，失败显示中文错误并保留列表真实状态；外部项永不调用。
7. **打开资源管理器**：对选中已映射盘符调用系统 Shell 打开 <code>W:\</code> 根；未映射/不存在时提示错误即可，不自动挂载。
8. **关闭**：不主动卸载仍在使用映射（映射属系统会话，用户可再次打开应用管理），正在执行的线程不得阻止进程正常退出或导致崩溃；窗口销毁时释放 GDI/用户对象，密码缓冲随 SecretString Drop 尽力清零。

### 10.3 线程与消息边界

- <code>WinWebDavService: Send + Sync</code>（由 trait 约束与内部互斥保证）；GUI 用 <code>Arc&lt;WinWebDavService&gt;</code> 交给工作线程，按操作创建线程或使用单一工作队列；禁止在 UI 线程直接执行 <code>mount/unmount</code> 及可能阻塞的列表/配置 I/O（以满足 FR-13 响应性与防重复）。工作线程不得直接操作 HWND/控件；结果用 <code>PostMessageW</code> 自定义消息或通道唤醒 UI 线程后更新。
- UI 应在提交时禁用相关按钮/表单或使用 generation 标记，确保一次在途操作只对应一次服务调用；新结果按请求序号丢弃过期回调。服务内部串行化是第二道防线，不是重复提交的替代。
- GUI 必须处理 work 线程失败（含 panic 捕获后转用户可读错误），不得让工作线程崩溃拖垮进程；关闭窗口时忽略迟到消息，不访问已销毁窗口。

### 10.4 GUI 必检最小清单（供 ui-dev/verifier）

- 原生 Win32 窗口与控件：URL 编辑框、盘符下拉（自动 + D:–Z: 或可用项）、配置名/用户名编辑框、密码编辑框（<code>ES_PASSWORD</code>）、记住密码复选框、配置列表/下拉、保存配置、连接、断开、刷新、打开资源管理器、状态/消息区域。
- 默认焦点/合理初始状态；Tab 顺序合理；Enter 默认触发连接或界面声明的默认按钮（避免焦点在密码框误触发断开）；Esc 不崩溃可关闭。DPI 感知（至少 system aware；推荐 per-monitor v2）；字体在常见 DPI 下可读、按钮/标签不被截断。
- 启动时不弹控制台；不使用外部资源文件；错误信息来自 <code>CoreError.message</code>，不自行拼接原始异常/密码。

## 11. 后果、风险与缓解

| 风险/后果 | 影响 | 缓解/验证 |
| --- | --- | --- |
| 依赖 WebClient 运行与系统策略 | 服务停止则无法挂载；<code>BasicAuthLevel=1</code> 阻止 HTTP Basic；默认约 50 MB 单文件上限 | 默认 HTTPS；结构化 <code>WEBCLIENT_UNAVAILABLE</code>/认证错误与中文建议；README 故障排查列明策略名与“不在应用内修改，需管理员自行评估”；AC-14/17 与文档核对 |
| WNet 凭据传递细节随 WebClient 行为而异 | 用户名/密码可能无法按预期送达或返回扩展错误 | WindowsBackend 封装，仅内存传递；t4 在本地夹具上实测 stdin/env/保存密码三路径；发现系统障碍报告队长，不改用 argv/注册表 |
| 实际原始错误码与表不完全一致 | 错误归类偏差 | §6.4 最小集合 + 未列归 MOUNT_FAILED/UNMOUNT_FAILED 并保留 win32_code；在真实 L1 负例中记录实际码并补充纯映射测试，不把失败伪造成成功 |
| 外部映射保护失效或误卸载 | 用户已有 Z: 等被断开，严重破坏 | 三重防线：应用层只显式断开 managed 项；服务归属/远程比对才调用后端；测试前后 Z 查询不变量 + mock 断言不调用 disconnect；不提供 force 接口 |
| 记住密码泄露 | 凭据被同机其他用户/文件窃取 | 默认不保存；仅当前用户 DPAPI、UI 显式勾选；config/日志/错误/argv 无明文；密钥文件位于用户配置目录；限制：同一 Windows 用户下的恶意程序/管理员可解密，属 DPAPI 固有边界，文档说明 |
| 配置/密文损坏或写失败 | 丢失偏好、半写文件、误报成功 | 原子写、读取校验、独立错误码；挂载成功但记录失败时回滚；测试临时目录 + 损坏样例 |
| 多进程并发写配置 | 最后写入覆盖 | v1 明确不保证并发多实例写；单进程服务互斥；建议用户同一时间用一个实例；测试不使用并发写作为通过条件 |
| 自举工具链/GNU 链接问题 | 无法构建或链接 windows-sys | t3 优先 rsproxy 用户级 GNU；卡住立即报告；若确实无法满足再按变更流程评估，不静默安装未授权组件或改用需 C 编译器的重框架 |
| 真实 123pan 服务波动/权限限制 | L2 无法完成或部分操作不支持 | 与 L1 分层，不混用结论；脱敏记录实际最高步骤与阻塞；测试仅用专用临时目录，不碰账号其他数据/Z: |
| v1 假设非 ASCII URL 不支持 | 部分用户地址含中文路径无法直接输入 | 文档列为已知限制，建议使用 punycode/百分号编码；后续版本可扩展 |

## 12. 契约落地与核查清单

- **t3（骨架）**：在 <code>winwebdav-core</code> 根级导出 §8 全部名称/签名（含泛型默认、type alias、21 个 ErrorCode、trait 方法、构造器）；占位实现可在未完成处返回 <code>Internal</code> 以便编译，但类型、as_str、Display/Debug 脱敏与 normalize 等纯逻辑应尽早稳定；三个 crate 编译、测试可运行。
- **t4（core/CLI）**：逐条实现 §6–§9；纯函数错误映射与 URL 表驱动单测；mock 验证编排顺序与不误卸载；真实 DPAPI 往返；CLI 输出/退出码按 §9.3。任何签名无法实现或需要变更 → 先通知队长与 ui-dev，不得只改代码不改契约。
- **t5（GUI）**：只用 <code>WinWebDavService</code> 与 §8 类型，不触碰 WNet/DPAPI/状态文件；按 §10 实现控件、后台线程、防重复、配置/记住密码流程、只读外部项与 Explorer 打开；Windows 子系统单文件 exe。
- **t6（验证）**：按 requirements §8 的 AC-01..AC-26 执行；L1 为主，Z: 不变量与临时资产清理逐项留证；L2 脱敏最终兼容性单列；未验证/阻塞不写成通过。
- **评审/变更**：本文与 requirements 共同构成 v1 基线；实现阶段的局部内部模块调整无需改 ADR，但凡触及公共项、错误语义、输出格式、数据 schema 或安全边界，必须先同步修订本文并通知受影响实现者与队长。
