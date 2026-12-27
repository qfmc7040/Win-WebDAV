# ADR-0003：WinWebDAV v2 — 应用内 WinFsp 虚拟盘、双模式、真实容量、托盘自启与安装

| 项目 | 内容 |
| --- | --- |
| 状态 | 已采纳并冻结（Accepted / Frozen，v2 开发与验收的共同契约基线） |
| 日期 | 2026-12-27 |
| 决策范围 | v2 挂载模式、<code>winwebdav-fs</code> 对外 API、<code>winwebdav-core</code> v2 服务扩展、2A 容量、托盘/关闭/自启/5C 生命周期、CLI v2、安装/升级/卸载与许可、文件归属与 v1 兼容 |
| 关联需求 | [requirements-v2.md](requirements-v2.md)（v2 可测验收项）；历史基线 [requirements.md](requirements.md)、[ADR-0001](adr-0001-mount-architecture.md)、[ADR-0002](adr-0002-network-location-and-capacity.md) |
| 后续实现 | t3/t4 <code>winwebdav-fs</code>；t5/t6 <code>winwebdav-app</code>；t7 <code>winwebdav-core</code> 双模式产品集成；t8 <code>release-dev</code> 安装程序；t9 独立验证；t10 README；t11 独立评审 |
| 变更规则 | 本文第 3–12 节冻结的公共名称、字段、字符串、CLI 语法/输出、状态文件 schema 与生命周期语义不得由实现者静默更改；确需变更时先通知队长（architect 复核）并同步修订本文、requirements-v2 与受影响测试。第 14 节列出的假设在被实测确认/否定前不得写成事实 |

> 本文只冻结契约，不包含业务实现。Rust 签名用于编译期对齐，方法体由下游实现；文件/模块内部布局可调整，但第 5、7 节列出的公共项必须从各自 crate 根导入，名称、字段、签名与语义以本文为准。

## 1. 决策摘要

1. **v2 默认使用应用内 WinFsp 虚拟盘**：<code>winwebdav-fs</code> 在应用进程内实现 WebDAV 文件系统引擎，经官方安装的 WinFsp 2.2 呈现为 Windows 本地卷盘符；数据面不经过 WebClient/WNet，也不要求 <code>mounts.json</code>。**WebClient（WNet）保留为显式选择的兼容回退模式**，v1 的映射、网络位置快捷方式与归属保护继续有效。
2. **模式必须显式，绝不静默切换**：WinFsp 2.2 不可用、版本不符、驱动/加载失败时，WinFsp 模式返回新错误码 <code>WINFS_UNAVAILABLE</code> 并在中文消息中提示安装 WinFsp 或显式改用 WebClient 模式；不自动调用 WNet。反过来 WebClient 失败也不自动切到 WinFsp。
3. **<code>winwebdav-fs</code> 只管理自己创建的虚拟盘**：<code>VirtualDiskManager</code> 持有存活主机表，<code>unmount</code> 只停止表内自己的虚拟盘；不在表内的盘符绝不调用 WinFsp 停止/卸载接口。盘符仅 D:–Z:，自动模式沿用 Z→D 取第一个空闲候选，占用检测覆盖本地卷、光驱、外部网络映射与自身存活虚拟盘。
4. **v1 公共 API 冻结不变，v2 只做加法**：<code>WebDavService</code> 原有 <code>mount/unmount/list_network_drives</code> 与配置/凭据方法保持 v1 语义与错误码；新增 <code>mount_v2/unmount_v2/list_drives/shutdown</code> 及 <code>MountMode</code> 等类型。<code>ErrorCode</code> 只追加 <code>WinFspUnavailable = "WINFS_UNAVAILABLE"</code>，其余 21 个变体与字符串不变。GUI/CLI 仍只调用 <code>winwebdav-core</code> 公共 API。
5. **2A 真实容量**：只有同一成功 <code>propstat</code> 中 RFC 4331 <code>DAV:quota-used-bytes</code> 与 <code>DAV:quota-available-bytes</code> 同时有效时，才报告 <code>Known{total_bytes=used+available, used_bytes=used, free_bytes=available}</code>；空/缺失/单值/非法/溢出/总和为 0 一律 <code>Unknown</code>。123pan 实测空配额保持未知，绝不回退到 C:、绝不用 0 或占位大小冒充真实配额。WinFsp 卷信息对未知返回 total=0、free=0（OS Explorer 可能不显示容量条或显示 0 字节，属显示限制）；GUI/CLI 必须用 <code>容量未知（服务端未提供配额）</code> 等真实文字，不展示本地盘回退值。
6. **原生 Win32 托盘与关闭策略**：常驻托盘图标，关闭按钮弹原生任务对话框：最小化到托盘 / 直接关闭 / 取消 + “记住我的选择”（仅前两项可记住）；设置存 <code>%APPDATA%\WinWebDAV\ui.json</code>，可恢复为每次询问。最小化只隐藏窗口、进程/托盘/挂载继续；直接关闭与托盘“退出”走统一安全退出：先完成本实例子盘的卸载，失败则保留进程并显示错误，不假装成功。
7. **开机自启与 5C**：HKCU <code>Software\Microsoft\Windows\CurrentVersion\Run</code> 的值名 <code>WinWebDAV</code>，数据为带引号的当前 EXE 绝对路径加 <code> --minimized-to-tray</code>；默认关闭，仅用户勾选写入。仅在 GUI 以 <code>--minimized-to-tray</code> 启动时执行 5C：只对 ui.json 中标记为上次仍挂载、配置存在、规范化 URL 为 HTTPS 且 <code>has_saved_password=true</code> 的配置，按其记录的模式用 DPAPI Saved 密码重挂；不自动挂载未保存密码、明文 HTTP 或从未实际挂载的配置；失败只做托盘气泡/状态非阻塞提示，不自动改模式。显式卸载、取消记住密码、删除配置及**成功完成的显式退出（直接关闭或托盘退出）**清除相应/全部自动重挂记录；Windows 注销/关机、崩溃或强杀不清理记录，供下次登录重挂。
8. **安装程序 7B**：交付 <code>dist/WinWebDAV-Setup.exe</code>，按机器安装到 <code>%ProgramFiles%\WinWebDAV</code>；内嵌并安装**未经修改**的官方 <code>winfsp-2.2.26323.msi</code>（SHA-256 <code>36ce01f9…</code>）及 WinFsp GPLv3+FLOSS 例外许可原文/来源声明；已装合适 WinFsp 不重复安装，不自动卸载共享 WinFsp，不默认开启自启；开始菜单创建快捷方式；卸载默认保留用户数据，可选显式清理；应用运行时仍不写 HKLM、不提权。
9. **许可与归属**：项目 MIT；WinFsp 为 GPLv3 + FLOSS 例外（须保留版权声明与仓库链接，且不得与专有软件混合分发）；<code>winfsp</code>/<code>winfsp-sys</code> crate 为 LGPL-3.0-only，发布物必须一并履行其声明/源码提供义务。旧 <code>config.json</code>、<code>secrets</code>、<code>mounts.json</code> 格式与 v1 96 项测试基线保持兼容；v2 新状态只写 <code>ui.json</code>。

## 2. 背景、与 v1 的关系及范围

### 2.1 为什么新增应用内虚拟盘

v1 以系统 WebClient 为数据面，满足“非管理员、单文件、不装驱动”，但用户实测暴露三类硬限制：

- **容量不真实**：WebClient 在服务端不提供配额时把映射盘容量回退成系统盘 C: 的数字（ADR-0002 实测 123pan）；本应用无法让它显示真实网盘配额，只能披露。
- **系统策略与兼容性不可控**：单文件约 50 MB、<code>BasicAuthLevel</code>、WebClient 服务/提供程序状态等决定成败，v1 只能如实报错。
- **体验受限**：映射是网络驱动器，且 v1 无托盘、无关闭策略、无自启/自动重挂。

v2 在应用进程内实现 WebDAV 引擎与 WinFsp 文件系统，可直接按 RFC 4331 读取真实配额并填充卷信息，数据面不依赖 WebClient 服务或其中约 50 MB 策略；代价是运行时依赖官方 WinFsp 驱动，由安装程序在需要时以管理员权限安装。WebClient 模式保留，供未安装 WinFsp、兼容旧行为或排障时**显式**使用。

### 2.2 与 v1 冻结文档的关系（只做增量，不改旧文档）

<code>docs/adr-0001-mount-architecture.md</code>、<code>docs/adr-0002-network-location-and-capacity.md</code>、<code>docs/requirements.md</code>、<code>docs/test-plan.md</code>、<code>docs/verification.md</code>、<code>docs/review.md</code> 是 v1（0.1.0）的历史冻结记录，本任务**不修改**它们。v2 实现与验收以本文和 <code>docs/requirements-v2.md</code> 为准；仅在下表列出的决策点由 v2 取代/扩展 v1，其余 v1 规则继续适用。

| v1 冻结内容（历史有效） | v2 决定（仅对 v2 生效） |
| --- | --- |
| ADR-0001 §1、§3.2：不选 WinFsp、不捆绑驱动 | v2 默认选应用内 WinFsp 虚拟盘；官方 WinFsp 2.2 MSI 由安装程序按需安装，应用运行时仍不提权、不写 HKLM |
| requirements M02、FR-10、FR-11：只经 WebClient/WNet 挂载 | v2 默认 WinFsp；v1 的 WebClient 路径、归属状态机与错误码在 <code>mount_v2(mode=WebClient)</code>/v1 方法中原样保留 |
| requirements §3.3：不捆绑 WinFsp、关闭不卸载、无托盘/无开机启动 | v2 安装包随附官方 WinFsp MSI；GUI 有托盘/关闭策略/自启；显式退出安全卸载本实例盘符；v1 文档仍描述 0.1.0 行为 |
| ADR-0001 §8：公共 API、ErrorCode 21 个变体冻结 | v2 不改 v1 名称/字段/签名/语义；只追加第 7 节 v2 类型、方法、<code>ErrorCode::WinFspUnavailable</code>；第 8.5 节“不再有不列出的公共错误类别”由本文第 7.4 节扩展表更新 |
| ADR-0001 §7.1：仅 core 访问数据目录 | v2 继续：core 独占 config.json/secrets/mounts.json；<code>ui.json</code> 明确归 GUI 独占（新文件，core/CLI 不读写） |
| requirements FR-17：app/cli 只调 core 公共 API，core 仅系统 API/纯 Rust 依赖 | 继续：app/cli 不直接链接 <code>winwebdav-fs</code>/winfsp；依赖方向为 app/cli → core → winwebdav-fs → winfsp 绑定；GUI 额外直接读写自己的 ui.json 与 HKCU Run |
| requirements §3.3：无自有协议栈 | v2 的 <code>winwebdav-fs</code> 内含应用内 WebDAV 客户端引擎（PROPFIND/GET/Range/PUT/MKCOL/DELETE/MOVE 等）；不承诺完整 RFC 4918（锁、版本、ACL 等不在范围） |
| requirements 96 项测试与 mounts.json v1 安全 | 全部保留；v2 只追加测试；WinFsp 挂载不写 mounts.json |

### 2.3 范围

**Must（v2）**：应用内 WinFsp 读写虚拟盘（真实服务与本地夹具验证）；默认模式与显式 WebClient 回退；2A 容量；统一 core v2 服务/CLI/GUI；原生 Win32 托盘、关闭弹窗、记住与恢复；HKCU Run 自启、<code>--minimized-to-tray</code>、5C；安装程序与许可；旧测试/旧数据兼容；独立验证与文档。

**Out of scope / 已知边界**：不实现 Windows 服务或跨进程常驻宿主；不提供跨进程卸载/控制另一个进程的虚拟盘；不接管/卸载外部映射或其他进程/其他软件的本地卷；不绕过证书校验；不修改/重打包/绕过官方 MSI 签名与 UAC；不自动修改 WebClient 策略；不承诺所有 WebDAV 服务器、NTLM/Negotiate/Digest/客户端证书、大于实测限制的大文件或任意随机写；不提供多用户共享、UNC 挂载、文件夹挂载、离线缓存/同步/锁/版本；不提供多个 GUI 实例的协调 IPC；不对 WinFsp 或 winfsp crate 的许可作法律意见（发布前由 release/reviewer 复核，见第 11、14 节）。

### 2.4 环境事实与冻结时未重新探测的输入

以下为本契约依据的已知事实（来自任务输入/现有仓库；标注“实测”者为已有证据，其余为待验证假设 H1–H14 见第 14 节）：

- 工作区 Windows 11 x64 build 26300，当前会话非管理员；WinFsp 2.2 已安装于 <code>E:\WinFsp</code>（WinFsp.Launcher Running；<code>winfsp-x64.dll/.sys</code> 位于其 SxS bin 目录）。MSVC Rust 1.101.0-x86_64-pc-windows-msvc 已安装，产品构建由 t2 迁移至 MSVC。
- <code>vendor/winfsp/winfsp-2.2.26323.msi</code>：2,220,032 字节，SHA-256 <code>36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19</code>（本 ADR 冻结时用 sha256sum 复核）；<code>vendor/winfsp/LICENSE.txt</code> 36,658 字节，含 GPLv3 全文与 FLOSS 例外及版权声明。两者必须保持原字节。
- <code>crates/winwebdav-fs</code> 目前是独立实验工作区，已有 <code>dav.rs</code>（PROPFIND/GET/Range/PUT/MKCOL/DELETE/MOVE、配额解析初版）、<code>tree.rs</code>（虚拟路径与防穿越）、探针 binary；尚无真实 FileSystemContext/WinFsp 虚拟盘、无 <code>build.rs</code>。产品 workspace 目前只含 core/cli/app，由 t7 并入。
- <code>winfsp</code> 绑定 crate 版本 <code>0.13.3+winfsp-2.1</code>，<code>winfsp-sys 0.12.2+winfsp-2.1</code>（仓库 <code>vendor/winfsp-sys</code> 本地 patch）；Cargo.toml 标注两者 <code>LGPL-3.0-only</code>。vendor 的 winfsp-sys 带有 2.1 时代的 DLL/导入库/头文件，仅用于编译链接，**不是**产品运行时依赖。
- 当前产品 0.1.0 在 MSVC 下的回归基线为 96 项测试（t2 报告口径；最终以 <code>cargo test --workspace</code> 实际输出为准）。仓库中 <code>#[test]</code> 标记总数不等于运行用例数，不在本文推导。
- 真实服务 <code>https://webdav.123pan.cn/webdav</code> 仅按用户授权用于测试；凭据只经运行时环境变量/stdin 传入，绝不写入源码、脚本、文档、测试、日志、报告、截图或团队消息。

## 3. v2 架构与 crate 边界

~~~text
+---------------------------+          +-----------------------------+
| WinWebDAV.exe (Win32 GUI) |          | winwebdav-cli.exe           |
| 托盘/关闭弹窗/自启/5C     |          | 参数解析/stdin|env/信号     |
| 独占 ui.json + HKCU Run   |          | (不读写 ui.json/状态文件)   |
+-------------+-------------+          +--------------+--------------+
              | 只调用 winwebdav-core 公共 API (v1 保留 + v2 新增)
              +----------------+-----------------------+
                               v
+------------------------------------------------------------------+
| winwebdav-core : WebDavService<B = WindowsBackend>                |
|  v1 方法原样冻结（仅 WebClient）                                   |
|  v2: mount_v2 / unmount_v2 / list_drives / shutdown                |
|  URL/凭据校验 | DPAPI | 配置/密文 | mounts.json(v1 WebClient)      |
|  v2 本实例 ledger（内存） | Mode 分派 | ErrorCode 映射              |
+----------------+----------------------------------+---------------+
                 | mode=WebClient                   | mode=WinFsp（默认）
                 v                                  v
       WindowsBackend (WNet/WebClient)     winwebdav-fs : VirtualDiskManager
       + Network Shortcuts (v1)            WebDAV 引擎 + FileSystemContext + 主机线程
       + mounts.json (v1)                  WinFsp 卷信息/回调/所有权表（进程内）
                 |                                  | delay-load / 已安装 DLL
                 v                                  v
       WebClient 服务 / 重定向器            官方 WinFsp 2.2 (winfsp-x64.dll + 驱动)
                 |                                  |
                 +---------- HTTPS(默认)/HTTP(显式允许) ----------+
                                                    v
                                            WebDAV 服务器
~~~

- **依赖方向**：<code>winwebdav-app → winwebdav-core</code>；<code>winwebdav-cli → winwebdav-core</code>；<code>winwebdav-core → winwebdav-fs</code>；<code>winwebdav-fs → winfsp / winfsp-sys</code>（及 reqwest、roxmltree、url、base64 等）。<code>winwebdav-fs</code> 不得依赖 core；core 的公共 API 不暴露 WinFsp 原始句柄/HWND；app/cli 不直接链接 <code>winwebdav-fs</code>/<code>winfsp</code>。
- **workspace 集成（t7）**：根 <code>Cargo.toml</code> 把 <code>crates/winwebdav-fs</code> 并入产品 workspace（版本与三包一致，仍 <code>0.2.0</code> 或实际发布版本，由包元数据决定）；根 <code>Cargo.lock</code> 锁定全部依赖；保留或替换本地 <code>winfsp-sys</code> patch 时必须保证离线可复现构建，不依赖除已安装 Rust/MSVC 外的新网络下载；<code>vendor/winfsp-sys</code> 原样或仅最小构建补丁，其内部 2.1 DLL 不进入 dist/安装包。t2 阶段暂不并入，以免干扰 fs-dev。
- **核心数据流**：GUI/CLI 构造 v2 请求 → core 校验/解密 → WinFsp：fs manager 预检/选盘/启动主机，core 只记内存 ledger；WebClient：走 v1 后端与 mounts.json → 返回统一 outcome/capacity。GUI 另管 ui.json 与 Run 键；CLI 不碰二者。

### 3.1 WinFsp 2.2 运行时加载与版本约束（关键）

1. **不得硬导入**：产品可执行文件必须对 <code>winfsp-x64.dll</code> 采用延迟加载或完全动态加载，使未安装 WinFsp 的机器上 <code>WinWebDAV.exe</code>/<code>winwebdav-cli.exe</code>/<code>winwebdav-vdisk.exe</code> 仍能启动并进入 GUI/CLI。对当前 <code>winfsp 0.13.3</code>：<code>winwebdav-fs</code> 必须启用 <code>winfsp</code> 的 <code>delayload</code>（或默认 features），并新增 <code>build.rs</code> 调用 <code>winfsp::build::winfsp_link_delayload()</code>，MSVC 下产生 <code>/DELAYLOAD:winfsp-x64.dll</code> 与 <code>delayimp</code> 链接；若实现改用手工 <code>LoadLibraryW/GetProcAddress</code> 亦可，但必须满足同一行为。验收：PE 导入表/依赖列表不得把 <code>winfsp-x64.dll</code> 列为静态必需导入（t3/t7/t9 记录命令与结果）；无 WinFsp 环境启动仍能显示“WinFsp 不可用”的中文提示。
2. **只用已安装的官方 2.2**：运行时加载的 <code>winfsp-x64.dll</code> 必须来自正常安装的 WinFsp（winfsp-rs 的 <code>system</code> 特性通过注册表 <code>HKLM\SOFTWARE\WOW6432Node\WinFsp</code> 或 <code>HKLM\SOFTWARE\WinFsp</code> 的 <code>InstallDir</code> 定位；本机为 <code>E:\WinFsp</code>）。不得把 <code>vendor/winfsp-sys/winfsp/bin</code> 的 2.1 DLL 复制到 exe 同目录、输出目录、PATH 或安装包来“随应用带走”。构建脚本不得把 2.1 DLL 发布到 dist。
3. **版本探测**：<code>winfsp_availability()</code> 必须校验实际加载 DLL 的主/次版本为 <b>2.2.x</b>（如读取文件版本资源或导出 <code>FspVersion</code>；实现可自选，但须实测有效）。2.1.x、缺失、加载失败一律 <code>Unavailable</code>，绝不把 2.1 当默认运行时。探测只读加载/查询，不挂载、不改系统；<code>Available { version }</code> 的 <code>version</code> 为可展示的实际版本串（须以 “2.2” 开头）。
4. **驱动就绪**：DLL 加载成功仅是必要条件；驱动/服务未就绪、挂载返回 WinFsp 初始化错误时，fs 将错误归类为 <code>WinFspUnavailable</code>（core → <code>WINFS_UNAVAILABLE</code>，保留原始码于 <code>win32_code</code> 可取得时）。不得因驱动失败自动改用 WebClient。
5. **延迟加载与缺失 DLL 的错误路径**：实现须保证 WinFsp API 在探测判定不可用前不会被调用；若延迟加载桩抛出缺失 DLL 异常，必须捕获并转为 <code>Unavailable</code>/<code>WINFS_UNAVAILABLE</code>，不得崩溃或让异常越过 FFI/线程边界。

### 3.2 各组件职责

| 组件 | 负责 | 不负责 |
| --- | --- | --- |
| <code>winwebdav-fs</code> | 应用内 WebDAV 引擎；WinFsp FileSystemContext 回调与主机；选盘/占用检测；进程内虚拟盘所有权表；卷容量快照；<code>winwebdav-vdisk</code> 开发入口 | 读取 config/mounts/ui.json；DPAPI；WebClient 映射；托盘；自启；跨进程控制 |
| <code>winwebdav-core</code> | v1 冻结 API；v2 模式分派、URL/凭据校验、DPAPI 解密、统一结果/错误映射；本实例挂载 ledger 与 <code>shutdown</code>；WebClient 的 mounts.json/网络位置；重导出容量/可用性类型 | 直接实现文件系统回调；读写 ui.json/Run；卸载其他进程虚拟盘 |
| <code>winwebdav-app</code> | 原生 GUI、模式选择/状态/容量真实文字、托盘、关闭弹窗、ui.json、HKCU Run、<code>--minimized-to-tray</code>、5C 编排、调用 <code>shutdown</code>/<code>unmount_v2</code> | 直接读写 config/mounts/DPAPI；直接链接 WinFsp；静默切换模式 |
| <code>winwebdav-cli</code> | v1 命令兼容 + <code>--mode</code>、前台常驻 WinFsp、安全信号退出、输出/退出码 | 读写 ui.json/Run；5C；跨进程卸载虚拟盘 |
| 安装程序/卸载器 | 检测/安装官方 WinFsp MSI、复制应用文件/许可/快捷方式/卸载项；可选清理用户数据 | 修改 MSI 字节；默认删除用户数据或共享 WinFsp；默认开启自启 |

## 4. 挂载模式（MountMode）

### 4.1 枚举与持久化位置

~~~rust
/// 挂载方式。v2 默认 WinFsp（应用内虚拟盘）；WebClient 为显式兼容回退。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MountMode {
    #[default]
    WinFsp,
    WebClient,
}
impl MountMode {
    pub const ALL: [MountMode; 2] = [MountMode::WinFsp, MountMode::WebClient];
    /// 稳定串："winfsp" | "webclient"（小写，用于 ui.json/CLI 解析）。
    pub fn as_str(self) -> &'static str;
    /// 仅接受精确小写 "winfsp" / "webclient"；其它返回 None（CLI 用法错误；ui.json 视为非法值）。
    pub fn parse(input: &str) -> Option<Self>;
    /// 界面名称："应用内虚拟盘（WinFsp）" | "WebClient 兼容模式"。
    pub fn display_name(self) -> &'static str;
}
impl fmt::Display for MountMode { /* 输出 as_str() */ }
~~~

- **不是每个配置一份**：<code>config.json</code> 保持 v1 schema_version=1 不变，不增加 mode 字段；v2 不迁移/不改写旧配置。<code>secrets\<id>.dpapi</code> 不变。
- **GUI 全局默认**：<code>ui.json.default_mount_mode</code>（缺省/缺失/非法回退时为 <code>winfsp</code>）决定 GUI 主窗口下拉框初始选中项与默认连接模式。用户切换下拉框时立即尽力原子保存该偏好；保存失败只在界面提示，不阻止本次选择/连接。GUI 连接成功后若带有已保存配置且满足第 9.6 节条件，则 5C 记录写的是**实际使用的模式**，不是之后改动的默认值。
- **CLI**：每次 <code>mount</code> 用 <code>--mode winfsp|webclient</code> 指定；未给时默认 <code>winfsp</code>。CLI 不读取 ui.json，环境变量不能隐式改模式。
- **5C**：自动重挂按 ui.json <code>auto_remount[].mode</code> 逐项显式调用，不受当前默认模式影响；不可用时报告失败，不换模式重试。
- **显式不可变**：不存在“自动/auto”模式；任何层都不得把一种模式映射或回退成另一种。

### 4.2 默认与“不静默切换”规则

- **选择 WinFsp（默认）**：
  1. 先完成与 v1 相同的输入校验（URL 规范化/协议、HTTP 门禁、用户名/密码、Saved 的 DPAPI 解密与身份校验）；输入错误按 v1 错误码返回，不因 WinFsp 不可用而改变。
  2. 再检查 WinFsp 可用性（<code>winfsp_availability()</code> 或 mount 内预检）。不可用 → 返回 <code>CoreError{ code: ErrorCode::WinFspUnavailable, message, win32_code }</code>，CLI 输出 <code>ERROR\tWINFS_UNAVAILABLE\t…</code> 退出 1；GUI 显示可读中文错误，消息必须同时包含原因/版本与两条出路：安装随附的官方 WinFsp 2.2 后重试，或**由用户显式**把挂载方式切换为 WebClient 兼容模式。示例（实现可调整措辞但三要素不得省略）：<code>WinFsp 2.2 不可用（未安装或版本不符），无法创建应用内虚拟盘；请安装 WinFsp 2.2 后重试，或显式选择 WebClient 兼容模式。</code>
  3. GUI 可以高亮/提示“可切换到 WebClient 兼容模式”，但不得自动改下拉框、自动重试或静默成功；只有用户主动选择 WebClient 并再次发起连接，才走 WebClient 路径。菜单/状态中的可用性提示是只读检查，不产生系统副作用。
  4. WinFsp 可用但挂载因通用错误失败（认证/网络/盘符占用/文件系统错误）→ 按第 7.4 节映射为既有错误码，仍是 WinFsp 模式失败，不切换。
- **选择 WebClient**：走 v1 路径；不可用/失败按 v1 返回 <code>WEBCLIENT_UNAVAILABLE</code> 等，**不**自动改用 WinFsp；GUI 可提示可显式切到 WinFsp，但不得自动切换。WebClient 成功时行为与 v1 相同：写 mounts.json、发布/移除网络位置快捷方式、CLI 一次性退出后映射保留到显式卸载/注销/重启。
- **测试可证**：用 mock/不可用注入断言 WinFsp 失败时 WNet <code>connect</code> 调用次数为 0，反之亦然；真实“无 WinFsp 环境”验证见 H1/H2 与 t9（可用重命名 DLL/隔离环境或模拟探测，不破坏真实安装）。

### 4.3 两种模式的行为对照

| 维度 | WinFsp（默认） | WebClient（兼容回退） |
| --- | --- | --- |
| 数据面 | 应用进程内 <code>winwebdav-fs</code> → HTTPS/HTTP 直连服务器 | 系统 WebClient 重定向器（WNet） |
| 资源管理器呈现 | 本地卷/本地磁盘盘符（WinFsp 卷标签/名称由实现设定，如 “WinWebDAV”） | 网络驱动器；另发当前用户“网络位置”快捷方式（v1） |
| 依赖 | 已安装官方 WinFsp 2.2；不依赖 WebClient 运行/策略 | Windows WebClient 服务/mpr.dll；不依赖 WinFsp |
| mounts.json | 不读写、不新增记录；旧记录原样保留 | v1 语义：成功写、仅匹配记录可卸、失败保留/回滚 |
| 网络位置快捷方式 | 不创建 | v1 语义（仅本应用命名规则） |
| 容量 | 2A：RFC4331 有效→Known；否则 Unknown（卷信息 total=0/free=0） | 应用不读取配额，统一显示 Unknown(WebClientMode)；绝不把 Explorer 的 C: 回退称为真实 |
| 进程生命周期 | 虚拟盘随托管进程存活；进程退出/终止后系统盘符消失 | 映射由 Windows 会话保持，应用退出后仍在，直到卸载/注销/重启 |
| 显式退出 | 安全停止本实例虚拟盘；失败保留进程报错 | 仅断开本实例 ledger 中托管的映射；失败保留进程报错；其他进程/旧映射不动 |
| CLI mount | 前台常驻，Ctrl+C 安全卸载 | v1 一次性：成功打印后退出，映射保留 |
| 大文件/认证/方法 | 由应用内引擎实现与实测决定（见 H7、README 限制）；不经 WebClient 50MB/BasicAuthLevel 策略 | 受 WebClient 策略与约 50MB 限制（v1） |

## 5. <code>winwebdav-fs</code> 对外 API 契约

以下公共项必须可从 <code>winwebdav_fs::*</code> 直接导入（可在子模块定义后 <code>pub use</code>）。文件/模块名可调整；已有实验性 <code>DavClient/DavTree/parse_multistatus</code> 等内部细节不冻结，但第 5.3 节容量类型/方法与第 5.1–5.2 节类型、方法冻结。

### 5.1 基础类型

~~~rust
pub const WINFSP_REQUIRED_MAJOR: u16 = 2;
pub const WINFSP_REQUIRED_MINOR: u16 = 2;

/// D..=Z 的合法盘符；内部保证大写。解析规则与核心 DriveLetter 相同：
/// 去首尾 ASCII 空白，可选一个尾随 ':'，单个 ASCII 字母，大小写均可；否则 FsErrorKind::InvalidDriveLetter。
/// Display 固定输出 "W:"（大写字母+冒号）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiskDrive(/* private u8 */);
impl DiskDrive {
    pub fn parse(input: &str) -> FsResult<Self>;
    pub fn as_char(self) -> char; // 'D'..='Z'
}
impl fmt::Display for DiskDrive { /* "W:" */ }
impl std::str::FromStr for DiskDrive { type Err = FsError; /* 委托 parse */ }

/// 一次虚拟盘挂载请求（不含密码，可安全 Debug）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDiskOptions {
    /// 规范化 ASCII http/https URL（无 userinfo/query/fragment；尾斜杠形式由核心给出）。
    /// fs 层必须再次拒绝非 http/https 或明显非法 URL；核心是规范化的唯一权威。
    pub url: String,
    /// 用户名：核心已去首尾 ASCII 空白并校验；fs 层再次校验非空/无控制字符。
    pub username: String,
    /// None = 从 Z 到 D 自动选第一个空闲候选；Some = 显式盘符（占用即失败，不覆盖）。
    pub drive: Option<DiskDrive>,
    /// 仅 http:// 需要为 true；fs 对未允许的明文 HTTP 返回 InsecureHttpNotAllowed，不发起网络请求。
    pub allow_http: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualDiskState {
    /// 本管理器创建的虚拟盘正在运行并已挂载。
    Mounted,
    /// 曾由本管理器创建，但其主机/卷线程已异常退出，卷不再可用（待 unmount 回收表项）。
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDiskInfo {
    pub drive: DiskDrive,
    pub url: String,                 // 实际使用的规范化 URL
    pub state: VirtualDiskState,
    pub capacity: CapacityReport,    // 最近一次容量快照（第 6 节）
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualUnmountOutcome {
    pub drive: DiskDrive,
    pub url: String,
}
~~~

### 5.2 错误、可用性与管理器

~~~rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FsErrorKind {
    InvalidUrl,
    UnsupportedScheme,
    InsecureHttpNotAllowed,
    InvalidCredentials,
    InvalidDriveLetter,
    DriveInUse,
    NoFreeDriveLetter,
    WinFspUnavailable,
    AuthenticationFailed,
    NetworkError,
    MountFailed,
    NotManaged,
    NotConnected,
    UnmountFailed,
    Internal,
}

/// 与核心 CoreError 同构的 fs 层错误。message 为可直接展示的简体中文单行说明，
/// 不含密码、Authorization、Cookie、令牌或完整凭据；win32_code 保留原始 Win32/NTSTATUS 码（如有）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError {
    pub kind: FsErrorKind,
    pub message: String,
    pub win32_code: Option<u32>,
}
impl FsError {
    pub fn new(kind: FsErrorKind, message: impl Into<String>) -> Self;
    pub fn with_win32(kind: FsErrorKind, message: impl Into<String>, win32_code: u32) -> Self;
}
impl fmt::Display for FsError { /* 仅 message */ }
impl std::error::Error for FsError {}
pub type FsResult<T> = Result<T, FsError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WinFspUnavailableReason {
    /// 未找到/无法加载已安装的官方 WinFsp DLL/注册信息。
    NotInstalled,
    /// 加载到的版本不是 2.2.x；found 为实际版本串（例如 "2.1.xxx"），仅用于展示/诊断。
    UnsupportedVersion { found: String },
    /// DLL 存在但加载/初始化探测失败；win32_code 可取得时保留。
    LoadFailed { win32_code: Option<u32> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WinFspAvailability {
    Available { version: String }, // 必须以 "2.2" 开头
    Unavailable { reason: WinFspUnavailableReason },
}
impl WinFspAvailability { pub fn is_available(&self) -> bool; }

/// 只读探测当前进程可加载的官方 WinFsp 版本（2.2.x）；不挂载、不安装、不修改注册表/服务。
/// 实现不得使用 vendor/winfsp-sys 携带的 2.1 DLL 作为“可用”运行时。
pub fn winfsp_availability() -> WinFspAvailability;

/// 进程内虚拟盘管理器；Send + Sync，可通过 Arc 交给后台线程；Default 等价 new()。
pub struct VirtualDiskManager { /* private */ }
impl VirtualDiskManager {
    /// 无系统副作用；不在构造时加载/挂载 WinFsp。
    pub fn new() -> Self;

    /// 阻塞：可用性/输入校验 → 选盘占用检测 → 预检（含认证与容量初值）→ 启动 WinFsp 主机并挂载 → 返回 Mounted。
    /// 任一失败不留下盘符、主机线程或表项。
    pub fn mount(&self, options: &VirtualDiskOptions, password: &str) -> FsResult<VirtualDiskInfo>;

    /// 只卸载本管理器创建且仍存活的虚拟盘（见 5.4 所有权矩阵）。
    pub fn unmount(&self, drive: DiskDrive) -> FsResult<VirtualUnmountOutcome>;

    /// 当前表内全部条目快照（Mounted 与 Failed；按盘符升序）。只读、不发起网络、不等待挂载完成。
    pub fn list(&self) -> Vec<VirtualDiskInfo>;

    /// 查询本管理器表内某盘符状态；不在表内返回 None（外部/其他进程盘符永远不在此表）。
    pub fn status(&self, drive: DiskDrive) -> Option<VirtualDiskInfo>;

    /// 对本管理器拥有的 Mounted 虚拟盘重新执行配额探测并更新快照；Unknown 也是成功结果。
    /// 不在表内：盘符不存在 → NotConnected；被其他卷占用 → NotManaged；网络/解析失败 → 相应错误且保留旧快照。
    pub fn refresh_capacity(&self, drive: DiskDrive) -> FsResult<CapacityReport>;

    /// 尽力卸载/回收表内所有虚拟盘并等待主机停止；逐项返回结果。可重复调用。
    pub fn unmount_all(&self) -> Vec<FsResult<VirtualUnmountOutcome>>;
}
impl Default for VirtualDiskManager { fn default() -> Self { Self::new() } }
impl Drop for VirtualDiskManager { /* 尽力 unmount_all，忽略错误；不得 panic */ }
~~~

- **凭据**：<code>password</code> 以 <code>&str</code> 传入且不进入任何 <code>Debug</code>/日志/错误/持久化；只用于内存中认证头/请求。请求结束后不留明文副本（内部实现可复制到授权头缓存；Drop 时尽力清零；不得在错误文本中回显密码或完整凭据）。<code>VirtualDiskOptions</code> 不含密码。
- **挂载预检**：<code>mount</code> 必须先验证可用性与输入，再对目标 URL 做一次真实根 PROPFIND（同时用于认证校验、根目录可枚举性与容量初值）。HTTP 401/403 → <code>AuthenticationFailed</code>；连接/DNS/TLS/超时 → <code>NetworkError</code>；其它非 207/解析失败 → <code>MountFailed</code>；明文 HTTP 未允许 → <code>InsecureHttpNotAllowed</code>（不联网）。失败不得留下盘符/线程/表项。
- **认证与传输**：应用内引擎独立做 TLS 证书/主机名校验（使用系统信任链，不忽略错误）；HTTPS 默认、HTTP 仅 <code>allow_http=true</code>。认证能力以引擎实测为准（至少须通过授权 123pan 与本地夹具的认证方式；不承诺 NTLM/Negotiate/Digest/客户端证书）。
- **并发/线程**：所有方法接收 <code>&self</code>；同一盘符的 mount/unmount 串行；卸载需等待 WinFsp 主机线程退出（有界时间内返回结果，不无限挂起）；不得在 WinFsp 回调中 panic 或让 panic 越过 FFI；内部错误转 NTSTATUS 或 <code>FsErrorKind::Internal</code>。<code>mount</code> 可阻塞至挂载完成/失败；<code>list/status</code> 不能等待网络。
- **主机异常**：若 WinFsp 主机/卷线程意外结束，管理器应尽快把对应条目状态变为 <code>Failed</code>（<code>list/status</code> 反映），不得继续报告 <code>Mounted</code>；<code>unmount</code> 对 Failed 条目只回收本管理器表项（返回 Ok），绝不向盘符当前的占用者发停止/卸载调用。新 mount 不得把 Failed 条目当作可用空闲盘忽略 OS 占用。
- **回调/能力范围**：t3 只读最小集合（get_security_by_name/open/close/get_file_info/read_directory/read/get_volume_info，必要的 get_dir_info_by_name/cleanup）是阶段里程碑；v2 最终写路径（t4）至少覆盖 create/overwrite、write、flush/close、set_file_size/truncate、mkdir(MKCOL)、删除文件/空目录、rename/move(MOVE)、必要的 get/set 时间与安全描述符；未支持操作返回合适 NTSTATUS（如 STATUS_NOT_SUPPORTED），写失败不得报告成功。具体缓冲/大文件策略由 t4 记录限制，不在本 ADR 扩大承诺。

### 5.3 2A 容量类型（<code>winwebdav-fs</code> 定义，核心重导出）

~~~rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityUnknownReason {
    /// 两个配额属性都缺失或值为空（123pan 实测：显式请求返回空元素）。
    NotProvided,
    /// 仅一个属性有效/存在。
    Incomplete,
    /// 值不是合法十进制 u64、used+available 溢出，或二者均为 0 导致 total==0。
    Invalid,
    /// 仅由核心统一视图用于 WebClient 映射：应用不读取该模式配额。
    WebClientMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityReport {
    Known { total_bytes: u64, free_bytes: u64, used_bytes: u64 },
    Unknown { reason: CapacityUnknownReason },
}
impl CapacityReport {
    pub fn is_known(self) -> bool;
    /// 真实文字（第 6.3 节精确格式）；GUI/CLI 必须使用它或与之完全一致的文字。
    pub fn display_text(self) -> String;
}
~~~

> 兼容提示：现有实验代码中的 <code>CapacityReport::Known{used_bytes,total_bytes}</code>/<code>Unknown</code> 单元变体与 <code>explorer_text()</code> 是草案，须按上述冻结形状调整（可保留 <code>explorer_text</code> 作为委托 <code>display_text</code> 的别名，但不得两套文案）。<code>dav::parse_multistatus</code> 的公开形状可自定，但配额结果必须符合第 6 节；<code>CapacityReport::from_quota</code> 若保留，返回类型按冻结形状。

### 5.4 选盘、占用与所有权矩阵

- **盘符规则**：只接受 D..=Z；A/B/C 永不挂载（即使系统盘在 D..Z，也视为占用）。自动模式从 Z 到 D 降序取第一个未被占用的候选，无则 <code>NoFreeDriveLetter</code>。显式盘符已被任何卷/映射占用 → <code>DriveInUse</code>，不覆盖、不“借用”。
- **占用检测来源**：OS 逻辑驱动器枚举（本地卷、光驱、可移动盘、WebClient 映射、其他软件/进程的 WinFsp 卷等，全部视为占用；使用 Win32 逻辑驱动器/卷查询，不能只查网络映射）+ 本管理器表内仍存活/待回收条目。检测与最终挂载须在同一临界区或等价原子化下避免并发抢同一盘符；系统在挂载瞬间报占用同样映射为 <code>DriveInUse</code>。不得探测/断开外部映射，只做只读占用判断。
- **所有权矩阵**（<code>drive</code> 为 D..Z）：

| 管理器表内状态 | OS 盘符现状 | <code>unmount</code> 结果 | 是否调用 WinFsp 停止/卸载 |
| --- | --- | --- | --- |
| 本管理器 Mounted 条目 | 本虚拟盘 | 停止本主机、等待线程退出、移除表项、Ok(<code>VirtualUnmountOutcome</code>) | 是（仅自己的句柄/卷） |
| 本管理器 Failed 条目 | 任意（可能已被其他卷复用） | 只回收表项，Ok 返回原 drive/url | **否** |
| 无条目 | 存在任何其他卷或映射（本地盘/外接盘/其他 WinFsp/WebClient 映射） | <code>NotManaged</code> | **否** |
| 无条目 | 无任何卷/映射 | <code>NotConnected</code> | **否** |

- 对 Mounted 条目，若停止/等待主机失败 → <code>UnmountFailed</code>，表项保留供重试（不得静默改为成功/移除）；若主机其实已退出应按 Failed 回收。成功后盘符应不再出现在 OS 逻辑驱动器中。失败时不得误报为 <code>NotManaged</code>。
- <code>refresh_capacity</code>/<code>list</code>/<code>status</code> 不修改 OS 挂载，不触碰表外盘符。

### 5.5 开发入口 <code>winwebdav-vdisk</code>（fs crate 自测用，不进入安装包）

t3/t4 需要可在真实服务上手动挂载的命令行入口；冻结语法与语义如下（bin 名 <code>winwebdav-vdisk</code>，独立实验 crate 内可用 <code>cargo +1.101.0-x86_64-pc-windows-msvc run --manifest-path crates/winwebdav-fs/Cargo.toml --bin winwebdav-vdisk -- …</code>）：

~~~text
winwebdav-vdisk --help | -h
winwebdav-vdisk --version | -V
winwebdav-vdisk mount <URL> --username <NAME> [--drive <LETTER>] (--password-env <VAR> | --password-stdin) [--allow-http]
~~~

- 仅支持前台常驻挂载：成功时 stdout 依次打印 <code>MOUNTED&lt;TAB&gt;&lt;盘符&gt;&lt;TAB&gt;&lt;规范化URL&gt;</code> 与 <code>CAPACITY&lt;TAB&gt;&lt;display_text&gt;</code>，随后持续运行服务；收到 Ctrl+C / Ctrl+Break 或控制台关闭事件（在系统允许的时限内）时尽力 <code>unmount</code>，成功后 stdout 再打印 <code>UNMOUNTED&lt;TAB&gt;&lt;盘符&gt;</code> 并以 0 退出；卸载失败 stderr 输出 <code>ERROR&lt;TAB&gt;UNMOUNT_FAILED&lt;TAB&gt;…</code> 并以 1 退出（进程终止仍会由系统回收该进程的卷）。第二个 Ctrl+C 允许立即终止（不可再保证优雅输出）。
- 密码只能来自 <code>--password-env</code> 或 <code>--password-stdin</code>（精确语义沿用 ADR-0001 §9.2，去末尾至多一个行结束符）；两者恰好一个；不接受明文 <code>--password</code>/<code>-p</code>，argv/stdout/stderr/日志不得含密码。<code>--allow-http</code> 门禁与警告同核心：未带且为 http → <code>ERROR&lt;TAB&gt;INSECURE_HTTP_NOT_ALLOWED&lt;TAB&gt;…</code> 退出 1；允许时挂载前在 stderr 打印 <code>WARNING&lt;TAB&gt;INSECURE_HTTP&lt;TAB&gt;…</code> 一次。
- 错误：核心/fs 失败 stderr 单行 <code>ERROR&lt;TAB&gt;&lt;FsErrorKind 的大写 SNAKE_CASE&gt;&lt;TAB&gt;&lt;中文单行&gt;</code>，退出 1；用法/参数/编码错误 <code>ERROR&lt;TAB&gt;USAGE&lt;TAB&gt;…</code> 退出 2；成功且帮助/版本退出 0；stdout 不出现警告/诊断。模式 <code>WinFspUnavailable</code> 的文本须提示安装 WinFsp 2.2（该工具无回退模式）。
- <code>winwebdav-vdisk</code> 不提供跨进程 list/status/unmount 子命令；这些由 API 在同一托管进程内使用（t3/t4 可在测试二进制或进程内探测 status/list）。产品 CLI/GUI 不使用该二进制，而走 <code>winwebdav-core</code>。

## 6. 容量策略 2A（真实配额、未知与 Explorer 限制）

### 6.1 RFC 4331 解析与判定

- 配额属性：<code>DAV:quota-used-bytes</code>（已用）与 <code>DAV:quota-available-bytes</code>（可用）。只有位于**同一 <code>DAV:response</code> 的成功 <code>DAV:propstat</code>（其 <code>DAV:status</code> 为 2xx，实际为 <code>HTTP/1.1 200 …</code>）下的 <code>DAV:prop</code> 中，且两个属性都出现、文本去首尾 ASCII 空白后为非空、全部字符为 ASCII 数字、可解析为 <code>u64</code>（无负号/小数/溢出）时才继续。
- 计算：<code>total = used.checked_add(available)</code>；当且仅当 <code>checked_add</code> 成功且 <code>total &gt; 0</code> 时 <code>CapacityReport::Known { total_bytes: total, free_bytes: available, used_bytes: used }</code>；恒有 <code>free_bytes + used_bytes == total_bytes</code>，三者均为服务器报告值的快照。
- 其它全部 <code>Unknown</code>：两者都缺失或均为空 → <code>NotProvided</code>；仅一个有效（另一个缺失/空/非法）→ <code>Incomplete</code>；有值但非法/溢出/二者均 0（total==0）→ <code>Invalid</code>。不得用 0、<code>u64::MAX</code>、1 TiB、本机磁盘容量、缓存旧值冒充当前真实配额；未知就是未知。
- 多响应/多 propstat 时以包含两个属性的成功 propstat 为准；不同响应中的 quota 若冲突，取根资源（首个/Depth 0 目标）成功值；不合并不同响应的 used/available。属性名按 DAV 命名空间比较，不按前缀字面量。
- 已知 <code>free_bytes</code> 是服务端配额可用量，不等于物理剩余空间；<code>used_bytes</code> 可能是逻辑配额用量；不承诺实时准确，只承诺“服务端报告的快照”。不支持扩展配额 API/官方账号 API。

### 6.2 Explorer/卷信息映射

- WinFsp <code>get_volume_info</code>：Known → total 报 <code>total_bytes</code>，free 报 <code>free_bytes</code>；Unknown → total=0、free=0（或该 API 的等价“无容量”表示），**绝不**返回 C: 或任意本地卷的容量/可用空间，也不返回占位大数。已知容量时卷信息回调只做内存快照读取，不因 Explorer 查询而阻塞网络。
- 具体 Explorer/WMI/Shell 对 total=0 的卷可能显示“无容量条”“0 字节”“不可用”或不显示容量信息——这是 OS 显示限制，必须如实记录实际观察（t3/t9），不得把 Explorer 的 0 字节当作网盘真实容量；若为让 Explorer 好看而填占位值，属违反 2A，验收失败。若 WinFsp 对 total=0 的卷拒绝挂载/异常，属假设 H4 被否定，须报告队长/architect，不得静默伪造。
- 快照更新：mount 预检取得初值；每次成功的写/删除/目录变更完成后尽力重新探测更新缓存（失败保留旧值）；<code>VirtualDiskManager::refresh_capacity</code> 显式刷新并更新；core <code>list_drives</code> 对自有 Mounted 虚拟盘尽力刷新（失败则保留旧快照，不让列表失败）。
- WebClient 模式：应用不查询/不清点其 Explorer 容量；核心统一视图对 WNet 条目（含外部）统一返回 <code>Unknown { reason: WebClientMode }</code>。即使 Explorer/WebClient 显示 C: 回退数字（ADR-0002），GUI/CLI 不得读取、转述为真实容量或放进 Known。

### 6.3 精确文案

<code>CapacityReport::display_text(self)</code> 必须逐一返回：

| 值 | display_text() |
| --- | --- |
| <code>Known{total_bytes,free_bytes,used_bytes}</code> | <code>容量：总计 {total}，已用 {used}，可用 {free}</code>，其中各值为 IEC 二进制单位：0–1023 显示 <code>{n} B</code>；≥1024 依次除 1024 取 KiB/MiB/GiB/TiB（不再升到 PiB 以上，保持 TiB），保留两位小数，形如 <code>1.00 KiB</code>、<code>10.50 GiB</code>（与现有 fmt_bytes 约定一致；总计/已用/可用顺序固定） |
| <code>Unknown{NotProvided/Incomplete/Invalid}</code> | <code>容量未知（服务端未提供配额）</code>（三种原因展示相同文案；原因仅用于诊断/测试） |
| <code>Unknown{WebClientMode}</code> | <code>容量未知（WebClient 兼容模式不读取服务端配额）</code> |

- GUI：对每个自有 WinFsp 挂载盘显示其 <code>display_text()</code>；未知时（尤其 123pan 的 <code>容量未知（服务端未提供配额）</code>）必须原样可见，并在状态/提示中说明“资源管理器可能不显示容量条或显示 0 字节，那不是网盘真实容量”。不得在界面上展示 C: 回退数字、0 字节作为容量结论或占位总量。
- CLI：<code>winwebdav-cli mount --mode winfsp</code> 与 <code>winwebdav-vdisk mount</code> 在 stdout 输出 <code>CAPACITY&lt;TAB&gt;&lt;display_text()&gt;</code>（见第 10 节）；帮助/README 说明 Explorer 限制。CLI WebClient 模式保持 v1 输出且不打印任何容量数字（不误报）。

## 7. <code>winwebdav-core</code> v2 公共 API 扩展

所有下列项必须可从 <code>winwebdav_core::*</code> 直接导入。第 8 节 v1 声明逐字保留（字段、变体、签名、语义、排序）；本节仅追加。

### 7.1 类型

~~~rust
// 重导出（来自 winwebdav-fs），UI/CLI 只经 core 使用：
pub use winwebdav_fs::{
    winfsp_availability, CapacityReport, CapacityUnknownReason,
    WinFspAvailability, WinFspUnavailableReason,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MountMode { #[default] WinFsp, WebClient } // 方法见第 4.1 节

/// v2 挂载请求。Debug 自动脱敏（PasswordSource/SecretString 已脱敏），字段均 pub。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountRequestV2 {
    pub url: String,               // 原始或规范化；核心内部规范化
    pub drive: Option<DriveLetter>,// None = 自动 Z→D；Some = 显式 D..Z
    pub username: String,          // 核心去首尾 ASCII 空白并校验
    pub password: PasswordSource,  // Inline(SecretString) 或 Saved{profile_id}（DPAPI）
    pub allow_http: bool,          // 仅 http 需要 true
    pub mode: MountMode,           // 必须显式；无 auto
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOutcomeV2 {
    pub drive: DriveLetter,        // 实际盘符
    pub url: String,               // 实际使用的规范化 URL
    pub mode: MountMode,           // 实际使用的模式（即请求模式，永不与请求不同）
    pub warnings: Vec<MountWarning>, // 允许的 http 成功时含 InsecureHttp；https 为空（复用 v1 枚举）
    pub capacity: CapacityReport,  // v2 容量初值/快照；WebClient 模式为 Unknown{WebClientMode}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountOutcomeV2 {
    pub drive: DriveLetter,
    pub mode: MountMode,           // 实际被卸载的归属模式
}

/// 统一只读视图的一项（按盘符升序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub drive: DriveLetter,
    pub remote_name: String,       // WinFsp：规范化 URL；WebClient：Windows 报告的原始远程名（同 v1）
    pub managed: bool,             // WinFsp 自有存活盘恒 true；WebClient 同 v1 归属判定（外部 false）
    pub mode: MountMode,           // WinFsp 虚拟盘 = WinFsp；WNet 驱动器（含外部）= WebClient
    pub capacity: CapacityReport,  // WinFsp 快照；WebClient 条目恒 Unknown{WebClientMode}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownFailure {
    pub drive: DriveLetter,
    pub mode: MountMode,
    pub error: CoreError,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShutdownOutcome {
    pub unmounted: Vec<UnmountOutcomeV2>, // 本次实际卸载成功的本实例挂载
    pub failed: Vec<ShutdownFailure>,     // 仍可能存活的失败项（含错误）
}
impl ShutdownOutcome { pub fn is_clean(&self) -> bool; /* failed.is_empty() */ }
~~~

### 7.2 方法（仅生产类型 <code>WinWebDavService = WebDavService<WindowsBackend></code> 新增）

~~~rust
impl WebDavService<WindowsBackend> {
    /// v2 统一挂载。只使用 request.mode 指定的那一种后端；失败绝不回退另一模式。
    pub fn mount_v2(&self, request: &MountRequestV2) -> CoreResult<MountOutcomeV2>;

    /// v2 统一卸载：本实例自有 WinFsp 虚拟盘（含 Failed 回收）优先；否则按 v1 归属规则卸载 WebClient 托管映射。
    pub fn unmount_v2(&self, drive: DriveLetter) -> CoreResult<UnmountOutcomeV2>;

    /// 只读统一列表：本实例存活的 WinFsp 虚拟盘 + 当前 Windows 网络驱动器（外部只读展示）。
    pub fn list_drives(&self) -> CoreResult<Vec<DriveInfo>>;

    /// 安全退出：卸载本实例创建且仍归属于自己的全部挂载（WinFsp 自有虚拟盘 + 本实例 ledger 中的 WebClient 映射）。
    /// 单项失败不短路，全部尝试；返回明细。可重复调用（已无挂载返回空）。
    pub fn shutdown(&self) -> CoreResult<ShutdownOutcome>;
}
~~~

### 7.3 方法语义（平台集成必读）

**<code>mount_v2</code>**（在同一服务互斥下，顺序冻结）：

1. <code>normalize_url(&amp;request.url)?</code> → 得规范化 URL <code>url</code>，判定是否 http。
2. HTTP 门禁：http 且 <code>!allow_http</code> → <code>INSECURE_HTTP_NOT_ALLOWED</code>，不调用任何后端/不探测 WinFsp。
3. 用户名去首尾 ASCII 空白并校验；<code>Inline</code> 密码检查 NUL；<code>Saved{profile_id}</code> 按 v1 规则查配置、校验规范化 URL/用户名与配置一致后 DPAPI 解密；失败沿用 v1 错误码（<code>INVALID_CREDENTIALS</code>/<code>SAVED_PASSWORD_UNAVAILABLE</code>/<code>CREDENTIAL_PROTECTION_FAILED</code>/<code>PROFILE_NOT_FOUND</code> 等）。到此不产生系统副作用。
4. 按 <code>mode</code> 分派：
   - **WinFsp**：不调用 <code>WindowsBackend.occupied_drives/connect/publish</code>；不读写 <code>mounts.json</code>。调用 <code>winwebdav-fs</code> 管理器 <code>mount(&amp;VirtualDiskOptions{url:url.clone(), username:trimmed, drive:request.drive, allow_http:request.allow_http}, password.expose_secret())</code>。fs 负责可用性探测/选盘/占用/预检/挂载。错误按 7.4 映射；成功时把 <code>{drive,url,mode:WinFsp}</code> 记入本实例内存 ledger。返回 <code>MountOutcomeV2{drive,url,mode:WinFsp,warnings,capacity:fs_info.capacity}</code>。成功后 <code>warnings</code> 仅由 http 决定（<code>InsecureHttp</code>）。不发布网络位置快捷方式。
   - **WebClient**：复用 v1 <code>mount</code> 的校验后全部行为（<code>WindowsBackend</code> 占用检测→connect→publish_network_location→写 mounts.json，失败回滚/保留旧记录，错误映射不变）；成功时把 <code>{drive,url,mode:WebClient}</code> 记入 ledger，返回对应 outcome，<code>capacity=Unknown{WebClientMode}</code>，warnings 同 v1。绝不在 WebClient 路径调用 fs。
5. 仅成功返回；<code>MountOutcomeV2.mode == request.mode</code> 恒成立。并发挂载同盘符由串行化+占用检测保证一个成功一个 <code>DRIVE_IN_USE</code>，不得出现半挂载。
6. 旧的 <code>mount(&amp;MountRequest)</code> 不得改为走 v2/ledger；它仍只走 v1 WebClient，测试可验证不调用 fs。

**<code>unmount_v2</code>**（单锁内决策，释放锁后再做阻塞停止若实现需要避免回调重入；行为等价）：

1. 若 fs 管理器 <code>status(drive)</code> 为 <code>Some(_)</code>（Mounted 或 Failed）→ 调 <code>fs.unmount(drive)</code>：成功则从 ledger 移除该盘，返回 <code>UnmountOutcomeV2{drive, mode:WinFsp}</code>；失败（如 <code>UnmountFailed</code>）保留表项/ledger 并按 7.4 返回错误。此分支不读写 mounts.json/不调用 WNet disconnect。
2. 否则查 <code>backend.query_connection(drive)?</code>：
   - <code>Some(raw)</code>：按 v1 归属判定（load mounts.json；必须存在记录、记录 URL 合法规范化且 <code>remote_matches(recorded, raw)</code> 为真）。不匹配/无记录 → <code>NOT_MANAGED</code>，绝不调用 <code>remove_network_location</code>/<code>disconnect</code>。匹配 → 复用 v1 顺序：先 <code>remove_network_location</code>，再 <code>disconnect</code>；入口移除失败则不改变映射；disconnect 失败尽力 publish 恢复并保留记录返回原错误（通常 <code>UNMOUNT_FAILED</code>）；成功后移除记录（写回失败不把已断开说成失败，同 v1），ledger 移除，返回 <code>{drive, mode:WebClient}</code>。
   - <code>None</code>：若 OS 中该盘符仍有任何逻辑驱动器/卷（例如本进程外/其他软件的 WinFsp 本地卷、外接盘等）→ <code>NOT_MANAGED</code>，不触碰该卷、不清理快捷方式/记录（保护外部本地卷）。否则（盘符不存在）→ 同 v1 “无连接”路径：尽力清理本应用该盘符孤儿快捷方式与失效 mounts.json 记录（忽略清理错误/损坏），返回 <code>NOT_CONNECTED</code>。
3. 旧的 v1 <code>unmount</code> 保持原实现/语义，不查询 fs。

**<code>list_drives</code>**：内部取 fs <code>list()</code>（仅保留 <code>Mounted</code>；Failed 不列为已挂载）并对这些自有盘 <code>refresh_capacity</code> 尽力刷新，再按 v1 方式列出所有 WNet 网络驱动器并计算 managed。合并按盘符升序、每盘一项；WinFsp 自有项 <code>managed=true, mode=WinFsp, remote_name=规范化 URL, capacity=刷新后（失败保留旧）快照</code>；每个 WNet 连接 <code>mode=WebClient, managed=v1 判定, remote_name=原始远程名, capacity=Unknown{WebClientMode}</code>。不把任意本地固定盘/外接盘列为自有项；外部映射照 v1 作为 external 出现且不可卸载。失败语义同 v1：mounts.json 损坏/后端枚举失败使相应 WNet 列表返回错误；fs 刷新失败不影响列表。只读：不改 mounts.json、不调用 mount/unmount。v1 <code>list_network_drives</code> 不变（不包含 WinFsp 盘）。

**<code>shutdown</code>**（显式安全退出/CLI 优雅停止）：

- 仅处理本服务实例自己的挂载：fs 管理器中全部自有虚拟盘（Mounted + Failed 待回收）与内存 ledger 中本实例成功挂载且尚未卸载的 WebClient 盘。
- WinFsp：逐项等价于 <code>unmount_v2</code> 的自有分支；成功记入 <code>unmounted</code>（mode=WinFsp）；失败记入 <code>failed</code>。不因一项失败停止其余。
- WebClient ledger 项：复用 v1 归属+卸载逻辑；成功→<code>unmounted</code>（mode=WebClient）并移除 ledger；已不存在或不再匹配（外部接管/记录被改）→ 不调用 disconnect/不改外部，安静移出 ledger（不宣称已卸载、不计 failed）；归属无法确认（mounts.json 损坏等）或 disconnect/入口移除失败 → <code>failed</code>，保留 ledger 供重试。非本实例创建的旧/CLI/其他进程 WebClient 映射不在 ledger，不处理。
- 不读写 ui.json/auto_remount（由 GUI 负责）；不清配置/密码；不删除快捷方式以外用户文件。返回 <code>Ok(outcome)</code> 除非内部锁等全局故障；调用方用 <code>is_clean()</code> 判断。可重复调用。进程被强杀不保证执行；此时虚拟盘随进程消失，WebClient 映射可能保留（v1 同）。

### 7.4 错误码扩展与映射

<code>ErrorCode</code> 只追加一个变体（<code>as_str</code> 稳定输出大写下划线）：

| 新变体 | as_str() | 触发条件（v2） |
| --- | --- | --- |
| <code>WinFspUnavailable</code> | <code>WINFS_UNAVAILABLE</code> | WinFsp 模式预检/挂载时官方 WinFsp 2.2 未安装、版本不符、DLL/驱动加载或初始化失败；消息须含安装 2.2 或显式切换 WebClient 的建议；不得自动调用 WNet |

fs → core 映射（保留/规范化中文单行消息，保留 win32_code；核心可改写为含动作建议的脱敏文案）：

| FsErrorKind | Core ErrorCode |
| --- | --- |
| InvalidUrl | InvalidUrl (<code>INVALID_URL</code>) |
| UnsupportedScheme | UnsupportedScheme |
| InsecureHttpNotAllowed | InsecureHttpNotAllowed |
| InvalidCredentials | InvalidCredentials |
| InvalidDriveLetter | InvalidDriveLetter |
| DriveInUse | DriveInUse |
| NoFreeDriveLetter | NoFreeDriveLetter |
| WinFspUnavailable | WinFspUnavailable (<code>WINFS_UNAVAILABLE</code>，新) |
| AuthenticationFailed | AuthenticationFailed |
| NetworkError | NetworkError |
| MountFailed | MountFailed |
| NotManaged | NotManaged |
| NotConnected | NotConnected |
| UnmountFailed | UnmountFailed |
| Internal | Internal |

v1 的 21 个 <code>as_str</code> 与语义见 ADR-0001 §8.5，全部保持不变；旧测试对 <code>ErrorCode::as_str</code> 的断言不修改。v2 单测须覆盖新变体字符串及上表每项。GUI 只依据 <code>ErrorCode</code>/<code>message</code> 展示，不解析 Win32 码；对 <code>WINFS_UNAVAILABLE</code> 必须展示明确提示与回退指引，不自动切换。

## 8. 状态文件、schema 与兼容

### 8.1 文件归属总表（默认 <code>%APPDATA%\WinWebDAV</code>）

| 文件/位置 | 内容 | 所有者 | v2 变化 |
| --- | --- | --- | --- |
| <code>config.json</code> | v1 schema_version=1：id/name/url/drive/username；无密码 | core | 不变；不新增 mode；v2 不改写旧值 |
| <code>secrets\&lt;id&gt;.dpapi</code> | 仅显式记住密码时的当前用户 DPAPI 原始密文 | core | 不变；5C 只经核心 DPAPI 解密，绝不读取明文或复制密文 |
| <code>mounts.json</code> | v1 schema_version=1：仅 WebClient 托管映射 {drive, remote_name=规范化 URL} | core | 不变 schema；仅 WebClient 路径读写；WinFsp 不写；旧值原样可读 |
| <code>ui.json</code>（新） | GUI 偏好 + auto_remount 标记；无密码/密文/令牌 | **仅 GUI**（app） | v2 新增；core/CLI 不读写；见 8.2 |
| <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run</code> 值 <code>WinWebDAV</code> | 自启命令行（当前 exe + <code> --minimized-to-tray</code>） | 仅 GUI；卸载器可清理 | v2 新增；默认不存在；不是 ui.json 字段 |
| 安装目录/许可及卸载项 | 程序文件、许可、MSI、快捷方式 | 安装程序/卸载器 | v2 新增；见第 11 节 |

- core 继续只原子写自己的三个状态位置；GUI 只原子写 ui.json 与注册表 Run（v1 “仅 core 访问数据目录”对 ui.json 的明确例外）。不得把密码、DPAPI 明文、Authorization、Cookie、令牌写入 ui.json/Run/安装日志。
- 所有 JSON 写入：同目录临时文件→刷新→原子替换，失败清理临时文件；不留下截断旧文件。v2 不要求跨进程文件锁；单进程内串行；不运行多个 GUI 实例（见第 14 节假设 H14）。

### 8.2 <code>ui.json</code>（schema_version = 1，仅 GUI 读写）

路径：<code>%APPDATA%\WinWebDAV\ui.json</code>（APPDATA 缺失/不可用时，GUI 仍运行，全部设置使用内存默认值并提示不可持久化；不崩溃）。

~~~json
{
  "schema_version": 1,
  "close_action": "ask",
  "default_mount_mode": "winfsp",
  "auto_remount": [
    { "profile_id": "p_0123456789abcdef", "mode": "winfsp" }
  ]
}
~~~

| 字段 | 类型/取值 | 默认（缺失文件/缺字段） | 语义 |
| --- | --- | --- | --- |
| <code>schema_version</code> | 整数，仅接受 <code>1</code> | 无默认：缺失/非 1 → 文件无效 | 版本门禁 |
| <code>close_action</code> | <code>"ask"</code> / <code>"minimize_to_tray"</code> / <code>"exit"</code> | <code>"ask"</code> | 主窗口点 X 的行为；见第 9 节。取消永不写入 |
| <code>default_mount_mode</code> | <code>"winfsp"</code> / <code>"webclient"</code> | <code>"winfsp"</code> | GUI 下次启动的默认挂载方式；不影响 CLI/已有自动重挂条目 |
| <code>auto_remount</code> | 数组，每项恰好含字符串 <code>profile_id</code>（匹配 ^p_[0-9a-f]{16}$）与 <code>mode</code>（<code>"winfsp"</code>/<code>"webclient"</code>） | <code>[]</code> | 5C 自动重挂意图列表；按数组顺序尝试；同一 profile_id 至多一项（重复读取时后者覆盖前者；保留首次位置或移至末尾均可，只要至多挂载一次）；不含密码 |

- 文件为 UTF-8 JSON；未知字段读取时忽略；对象成员顺序无关；<code>auto_remount</code> 中多余未知字段忽略但不解释为凭据。
- **容错**：文件缺失 → 全默认，无警告。文件不可读、非 JSON、非对象、<code>schema_version</code> 缺失/不为 1、任一已识别字段类型错误或枚举非法（含 auto_remount 项格式非法、profile_id 格式非法、mode 非法）→ **整份无效**：内存使用全部默认值（<code>close_action="ask"</code>、<code>default_mount_mode="winfsp"</code>、<code>auto_remount=[]</code>，即本次不自动挂载任何内容），绝不从损坏文件部分读取自动重挂；GUI 启动时通过状态区/托盘气泡给出**非阻塞**中文提示（不弹阻塞 MessageBox），不崩溃；在用户显式修改设置之前不得自动重写/覆盖损坏文件，显式修改后以原子替换写入合法新文件。
- **写入失败**：保留旧文件不损坏；关闭行为的内存值回退为 <code>ask</code>（本次已选动作仍执行，下次需重新询问），显示非阻塞提示；模式偏好保存失败仅提示、不影响内存本次选择；auto_remount 写入失败须提示（可能影响下次自动重挂），不能假装已保存。所有错误脱敏、不含敏感信息。
- 原子写、单进程内串行；GUI 为唯一写者。卸载器仅在用户显式选择清理时删除整个数据目录（含 ui.json）。

### 8.3 旧数据兼容规则

- v1 的 <code>config.json/secrets/mounts.json</code> 字节格式不变：v2 core 读取旧文件行为同 v1（缺失视为空/无；损坏/非法/不支持版本返回 <code>CONFIG_CORRUPT</code> 且不重写；未知字段忽略）。v2 升级不迁移、不清空、不重写旧配置；旧 DPAPI 密文继续由同用户解密。
- <code>mounts.json</code> 仅属于 WebClient 路径。WinFsp 挂载既不写新记录，也不删除/修改旧的 WebClient 记录；旧版本 v1 程序可继续读取该文件。v2 WebClient 模式与 v1 完全互操作（同一 schema/归属判定）。
- 旧 v1 仍可能有 WebClient 映射跨升级保留（本会话已有映射）：v2 GUI 默认 WinFsp 不接管它；<code>list_drives</code> 会把它作为 WNet 项显示（有记录匹配则 managed）；GUI 可选择断开；v2 退出只清本实例 ledger 的 WebClient 映射，旧映射不属于本实例不自动断开。
- 旧 96 项测试必须继续原样通过（t2/t7/t9 记录实际命令与总数）；不得删除/跳过/弱化旧断言。CLI 默认模式改为 WinFsp 后，为保证旧离线错误测试仍按原错误码通过，mount_v2 的校验顺序（7.3）必须先返回输入/配置错误再做 WinFsp 可用性检查；若某个旧测试依赖“默认 WebClient 成功挂载”的真实成功输出，则属契约冲突，t7 须立即报告 captain/architect 而非修改旧断言。

## 9. GUI 生命周期：托盘、关闭、自启与 5C

GUI 仍为原生 Win32 纯 Rust 实现（无 Electron/WebView/第三方运行时）。现有主窗口布局/控件/Tab/Enter/Esc/DPI/Z 序修复与 <code>gui_visibility_probe.py</code> 59 项通过结果必须保持；在此基础上增量加入以下行为。

### 9.1 托盘图标与菜单（Shell_NotifyIconW）

- 进程启动（无论普通还是 <code>--minimized-to-tray</code>）即在任务栏通知区域添加图标：<code>Shell_NotifyIconW(NIM_ADD, NIF_ICON|NIF_MESSAGE|NIF_TIP[, NIF_INFO])</code>，注册消息循环回调；退出时 <code>NIM_DELETE</code>。图标/提示含应用名 <code>WinWebDAV</code>（可含版本/状态摘要，如已挂载数量），不含账号/密码/凭据 URL。图标资源可用系统图标或内嵌资源（不引入外部运行时 DLL/资源目录）。
- 注册 <code>RegisterWindowMessageW("TaskbarCreated")</code>；Explorer 重启后收到该消息重新 NIM_ADD（并可 NIM_MODIFY 更新提示）。NIM_ADD 失败（如启动瞬间 Shell 未就绪）不崩溃，可重试/在 TaskbarCreated 恢复；若以 <code>--minimized-to-tray</code> 启动且无法添加托盘图标导致完全不可见，应显示主窗口并给出可读提示，不能留一个无入口的隐形进程。
- 交互：托盘图标双击（<code>WM_LBUTTONDBLCLK</code>）与菜单“显示主窗口”恢复并前置主窗口（必要时 SW_RESTORE）；右键（<code>WM_RBUTTONUP</code>/<code>WM_CONTEXTMENU</code>）弹出原生弹出菜单（<code>TrackPopupMenu</code>，按规范 SetForegroundWindow + PostMessage(WM_NULL) 以避免菜单不消失）。
- 菜单项至少：
  1. <code>显示主窗口</code>（默认项；隐藏/最小化时恢复）。
  2. 只读挂载状态区：无挂载时显示 <code>未挂载任何盘符</code>；有挂载时逐项显示盘符、模式与容量真实文字（如 <code>W:（WinFsp）容量未知（服务端未提供配额）</code>；已知则 display_text；WebClient 条目显示其 unknown 文案）。状态项不可触发卸载；数据来自最近一次 <code>list_drives</code>/任务结果，可在打开菜单前刷新缓存但不阻塞 UI。
  3. 设置区：至少提供“关闭时每次询问”的恢复入口（可为主菜单复选项或“设置”子菜单中的可勾选项，标签清晰含“每次询问”；勾选/点击即把 <code>close_action</code> 设回 <code>"ask"</code> 并原子保存；当前已是 ask 时显示为选中状态）。同时主窗口提供等价可发现入口亦可；README 记录确切位置。另须有“登录 Windows 后自动启动（最小化到托盘）”复选框（t6 指定，见 9.3）——可放主窗口设置区；托盘菜单可提供切换但非必需。
  4. 分隔线后 <code>退出</code>：走 9.4 统一安全退出（等同“直接关闭”的退出动作，不再弹关闭选择弹窗；不额外询问“记住”）。
- 主窗口显示/隐藏：最小化到托盘用 <code>ShowWindow(SW_HIDE)</code>（并从任务栏隐藏），保留窗口句柄、消息循环、托盘图标与全部挂载；恢复用显示+前台。关闭主窗口不等于退出进程；只有显式退出/安全退出完成或致命启动错误才结束消息循环并 NIM_DELETE。
- 所有可能阻塞的挂载/卸载/安全退出/容量刷新仍按 v1 在后台工作线程执行，结果回主线程；禁止在 UI 消息循环同步做网络/卸载等待。托盘回调/菜单处理不得重入挂起。

### 9.2 关闭按钮弹窗与记忆

点击主窗口关闭按钮产生 <code>WM_CLOSE</code>；处理状态机：

| 当前状态/close_action | 行为 |
| --- | --- |
| 正在挂载/卸载/安全退出中 | 不弹关闭选择；可忽略关闭或提示操作进行中；不得并发启动第二次退出/卸载 |
| <code>exit</code> | 不弹窗，直接进入 9.4 安全退出 |
| <code>minimize_to_tray</code> | 不弹窗，隐藏到托盘（9.1），进程/托盘/挂载继续 |
| <code>ask</code>（或 ui.json 无效/不可写的回退） | 显示原生任务对话框（推荐 <code>TaskDialogIndirect</code>；若仅用 <code>MessageBox</code> 须实现等价三按钮+复选框语义），必须含三个明确选项：<b>最小化到托盘</b>、<b>直接关闭</b>、<b>取消</b>，以及复选框 <b>记住我的选择</b>（默认未勾选；Esc/关闭对话框等同取消，默认按钮为取消以避免误退出） |

- 用户选“最小化到托盘”：立即隐藏窗口到托盘（同表 minimize）；若勾选“记住我的选择”→ 原子保存 <code>close_action="minimize_to_tray"</code> 后生效（保存失败：本次仍最小化，内存回退 ask，非阻塞提示）。
- 用户选“直接关闭”：进入 9.4 安全退出；若勾选记住→保存 <code>close_action="exit"</code>（保存失败：本次仍尝试安全退出，内存回退 ask，提示）。直接关闭不意味着跳过卸载。
- 用户选“取消”或关闭对话框：窗口保持/恢复可见，不退出、不卸载；即使用户勾了复选框也不得保存（取消不记忆）。
- 不勾选“记住”时：本次按选择执行，但 <code>close_action</code> 维持原来的 <code>ask</code>，下次仍询问。
- “记住”的值只有 <code>minimize_to_tray</code>/<code>exit</code>；恢复询问（设置入口或直接编辑为 ask）后下一次点 X 再次弹窗。程序不得在对话框里把取消/默认路径写成记忆值。

### 9.3 开机自启（HKCU Run）与 <code>--minimized-to-tray</code>

- **注册表精确契约**：键 <code>HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run</code>；值名（REG_SZ，大小写精确）<b><code>WinWebDAV</code></b>；数据为 <code>"&lt;当前 WinWebDAV.exe 的绝对路径&gt;" --minimized-to-tray</code>（路径用 ASCII 双引号包裹，后跟一个空格和该参数；用 <code>GetModuleFileNameW</code> 取当前运行 exe 的完整路径，保留空格/Unicode；不写相对路径、不写 cmd/PowerShell 包装、不带其它参数）。例：<code>"C:\Program Files\WinWebDAV\WinWebDAV.exe" --minimized-to-tray</code>。
- 仅读写 HKCU；不写 HKLM、不创建计划任务/服务/启动文件夹快捷方式；不需要管理员。应用运行时边界同 v1：不修改其它 Run 值；只写入/删除值名 <code>WinWebDAV</code>。
- **UI**：主窗口设置区提供复选框 <code>登录 Windows 后自动启动（最小化到托盘）</code>，默认关闭。启动时读取该值：仅当值存在且数据规范化后等于“当前 exe 绝对路径加引号 + 空格 + --minimized-to-tray”（路径比较不区分大小写，参数精确）才显示为已勾选；值存在但指向其它路径/参数 → 视为未勾选并可给出非阻塞提示（不冒认/不自动改写，除非用户勾选）。勾选：立即写入/更新该值为上述精确数据；失败（拒绝访问等）→ 复选框恢复未勾选 + 可读错误，不崩溃。取消勾选：删除该值（值不存在也成功）；失败→保持勾选状态并提示。卸载器清理策略见第 11 节。安装程序默认不写入该值；升级保留已有值（同路径自然有效；若安装路径变更，安装器按 11.3 更新或明确提示）。
- **启动参数**：<code>WinWebDAV.exe --minimized-to-tray</code>：不显示主窗口、不创建可见任务栏按钮/不激活到前台；仅创建托盘图标并进入消息循环（若托盘创建失败见 9.1 回退显示窗口）。普通无参启动：显示主窗口，不执行 5C 自动重挂。CLI/其他未知参数不属于本契约（GUI 可保持 v1 忽略行为）；<code>--minimized-to-tray</code> 可独立于自启注册手动使用，效果相同（隐藏启动 + 执行 5C）。该参数不改变关闭策略/默认模式；用户从托盘恢复窗口后点 X 仍按 close_action 处理。
- 自启注册失败/不存在不影响手动启动与 WinFsp/WebClient 功能；UI 必须如实显示注册失败，不假装已启用。

### 9.4 安全退出（统一路径）

触发：close_action=exit 的点 X；“直接关闭”按钮；托盘“退出”。（Windows 注销/关机见 9.5，不走交互式路径。）

1. UI 进入“正在安全断开…”状态：禁用连接/断开/退出等易并发操作，后台线程调用 <code>service.shutdown()</code>；主窗口/托盘可显示进行中（不冻结消息循环，允许重绘/托盘响应，但忽略新的关闭请求直到完成）。
2. 若返回 <code>Ok(outcome)</code> 且 <code>outcome.is_clean()</code>（<code>failed</code> 为空；无自有挂载时也为 clean）：
   - 清除 ui.json 中全部 <code>auto_remount</code> 为空数组并原子保存（保留 close_action/default_mount_mode；若此前 ui.json 损坏则使用内存默认值写合法文件；写入失败时给出可见提示，说明下次登录可能仍会尝试按旧记录重挂，但不能因此把未卸载成功说成成功）。**显式退出成功后不应在磁盘留下任何自动重挂条目**。
   - 移除托盘图标（NIM_DELETE）、销毁窗口、结束消息循环，进程以正常退出码 0 结束。任何未捕获后台线程/主机线程不得阻止退出（shutdown 已停止本实例虚拟盘）。
3. 若 <code>outcome.failed</code> 非空或 <code>shutdown()</code> 返回全局错误：**不退出、不清理 auto_remount、不移除托盘图标**；恢复/显示主窗口（若原在托盘中则应让用户看见）并显示可读中文错误，列出每个失败盘符/模式/原因与重试建议；用户可关闭正在占用文件的程序后重试退出，或取消继续使用。不得静默强制结束，也不得把仍有挂载报告为“已安全退出”。（对 WinFsp 停止失败同理保留进程；不得吞掉失败。）
4. 退出完成前不得写入 auto_remount 变更；失败后应用仍在运行且其挂载/记录仍有效。显式单盘断开走 <code>unmount_v2</code>，成功后仅移除对应自动重挂项；失败则保留记录并显示错误，不退出。

**关键语义（5C 与显式退出的关系）**：<code>auto_remount</code> 表示“最后一次已知仍在使用、期望下次登录恢复的挂载意图”。显式退出会真正卸载本实例盘符，因此在退出成功后清空意图（t6：用户直接关闭时清除记录；托盘“退出”按本 ADR 同样处理）。只有未经过显式退出清理的终止——Windows 注销/关机/重启导致的会话结束、崩溃、强杀/断电——才保留记录，成为下次 <code>--minimized-to-tray</code> 启动的 5C 输入。这样既不违反“直接关闭要安全卸载本应用盘符”，也让 5C 在“最小化到托盘常驻 → 关机/重启 → 下次登录自启”与异常恢复场景中可用。用户直接关闭后的下次登录只会启动到托盘，不会自动重挂未显式要求保留的连接；需重挂时手动连接（或此前保持常驻到会话结束）。

### 9.5 Windows 注销/关机/重启（会话结束）

- 处理 <code>WM_QUERYENDSESSION</code>：不弹关闭选择/不阻止会话结束（返回 TRUE 或按系统允许流程快速返回）；<code>WM_ENDSESSION</code>（wParam TRUE）时：不弹任何阻塞对话框、不写 auto_remount 清理、不改 close_action；尽力在系统给定时限内停止自有 WinFsp 虚拟盘/断开 ledger 映射并 NIM_DELETE（best-effort；不做长时间重试/不要求成功），随后让进程结束。即使来不及完成，进程终止会使虚拟盘消失，Windows 会话结束会清理网络映射；驱动器/系统负责回收。
- 此路径的目的是保留 <code>auto_remount</code> 供下次登录 5C；不可在此路径清空列表。若实现来不及截获 WM_ENDSESSION，记录同样保留（写盘已发生在挂载成功时）。安装程序请求关闭应用不等于退出意图；安装器应优先提示用户用正常界面退出或结束进程；若通过 WM_QUERYENDSESSION/Restart Manager，记录保留，下次自启重挂，属可接受。

### 9.6 5C 自动重挂精确算法（仅 --minimized-to-tray 启动时）

运行在后台线程/启动任务中，绝不阻塞托盘图标创建、消息循环或窗口恢复；同一时刻不与用户手动连接并发（启动初期禁用相关操作直到自动阶段结束或逐项串行）。

1. 加载 ui.json（8.2）。若无效 → 使用默认值且 <code>auto_remount=[]</code>，非阻塞提示，**不自动挂载任何内容**。
2. 读取本次启动时的 <code>auto_remount</code> 快照（按数组顺序）；对每项：
   - 调核心 <code>get_profile(profile_id)</code>。不存在（<code>PROFILE_NOT_FOUND</code>）→ 不挂载；从列表移除该失效项（原子写回若可；写失败仅提示）；可托盘非阻塞提示“配置已不存在，跳过自动重挂”。
   - 若 <code>has_saved_password == false</code> → **绝不挂载**（不使用空密码/Inline/不提示输入）；移除该项并（如可）保存；可非阻塞提示“未保存密码，未自动重挂”。绝不把用户曾经输入但未记住的密码用于自动连接。
   - 若配置的规范化 <code>url</code> 以 <code>http://</code> 开头（或核心 <code>normalize_url</code> 后非 https）→ **不自动挂载**（明文 HTTP 每次必须显式允许；条目仅 profile_id+mode 不携带也不应推定长期同意）；移除该项并可非阻塞提示“明文 HTTP 配置不会自动重挂，请手动连接并确认风险”。不弹出风险确认框阻塞启动。
   - 否则（HTTPS + 有保存密码）：构造 <code>MountRequestV2{ url: profile.url.clone(), drive: match profile.drive { Auto => None, Fixed(d) => Some(d) }, username: profile.username.clone(), password: PasswordSource::Saved{ profile_id }, allow_http:false, mode: entry.mode }</code>，调用 <code>service.mount_v2</code>。**mode 完全按记录**：entry.mode=WinFsp 即使当前默认是 WebClient 也只用 WinFsp；反之亦然；绝不自动换模式重试。
     - 成功：把该挂载纳入本 GUI 实例的显示与生命周期 ledger（记录 drive/profile_id/mode），保留该条 <code>auto_remount</code>（已存在，不重复写）；更新托盘提示/状态。若 mount_v2 返回 <code>DRIVE_IN_USE</code> 等失败见下；本实现不主动接管已有映射/虚拟盘。
     - 失败（<code>WINFS_UNAVAILABLE</code>、<code>WEBCLIENT_UNAVAILABLE</code>、<code>NETWORK_ERROR</code>、<code>AUTHENTICATION_FAILED</code>、<code>CREDENTIAL_PROTECTION_FAILED</code>、<code>DRIVE_IN_USE</code>、<code>NO_FREE_DRIVE_LETTER</code>、<code>CONFIG_CORRUPT</code> 等）：**非阻塞**呈现——托盘气泡（<code>NIM_MODIFY</code> + <code>NIF_INFO</code>，标题/正文含配置名或“自动重挂失败”、模式与中文原因摘要，不含密码/凭据 URL）及主窗口状态区消息；绝不 MessageBox/模态阻塞、绝不崩溃、绝不自动切换另一模式。记录在本次运行期间保留（以便状态可见；它仍标记上次期望），继续下一项。本次启动后是否重试由下次带 <code>--minimized-to-tray</code> 启动决定，不实现自动定时重试循环。
3. 自动阶段失败不影响托盘常驻/用户手动操作。用户手动成功连接同一 profile（即使之前自动失败）→ upsert 该 profile_id 的记录为实际模式（若已保存密码）；显式断开/退出按 9.4 处理。
4. **不自动挂载**：未经实际成功挂载的已保存/未保存配置、仅被下拉框选中但未连接的配置、无保存密码的配置、明文 HTTP 配置、记录缺失/损坏/未知版本的内容、其他用户配置、外部映射、旧 v1 mounts.json 中无 ui.json 记录的映射。v1 旧映射不会因升级被 5C 重挂。
5. **记录维护（GUI 内存 + ui.json）**：
   - 手动或自动挂载成功（v2 <code>mount_v2</code> 成功）且该次连接对应一个已保存配置（profile_id 已知）且核心 <code>get_profile</code> 返回 <code>has_saved_password == true</code> → upsert <code>{profile_id, mode=实际成功模式}</code> 并原子保存 ui.json。若本次是勾选“记住密码”首次保存：须在成功后按 v1 规则先 <code>store_password</code> 成功、确认 <code>has_saved_password</code> 为真，再写记录；保存密码失败或未勾选/未保存 → 不写记录（若已有该 profile 的旧记录则移除并保存）。仅直接输入 URL/用户名（无保存配置）→ 不记录。
   - 显式 <code>unmount_v2</code> 成功：按该盘对应的 profile_id 移除其 <code>auto_remount</code> 项并原子保存（即使该连接不是自动重挂来的）；失败不改记录。
   - 用户取消“记住密码”保存成功（forget_password/清空）或删除配置成功 → GUI 移除对应 profile_id 的记录并保存；下次启动即使旧 ui.json 有残留，也因 <code>has_saved_password=false</code>/<code>PROFILE_NOT_FOUND</code> 不挂载并清理。
   - 显式安全退出 clean 成功：清空全部 <code>auto_remount</code> 并保存（9.4）。任何保存失败均非阻塞提示，不谎报已保存；退出清理写入失败时仍按 clean 退出的提示说明下次可能重试旧记录。
   - 记录仅 <code>profile_id</code> + <code>mode</code>（及 schema 必需字段）；不含密码、密文、URL、用户名、盘符、令牌。若实现希望保存盘符/URL 以辅助，须先修订 ADR，不得擅自添加敏感或额外字段。
6. 手动普通启动不触发 5C，也不清空记录；若用户随后正常挂载其他配置，仅追加/更新对应该配置的记录；最终显式退出成功会全部清空。

### 9.7 GUI 模式与容量界面增量

- 主窗口增加“挂载方式”选择控件（标签明确），默认加载 <code>ui.json.default_mount_mode</code>（缺省 WinFsp），显示 <code>MountMode::display_name()</code>；保留现有 URL/盘符/配置/凭据控件与行为。选择 WebClient 时仍按 v1 发送 HTTP 风险确认等；选择 WinFsp 时同样在 http 且未允许时由 GUI 风险确认（确认后才构造 <code>allow_http=true</code>），HTTPS 默认。
- WinFsp 可用性展示：GUI 可在启动/刷新时调用核心 <code>winfsp_availability()</code> 显示状态（可用版本或不可用原因）。若默认/选择 WinFsp 但不可用，连接尝试必须展示第 4.2 节中文错误与安装/显式切换指引；不自动改变下拉框。WebClient 不可用只在尝试时由核心错误给出；不自动切换。
- 连接成功/刷新/断开后的状态区与托盘状态必须显示每个自有挂载的盘符、模式与容量真实文字（6.3）。在 123pan + WinFsp 默认模式，GUI 必须显示 <code>容量未知（服务端未提供配额）</code> 及 Explorer 可能无容量条/0 字节的说明；不得显示 C: 的总量/可用值，也不得显示“0 字节”作为真实容量结论。已知配额时显示 <code>CapacityReport::display_text()</code>（总计/已用/可用）。
- GUI 只经核心 v2 方法挂载/卸载/列举/关闭；v1 方法不再被 GUI 主流程使用（旧消息格式化单测可保留/更新）。自动重挂/手动挂载都走 <code>mount_v2</code>；<code>shutdown()</code> 用于退出；单盘断开用 <code>unmount_v2</code>；刷新用 <code>list_drives</code>+<code>winfsp_availability</code>。

## 10. CLI v2 契约（<code>winwebdav-cli</code>）

v1 的密码来源、HTTP 门禁、输出方向（成功 stdout；警告/错误 stderr）、退出码 0/1/2、不回显密码等规则全部沿用；v2 增量如下（帮助文本必须更新并覆盖新语法/默认模式/前台常驻说明）。

### 10.1 语法

~~~text
winwebdav-cli --help | -h
winwebdav-cli --version | -V
winwebdav-cli list
winwebdav-cli status
winwebdav-cli mount <URL> --username <NAME> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli mount --profile <PROFILE_ID> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli unmount <DRIVE>
~~~

- <code>--mode &lt;winfsp|webclient&gt;</code>：仅 <code>mount</code> 接受；大小写精确；缺省 <code>winfsp</code>；其它值/缺值/重复给不同值 → 用法错误退出 2（<code>ERROR&lt;TAB&gt;USAGE&lt;TAB&gt;…</code>，stdout 空）。<code>list/status/unmount</code> 出现 <code>--mode</code> 等选项 → 用法错误（v1 规则）。
- 其余 URL/profile/drive/密码来源/allow-http 规则与 ADR-0001 §9 完全一致；Saved 密码只在核心解密，身份不符/无密文仍按 v1 错误。密码绝不出现在 argv/stderr/stdout/日志。
- <code>status</code>（v2 新增，必须实现）：面向脚本与用户的只读摘要，给本进程可见的挂载/模式/容量文字及 WinFsp 可用性；不修改任何状态、不挂载、不卸载、不写 ui.json，不读取其他进程内存。输出格式见 10.3。

### 10.2 mount 的两种模式行为

- **<code>--mode webclient</code>（兼容一次性）**：完全保持 v1：成功 stdout 恰一行 <code>MOUNTED&lt;TAB&gt;&lt;盘符&gt;&lt;TAB&gt;&lt;规范化URL&gt;</code>，仅 http 允许时 stderr 先打 <code>WARNING&lt;TAB&gt;INSECURE_HTTP&lt;TAB&gt;…</code>；进程退出 0，映射保持（由 Windows 会话管理）；退出码/错误码不变；不打印容量数字。旧脚本请显式加 <code>--mode webclient</code>（v2 默认已改 WinFsp）。
- **<code>--mode winfsp</code>（默认，前台常驻）**：v2 暂不提供后台守护/跨进程宿主。CLI 进程自己在 <code>main</code> 线程调用 <code>mount_v2</code>；成功后：
  - stdout 依次输出三行（UTF-8 + LF，无 ANSI；尖括号为占位，实际以真实 TAB 分隔）：
    ~~~text
    MOUNTED<TAB><盘符><TAB><规范化URL>
    MODE<TAB>winfsp
    CAPACITY<TAB><CapacityReport::display_text()>
    ~~~
    例如 123pan 空配额第三行精确为 <code>CAPACITY&lt;TAB&gt;容量未知（服务端未提供配额）</code>。若允许的 http 成功，stderr 仍先有且仅有一次 <code>WARNING&lt;TAB&gt;INSECURE_HTTP&lt;TAB&gt;…</code>。
  - 随即进入常驻服务循环（阻塞等待终止信号；不得忙等占满 CPU），虚拟盘由本进程托管；进程存在期间盘符可供资源管理器/其他程序使用。帮助文本与启动提示（stderr 可选）应明确提示“按 Ctrl+C 安全卸载并退出”。
  - 注册控制台控制处理器（<code>SetConsoleCtrlHandler</code>）或等价机制处理 Ctrl+C / Ctrl+Break / 关闭控制台：第一次事件触发 <code>service.shutdown()</code>（在允许时限内有界完成；停止自有虚拟盘/断开本实例映射）；若 <code>outcome.is_clean()</code>：stdout 追加 <code>UNMOUNTED&lt;TAB&gt;&lt;盘符&gt;</code>，进程以 0 退出。若存在失败项：stderr 输出一行 <code>ERROR&lt;TAB&gt;UNMOUNT_FAILED&lt;TAB&gt;&lt;中文摘要&gt;</code>，退出码 1；进程终止后其虚拟盘由系统回收（不留下跨进程卷）。第二次 Ctrl+C/关闭控制台事件或处理超时允许立即终止（不可保证额外输出）。在收到终止信号前不主动退出。
  - CLI 不读写 ui.json/auto_remount，不触发 5C；不调用 <code>shutdown</code> 以外方式保留虚拟盘。因 CLI 是前台宿主，脚本要后台运行需自行以作业控制/服务包装保持该进程存活；不要误以为打印 MOUNTED 后进程已退出。
- CLI <code>mount</code> 的校验顺序与核心 7.3 一致：输入/配置错误先于 WinFsp 可用性；因此旧离线错误测试（无效 URL/HTTP/凭据/配置不存在/APPDATA 不可用）无需真实 WinFsp 也按旧错误码退出 1/2。WinFsp 不可用时默认 mount 返回 <code>WINFS_UNAVAILABLE</code> 退出 1，stderr 中文消息提示安装 WinFsp 2.2 或使用 <code>--mode webclient</code>，绝不自动切换；显式 webclient 不可用为 <code>WEBCLIENT_UNAVAILABLE</code>。

### 10.3 list / status / unmount 输出与退出码

- <code>list</code>：保持 v1 精确格式/语义：每行 <code>&lt;盘符&gt;&lt;TAB&gt;&lt;managed|external&gt;&lt;TAB&gt;&lt;Windows 报告的原始远程名&gt;</code>，按盘符升序，仅当前 WNet 网络驱动器（含外部 Z:）。<code>list</code> 新进程不能看到其他进程的 WinFsp 虚拟盘（它们不是 WNet 连接；进程内 fs API 的 <code>list/status</code> 才可见）；帮助/README 必须说明，GUI 状态/托盘才显示完整统一视图。成功 0（无连接零行）；APPDATA/mounts.json 损坏等错误同 v1（如 <code>CONFIG_CORRUPT</code>/<code>CONFIG_IO</code>）。
- <code>status</code>：只读；成功退出 0，stdout 稳定文本行（LF；无颜色；实际以 TAB 分隔，下列尖括号为占位）。至少包含：
  - 一行 <code>WINFS<TAB><available|unavailable><TAB><version 或原因串></code>：可用时第三列为探测到的版本（如 2.2.26323）；不可用时第三列为 <code>NotInstalled</code>/<code>UnsupportedVersion:&lt;found&gt;</code>/<code>LoadFailed</code> 占位（不得含敏感信息）。不因不可用而退出非 0（这是状态报告）。
  - 对 <code>list_drives()</code> 每一项一行，按盘符升序：<code>DRIVE<TAB><盘符><TAB><winfsp|webclient><TAB><managed|external><TAB><display_text()><TAB><remote_name></code>（各列不含 Tab/换行；remote_name 对 WinFsp 是规范化 URL，对 WNet 是原始远程名；display_text 列直接使用容量真实文字，不额外加 “CAPACITY”）。无驱动器时只输出 WINFS 行。错误（如 mounts.json 损坏/APPDATA 不可用）→ stdout 空、stderr ERROR 行、退出 1（与 list 一致）。由于是独立进程，通常只列 WNet 与外部项；核心/库的 status 逻辑须有单测覆盖自有 WinFsp Mock 条目与两种容量文案。
  - 不打印 C: 回退数字；WebClient 项显示 <code>容量未知（WebClient 兼容模式不读取服务端配额）</code>。
- <code>unmount &lt;DRIVE&gt;</code>：保持 v1 输出 <code>UNMOUNTED&lt;TAB&gt;&lt;盘符&gt;</code> 退出 0；仅当归属模式为 WebClient 且 v1 托管匹配，或目标为本进程自有 WinFsp（CLI 一次性进程通常没有）时成功。<code>unmount</code> 新进程对前台 <code>mount --mode winfsp</code> 正在托管的本地虚拟盘：核心返回 <code>NOT_MANAGED</code>（盘符被其他进程的卷占用，绝不停止它），stderr <code>ERROR&lt;TAB&gt;NOT_MANAGED&lt;TAB&gt;…</code> 退出 1，消息须提示“应用内虚拟盘由运行挂载的进程托管；请在托管窗口按 Ctrl+C 或在该程序中安全退出/断开”。对外部映射/外部本地盘仍 <code>NOT_MANAGED</code>；对不存在盘符 <code>NOT_CONNECTED</code>。没有 <code>--force</code>。
- 退出码总表：0 成功/帮助/版本/WinFsp 前台正常收到终止信号并安全卸载；1 核心操作失败或 WinFsp 前台安全卸载失败（stderr ERROR 单行）；2 用法/参数/编码错误。前台常驻期间没有“成功后立即退出 0”，直到安全卸载完成才以 0 结束。
- 帮助文本必须新增：<code>--mode</code>、默认 WinFsp、前台常驻/Ctrl+C、WebClient 兼容旧行为、<code>status</code> 格式、WinFsp 不可用提示、容量文字与 Explorer 限制说明；保留 v1 密码来源/退出码/示例。旧 CLI 测试若对照帮助内容，只可追加新契约断言，不得删除覆盖项。

## 11. 安装、升级、卸载与许可（7B）

### 11.1 交付物与安装布局

- 交付安装程序 <code>dist/WinWebDAV-Setup.exe</code>（构建脚本可复现产出；具体技术 Inno Setup/NSIS/自研引导器等由 release-dev 选择并记录工具来源/版本/离线可复现方式，不散落临时下载物到系统）。必须同时仍产出 <code>dist/WinWebDAV.exe</code>、<code>dist/winwebdav-cli.exe</code>；<code>winwebdav-vdisk.exe</code> 不要求进入 dist/安装包。
- 默认按机器安装到 <code>%ProgramFiles%\WinWebDAV</code>（即 <code>C:\Program Files\WinWebDAV</code>；静默测试可用隔离安装目录参数，但真实默认路径必须可用）。安装程序在需要安装 WinFsp 或写 Program Files/卸载项时请求管理员提权（正常 Windows UAC/MSI 流程）；不绕过签名/UAC/安全提示。应用运行时（已安装后的 WinWebDAV.exe/CLI）仍不提权、不写 HKLM/Program Files（只读自身资源除外）。
- 安装到安装目录的内容至少：
  - <code>WinWebDAV.exe</code>、<code>winwebdav-cli.exe</code>（来自最终 release 构建，与 dist 哈希记录一致）；
  - 项目 <code>LICENSE</code>（MIT 原文，不得改换行/内容）；
  - <code>vendor\winfsp\winfsp-2.2.26323.msi</code>：与仓库文件及官方原件逐字节相同（SHA-256 <code>36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19</code>，2,220,032 字节）；安装器内嵌/extract 的副本也必须是同一原始字节，不得重打包、改名内容、打补丁或重新签名；
  - WinFsp 的 GPLv3+FLOSS 例外许可原文 <code>vendor\winfsp\LICENSE.txt</code>（或 <code>licenses\WinFsp-LICENSE.txt</code>，不改内容）及来源声明/版权声明；
  - <code>THIRD-PARTY-NOTICES.txt</code>（或等价）：WinFsp 项目版权与例外、winfsp/winfsp-sys crate（LGPL-3.0-only，上游仓库与版本）、Rust crates 许可清单及适用全文/源码获取说明、本项目 MIT；具体文本由 t8 产出并由 t11 复核；
  - 用户文档（README/安装与使用说明，至少涵盖 v2 模式、容量限制、托盘/自启、许可；t10 产出后由 t8 打包或安装器引用仓库 README 的发布版）。可选附带 <code>README-v2.md</code>。
- **开始菜单**：在公共（所有用户）开始菜单创建 <code>WinWebDAV</code> 文件夹（或等价唯一可识别项），至少包含快捷方式 <code>WinWebDAV</code> 指向安装目录的 <code>WinWebDAV.exe</code>（无参数，正常显示主窗口）；建议同时提供 <code>WinWebDAV 命令行</code> 指向 <code>winwebdav-cli.exe</code>（如创建须正常打开控制台）。不得把 <code>--minimized-to-tray</code> 放在开始菜单快捷方式；不要求桌面快捷方式。卸载时只删除本安装器创建的快捷方式/文件夹（若文件夹为空则删）。

### 11.2 WinFsp 检测与安装行为

- 安装器启动后先只读检测系统是否已有合适 WinFsp（可用注册表/WinFsp MSI 产品信息/已安装 <code>winfsp-x64.dll</code> 版本等可靠方式；在报告中记录实际检测依据与结果）。目标合适版本为 <b>2.2.x</b>（本包随附 2.2.26323）。
- 分支：
  1. **未安装或已装版本 &lt; 2.2（含 2.1）**：通过正常 Windows Installer 流程/提权运行随附的原始 MSI（可交互或标准静默开关，由 release-dev 选择；不得绕过 UAC/签名/安全提示）；等待其成功完成。若用户取消/失败/需要重启未满足 → 中止本应用安装并以非零退出（不得在未满足 WinFsp 的情况下显示安装成功）。
  2. **已安装 2.2.x（含本机当前已装 2.2）**：不重新安装、不降级、不覆盖；继续安装应用文件。安装日志记录检测到的版本/跳过原因。安装包仍携带原始 MSI/许可供校验/修复。
  3. **已安装更高版本（&gt;=2.3 等未知版本）**：不擅自降级/卸载；可以继续安装并在 UI/日志给出“检测到较新 WinFsp 版本，尚未在本组合验证”的警告（不阻止）。不得把未知版本冒称已验证。
- 安装器不得静默修改 WebClient 策略、不写自启 Run 值、不修改系统代理/证书；不替换用户已有 WinFsp 安装目录（例如本机 E:\WinFsp 自定义路径保持原样）。随附 MSI 未修改，必须保留其签名；安装前/后计算内嵌/提取副本 SHA-256 与冻结值比对，不一致则中止安装（防构建/打包损坏），不“修复”原 MSI。
- 实际能否在本会话以管理员完成安装取决于权限/环境（t8/t9 如实记录）；不能执行时至少完成构建、内嵌 MSI 哈希提取校验、静态清单、隔离/非破坏性验证，并给出精确手动验收命令；不得把未运行写成通过。

### 11.3 升级行为

- 再次运行新版安装程序视为升级：检测已安装 WinWebDAV（卸载注册项/安装目录/版本），保留并替换应用文件（先请求/处理正在运行的 WinWebDAV.exe 退出，避免文件占用；不得在用户不知情下强杀造成数据损坏），更新开始菜单快捷方式与卸载项，保持同一 <code>%ProgramFiles%\WinWebDAV</code> 布局（如需迁移须保留数据）。
- **保留用户数据**：升级绝不删除/重置 <code>%APPDATA%\WinWebDAV</code> 的 config.json/secrets/mounts.json/ui.json（v2 schema 向后兼容 v1；ui.json 旧缺字段按默认读取）。旧 v1 数据直接复用；不自动把旧 WebClient 映射转成 WinFsp/不自动 5C 重挂。
- 升级保留用户原已勾选的开机自启：若 HKCU Run <code>WinWebDAV</code> 值原指向本应用已安装 exe，升级后应保持指向（同路径不变则自然有效；若安装路径变更，安装器应更新该值为新 exe 路径+参数或明确提示用户重新勾选；不得把旧路径静默留作失效自启）。安装程序自身永不默认新增自启值。
- WinFsp 按 11.2 检测：已装 2.2.x 则跳过；旧版才安装。升级失败不得留下半截主程序当作成功；旧版本/数据尽量保留（安装器回滚/报错策略记录）。

### 11.4 卸载行为与数据策略

- 卸载入口：Windows“已安装的应用”/控制面板中的 WinWebDAV 卸载项及安装器 <code>/uninstall</code> 或等价静默开关（由 t8 文档化）。运行卸载前提示/请求关闭正在运行的 WinWebDAV GUI；正常退出会安全卸载本实例虚拟盘；若用户拒绝/文件占用，按安装器标准 files-in-use 流程中止或请用户关闭，不强删正在运行进程/不破坏数据。前台 CLI WinFsp 宿主需用户在终端 Ctrl+C 或关闭进程后再卸载（卸载器不跨进程杀虚拟盘；文档说明）。
- 卸载器删除：本应用安装目录内由它安装的文件（exe/许可/说明/MSI 副本）、开始菜单本应用快捷方式、卸载注册项；清理当前用户 HKCU Run 值 <code>WinWebDAV</code>（仅当其数据指向本应用安装的 exe 或确为本应用格式；不删其他 Run 值；若卸载器以提权管理员执行，只清当前管理员 hive 的该值，其他用户残留值由文档说明可手动删除）。不删除/不卸载 WinFsp：它是共享系统组件，可能被其他软件使用；保留其安装并在卸载完成页/README 说明如需移除请用 Windows 官方 WinFsp 卸载流程自行决定。
- **用户数据默认保留**：<code>%APPDATA%\WinWebDAV</code>（config.json、secrets DPAPI 密文、mounts.json、ui.json）默认不删除，便于重装/升级保留配置与已存密码；这些文件含敏感密文与账号 URL，卸载完成页/文档提示用户可手动删除该目录。
- **可选显式清理**：安装器可提供默认未勾选的“同时删除 WinWebDAV 用户数据（配置、已保存密码、界面设置）”选项（交互）及文档化静默参数（如 <code>/CLEANUSERDATA=1</code>，精确由 t8 文档）；仅当用户明确选择时删除且只删 <code>%APPDATA%\WinWebDAV</code> 下本应用拥有的文件/目录（不跟随重解析点、不删目录外内容）。不删除 WebDAV 服务器上的任何文件；不删除外部映射或他人网络位置。残留的本应用命名网络位置快捷方式若存在（异常/崩溃后）在正常退出时已由应用清理，卸载器不强制删除以免触碰用户网络位置；文档说明可在 Explorer 中移除。
- 卸载后再次安装应能复用保留的数据。

### 11.5 许可与声明（强制随发行物）

- **WinFsp**：<code>vendor/winfsp/LICENSE.txt</code> 原文包含 GPLv3 全文与 FLOSS 例外；例外允许在满足条件时链接平台 DLL 与分发未修改的官方安装器。条件包括：软件本身以符合 FLOSS/OSD 的许可分发（本项目 MIT 属之，最终由发布评审确认）；在用户界面和所有面向用户的文档中包含版权声明 <code>WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos</code> 以及 WinFsp 仓库链接 <code>https://github.com/winfsp/winfsp</code>；不得与专有（非 FLOSS）软件链接或一起分发。因此：
  - GUI 必须提供用户可见的声明（例如主窗口状态/“关于/许可”区域或托盘“关于 WinWebDAV”对话框，包含上述完整版权句与可读/可点击链接；README/安装说明亦包含）。CLI <code>--version</code>/<code>--help</code> 可含简短 third-party 指向，文档必须完整。
  - 随附 WinFsp MSI 必须保持未修改官方原件（含其内嵌许可/签名）。不把 WinFsp 代码静态并入本项目；winfsp-rs 只是调用已安装 DLL 的绑定。
  - 安装器 UI/许可页/安装目录/README 应展示 WinFsp 名称、版权、许可文件位置与来源链接，不声称 WinFsp 由本项目所有或为其提供担保。
- **winfsp / winfsp-sys crate（LGPL-3.0-only）**：产品 exe 静态链接这些 Rust crate 的实现代码；MIT 项目与 LGPL 组件的组合须按 LGPLv3 履行通知/许可文本/对应源码提供/可替换重链接等义务。发行物必须包含其版权与 LGPL-3.0 许可文本/链接（上游 <code>https://github.com/SnowflakePowered/winfsp-rs</code>、crates.io 版本与校验和，及仓库 <code>vendor/winfsp-sys</code> 对应的源）；若采用修改版 winfsp-sys，须按 LGPL 提供修改源码；本项目公开源码可作为对应源码的一部分，但打包时不得只写“全部 MIT”。在 <code>THIRD-PARTY-NOTICES</code> 中单独列出，不遗漏 <code>winfsp-sys</code>。
- **Rust 依赖**：按 <code>Cargo.lock</code> 生成第三方声明（名称、版本、许可/链接；至少直接依赖 reqwest/native-tls/roxmltree/url/base64/windows-sys/serde/serde_json 及传递项），随安装目录/README 可查。Windows 组件归 Microsoft。
- **本项目**：MIT 原文保留，<code>LICENSE</code> 的不提交换行差异不得触碰；README/t10 在显著位置写 v2 许可结构（MIT + WinFsp GPLv3+FLOSS + winfsp crate LGPL-3.0），不再沿用 v1 “只依赖 Windows 自带组件”的旧表述作为 v2 结论。
- 本 ADR 不构成法律意见；t8 负责随包文本，t9 独立核对文件存在/哈希/原文，t11 评审许可合规风险。若无法满足 FLOSS 例外或 LGPL 义务，属发布阻塞（见第 14 节 H11）。

## 12. 文件归属、兼容与测试基线

### 12.1 运行时所有权（不得越界）

- 应用/fs 只操作自己在表内的盘符/卷；外部 WebClient 映射（如既有 Z:）与外部本地卷（含其他程序/其他进程的 WinFsp 卷）只读展示或不展示，绝不断开、不覆盖、不停止、不挂接其句柄。GUI 退出只卸载本服务实例 ledger 内的挂载；旧 v1/CLI/其他进程映射不在本实例 ledger（v1 旧映射只读展示、可经用户显式 unmount 操作）。
- CLI 一次性 WebClient 映射在进程退出后仍存在；CLI 前台 WinFsp 盘随进程结束消失；GUI 显式退出安全卸载本实例 WinFsp 与 ledger WebClient。Windows 注销/关机/崩溃由系统回收进程相关卷/会话映射；mounts.json 可能残留的 WebClient 记录仍受 v1 归属保护（下次 unmount/list 不误断外部）。
- 测试只使用专用空闲非 Z 盘符与唯一随机临时目录；真实服务凭据只运行时注入、不落盘/日志/截图/团队消息；结束后删除自己创建的内容并核对盘符/进程/临时文件清理。v2 不改变该安全边界。

### 12.2 兼容性检查清单（下游实现/验证）

1. v1 core <code>public_api/profile_state/service_mock</code>、CLI、app 纯逻辑测试全部保持通过（t2 基线 96；最终实际总数以 t9 记录为准，新增测试不得以修改旧断言替代）。
2. 读取 v1 写的 config.json/secrets/mounts.json：列表/挂载/卸载/迁移均不丢数据；损坏文件仍 <code>CONFIG_CORRUPT</code> 且不重写；旧 mounts.json 不因 v2/WinFsp 挂载被修改；v2 WebClient 修改后的 mounts.json 仍可被 v1 读取。
3. v1 <code>list_network_drives</code>/<code>mount</code>/<code>unmount</code> 行为不变（仅 WebClient）；旧 21 个错误码字符串/语义不变。
4. GUI 既有控件/键盘/DPI/可见性 59 项探针回归；新增托盘/关闭/自启不破坏主窗口；v2 后 GUI 成功连接用 <code>mount_v2</code>。
5. v1 dist 产物被替换为 MSVC v2；<code>scripts/build.ps1</code> 产出两个 exe（及安装包如纳入脚本）并校验哈希；<code>LICENSE</code> 不改。
6. 旧文档不改；如需在 README 顶部引导 v2，由 t10 执行并保留 v1 历史说明/验证报告链接。

## 13. 下游实现对照（无歧义清单）

| 责任 | 必须交付/对接的冻结项 |
| --- | --- |
| fs-dev（t3/t4） | 第 5 节 <code>winwebdav-fs</code> 根导出全部类型/方法/枚举变体；第 6 节解析/容量类型/文案/卷信息映射；<code>winwebdav-vdisk</code> 语法与信号退出；WinFsp 2.2 版本校验 + delay-load（3.1）；真实挂载/读写/清理报告与假设验证（H1–H7） |
| platform-dev（t7，t2 保持旧功能回归） | 第 7 节 core 类型/方法/语义/错误映射（新增 <code>WinFspUnavailable</code>）；core 依赖并重导出 fs 类型；v1 全部不变；CLI 第 10 节；GUI 接线点 9.7 所需核心方法；MSVC/离线构建/workspace 并入；ledger/shutdown；测试（含 mock 模式不串线/不静默降级、旧基线通过） |
| ui-dev（t5/t6） | 第 9 节托盘/菜单/关闭弹窗三选择+记住/恢复/容错；ui.json 精确 schema；HKCU Run 值名/数据/复选框；<code>--minimized-to-tray</code>；5C 记录维护与自动重挂流程/非阻塞提示/不自动挂 http 或无保存密码；容量真实文字显示（与 platform t7 接线）；许可声明可见；现有 GUI 回归 |
| release-dev（t8） | 第 11 节安装包名/路径/内嵌原始 MSI 哈希/检测安装/升级/卸载数据策略/快捷方式/许可原文与第三方声明/开始菜单；实际可运行安装包或如实部分验证报告与手动验收命令 |
| verifier（t9） | 按 requirements-v2 与第 14 节逐条 L0/L1/L2/安装/许可/清理证据；真实服务脱敏；未验证如实；不替实现者宣称通过 |
| architect（t10 文档） | README 按最终实现/ADR/verification-v2 更新：v2 功能、WinFsp 2.2 安装/随附 MSI、默认/回退、CLI 新参数与前台常驻差异、2A/Explorer 实际表现、托盘/关闭/自启/5C 前提与记录清理语义、安装/升级/卸载、许可与第三方、排障、已验证/未验证清单；不得把未验证写成通过 |

## 14. 待验证假设与风险（必须由 t3/t4/t7/t8/t9 实测填写/关闭）

| 编号 | 假设/待验证 | 若被否定的处理 |
| --- | --- | --- |
| H1 | 官方 WinFsp 2.2 已安装于本机（E:\WinFsp，Launcher Running）；非管理员进程可用其驱动挂载本地卷；当前会话 t3 若失败记录准确错误/权限需求，不绕权 | 报告阻塞/所需权限；必要时由队长安排管理员助手验证，不修改契约假装通过 |
| H2 | winfsp-rs 0.13.3（面向 2.1 头/导入库）在 MSVC 下启用 delay-load 后能驱动官方 2.2 DLL/驱动并正确挂载/卸载；<code>winfsp_link_delayload</code> 可用 | 记录准确链接/运行时错误；评估换绑定/加载方式或请求修订 ADR；不得退回硬导入让无 DLL 时无法启动 |
| H3 | vendor/winfsp-sys 本地 patch 的导入库/预生成 bindings 在 MSVC 可链接且离线可复现；其 2.1 DLL 不进入产物 | 调整 patch/构建；若需网络新依赖报告阻塞；发布物不得带 2.1 DLL |
| H4 | WinFsp 对 Unknown 容量接受 total=0/free=0 的卷信息；Explorer/WMI 可能显示无容量条/0 字节/不可用，具体以实测记录；不要求 Explorer 显示“未知”文字 | 若 total=0 导致异常或必须给占位，先报告并修订 2A 展示方案，不得回退 C: 或伪造大数；GUI/CLI 文案不变 |
| H5 | 授权 123pan 在 v2 应用内引擎下 PROPFIND 配额仍为空（ADR-0002 已实测 WebClient/服务返回空）；认证方式（Basic over HTTPS）与 TLS 可被 native-tls/schannel 正常验证 | 记录实际状态/错误；认证/配额解析修复或如实标限制；不打印凭据 |
| H6 | Known 配额路径（total/free/used）可通过本地受控夹具/单元测试验证（当前无已知真实提供配额的授权服务）；Known 文案/卷信息映射可用 mock/夹具验证 | 至少用受控服务/解析单测证明；真实服务 Known 未验证则如实写未验证 |
| H7 | 应用内引擎可对授权真实服务完成 t3 只读与 t4 写路径（新建/覆盖/回读 SHA-256/重命名/MKCOL/删除）且小文件/常规操作无 WebClient 50MB 限制；服务器不支持的操作逐项记录 | 不支持的服务器操作/能力写入 README 限制；原型若仅只读不得宣称写通过 |
| H8 | 原生 TaskDialog/Shell_NotifyIconW/TaskbarCreated 在目标桌面会话可用并可自动验证；托盘图标/气泡/弹窗截图或消息探针可用；可能受桌面会话/焦点限制 | 自动化不可得时用 Win32 消息探针/单测+人工步骤，如实标未验证；不得只凭编译通过宣称交互通过 |
| H9 | 本会话可构建安装程序并做静态/隔离/非破坏测试；实际管理员安装/升级/卸载/开始菜单/检测已装 WinFsp 2.2 可能受非管理员限制 | 完成可完成项，列精确手动验收命令与未验证项，不假称完整安装通过 |
| H10 | HKCU Run 启动带引号 exe + --minimized-to-tray 在标准 Windows 登录生效；测试不长期留真实 Run/APPDATA，写后恢复或隔离 | 记录限制；恢复后核对值/文件无残留；文档给手动验收 |
| H11 | 许可合规路径可行：MIT（OSD）+ WinFsp FLOSS 例外条件满足；winfsp/winfsp-sys LGPL-3.0 的静态链接义务可通过随附许可/声明/源码提供履行；发布物不含专有混合组件 | t8/t11 复核；若不能履行列为发布阻塞并报告 captain，不删减许可/不隐瞒 |
| H12 | ui.json/DPAPI/APPDATA 在当前用户可写；损坏/只读/写入失败按 8.2 回退且不崩溃 | 记录实际错误；测试用隔离 APPDATA，不破坏用户真实配置/密文/映射 |
| H13 | 96 项旧测试在 MSVC t2 后基线及 v2 后仍全部通过；新增测试可离线重复跑（真实 WinFsp/123pan 测试需环境且清理） | 若旧测试与 v2 契约冲突立即报告，不修改旧断言掩盖；失败项如实列 |
| H14 | 单 GUI 实例：HKCU Run 只启动一次 + 用户手动第二实例不支持协调；同时多实例可能共享 ui.json/重复托盘图标，不纳入 v2 承诺（README 限制）；测试/验收避免并发 GUI 实例 | 若需单实例，作为后续增强另行 ADR；不得把未实现说成已支持 |

## 15. 后果、限制与变更流程

- **正面**：默认数据面脱离 WebClient 策略/约 50MB 限制的可能空间（以引擎实测为限），2A 真实配额可显示，虚拟盘为本地卷；WebClient 回退保留 v1 兼容；托盘/自启/5C 补齐桌面体验；安装含官方 WinFsp 与许可。
- **代价/风险**：运行时需官方 WinFsp 2.2 驱动，安装需管理员；应用内 WebDAV 引擎/文件系统是新增攻击面与兼容性责任（凭据/TLS/路径/错误处理须严格）；原生 WinFsp 回调与延迟加载需真实集成验证；winfsp crate LGPL 与 WinFsp 例外的发布合规需 reviewer 复核；Explorer 对 Unknown 容量的显示可能不理想只能如实披露；显式退出清空自动重挂记录意味着“直接关闭后下次登录不自动恢复”，用户若期望登录恢复须保持托盘常驻至关机/注销（README 必须明确）；CLI WinFsp 前台常驻与 v1 脚本差异需在 README/迁移说明突出。
- **修订流程**：实现中发现本文不可行/需改公共签名/schema/默认值/文案，先通知队长与 architect，记录原因与影响，更新本 ADR、requirements-v2 与受影响测试后再实现；实现者不得单方面改契约或把未验证假设写成已支持。旧文档冻结结论不直接改写，只在 v2 文档声明覆盖关系。
