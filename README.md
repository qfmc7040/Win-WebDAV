<p align="center">
  <img src="crates/winwebdav-app/resources/winwebdav.png" width="128" height="128" alt="WinWebDAV 项目图标">
</p>

<p align="center">
  <a href="README.en.md">English</a> · <strong>简体中文</strong>
</p>

<h1 align="center">WinWebDAV</h1>

<p align="center"><strong>把 WebDAV 变成 Windows 资源管理器里的盘符。</strong><br>
原生 Win32 桌面应用 · Rust 实现 · 默认使用应用内 WinFsp 2.2 虚拟盘</p>

> **当前版本：0.2.0（源码）。** 本文档对应当前源码，包含四页原生界面、简体中文 / English 切换，以及新的托盘交互。发布物与验证范围见[发布状态](#发布状态与验证范围)。

## 为什么选择 WinWebDAV

| 你关心的 | WinWebDAV 的做法 |
| --- | --- |
| 像本地磁盘一样用 WebDAV | 默认在应用进程内通过官方 **WinFsp 2.2** 挂载为盘符，资源管理器直接读写。 |
| 兼容旧环境 | 可在设置中**显式**选择 **WebClient 兼容模式**；两种模式不会在后台自动切换，失败时如实报错。 |
| 原生、轻量、可预期 | 纯 Win32 四页界面：首页、挂载、设置、关于。不内置浏览器内核，不驻留无关服务。 |
| 数据掌握在自己手里 | 普通用户权限运行；密码仅由当前用户 DPAPI 保护；无遥测；配置与凭据边界清晰。 |
| 中英文用户都能用 | 界面、托盘菜单、状态消息、确认框即时切换语言；翻译资源可扩展，欢迎贡献其他语言。 |

## 功能亮点

- **四页原生界面**：首页连接 WebDAV；挂载页查看盘符、归属、真实容量并一键打开资源管理器；设置页管理偏好；关于页离线查看许可与第三方声明。
- **两种挂载模式**：应用内 WinFsp 虚拟盘（默认）或显式 WebClient 兼容模式。
- **资源管理器删除行为**：在 WinFsp 虚拟盘中右键选择“移到回收站”或按 Delete 时，会直接向 WebDAV 服务发送永久删除（DELETE），不会在 Windows 本地回收站保留副本，也不能从本机回收站还原；服务端是否另存副本取决于服务端。
- **真实容量与上传兼容**：服务端提供有效配额时显示总计 / 已用 / 可用；无法确定时界面明确显示“容量未知”，绝不用本地磁盘容量冒充。为让 Windows 资源管理器正常复制和上传，卷信息会向系统提供一个固定的兼容可用空间；它只是客户端放行值，不是网盘真实配额。
- **大文件上传**：1 MiB 以内的小文件沿用内存镜像；更大的文件由每个写入句柄在系统临时目录建立私有暂存文件，写完（资源管理器先定长时在最后一块写入）以流式 PUT 上传一次，Cleanup 兜底提交，失败保留暂存并可重试。远端不再按分块反复收到整个文件；单文件暂存上限 1 TiB，实际还受本地临时盘剩余空间、网络与网盘限制；关闭句柄即删除暂存文件。
- **托盘常驻**：左键单击直接打开主窗口；右键打开设置菜单，可切换开机自启、界面语言与关闭行为。托盘使用 Windows 通知图标 v4 回调并兼容旧事件，减少点击响应等待。
- **静默启动（默认开启）**：开机自启或手动启动都直接常驻系统托盘，不弹出、不激活主窗口。设置页“功能偏好”提供“静默启动（开机或手动启动时直接运行在托盘，不弹出主窗口）”复选框；取消勾选并保存后，下次手动启动显示主窗口，而开机自启（<code>--minimized-to-tray</code>）始终静默到托盘。旧版 <code>ui.json</code> 缺少 <code>silent_start</code> 字段时按开启处理；托盘图标不可用时回退显示主窗口并提示。应用已在运行时再次手动启动，仍按单实例规则唤出原主窗口。
- **单实例复用**：同一 Windows 登录会话只保留一个 GUI 主实例。应用已在运行时再次双击快捷方式，只显示、恢复并前置原进程的主窗口，不再创建第二个常驻进程；以 <code>--minimized-to-tray</code> 重复启动则静默退出，不会把隐藏到托盘的主实例唤出。
- **关闭策略**：每次询问、最小化到托盘、直接关闭三种选择；直接关闭与托盘退出都会先安全卸载本实例挂载。
- **开机自启**：只在用户明确勾选时写入当前用户 <code>HKCU\...\Run</code>，不安装服务、不改系统级设置。
- **启动后自动连接**：设置页提供独立开关，默认关闭；开启后，开机自启或手动打开软件都会在后台重连上次成功且已保存密码的配置（可同时重连多个盘），不改变记录的实际挂载模式；规则见下文。
- **软件数据目录**：设置页可查看当前目录、更改目录或恢复默认。新安装默认使用软件安装目录下的 <code>data</code>；首次启动会把旧版 <code>%APPDATA%\WinWebDAV</code> 中的配置、凭据密文、映射记录与界面设置复制迁移，旧文件保留。默认目录不可写时自动回退旧目录并提示。
- **多盘并存**：首页可继续连接其他配置；每个盘独立显示在挂载页，可分别断开，退出时统一安全卸载。
- **安全默认**：HTTPS 校验证书与主机名；明文 HTTP 必须显式确认并给出警告；外部映射与本地卷只读展示，不会被卸载。
- **配套 CLI**：<code>winwebdav-cli</code> 支持脚本化 <code>status</code>、<code>list</code>、<code>mount</code>、<code>unmount</code>。

## 系统要求

| 项目 | 要求 |
| --- | --- |
| 操作系统 | 设计目标为 Windows 10/11 x64；当前实测环境为 Windows 11 x64（非管理员会话）。其他版本与架构未验证。 |
| 默认模式运行时 | 已安装的官方 **WinFsp 2.2.x**。官方安装器随发行包提供，安装过程需要管理员/UAC；应用自身运行时不提权。 |
| WebClient 兼容模式 | 系统 WebClient（WebDAV 重定向器）可用；受 Windows 认证与策略约束。 |
| WebDAV 服务 | 可访问的 http/https 服务。推荐 HTTPS。 |
| 盘符 | 至少一个 D:–Z: 空闲盘符；A:/B:/C: 与已占用盘符永不使用。 |
| 运行权限 | 普通用户即可；读写 <code>%APPDATA%\WinWebDAV</code>。 |
| 从源码构建 | Rust <code>1.101.0-x86_64-pc-windows-msvc</code>；生成安装包另需 Inno Setup 7。 |

## 安装

正式安装程序由 [scripts/build-installer.ps1](scripts/build-installer.ps1) 生成，默认安装到 <code>%ProgramFiles%\WinWebDAV</code>，需要正常 UAC 确认。

~~~powershell
# 交互安装
.\dist\WinWebDAV-Setup.exe

# 静默安装（管理员 PowerShell）
Start-Process -FilePath .\dist\WinWebDAV-Setup.exe `
  -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-inno-install.log"' `
  -Verb RunAs -Wait
~~~

- 应用与安装器目前**未做 Authenticode 签名**，UAC 可能提示“未知发布者”；官方 WinFsp MSI 保留原始签名。请从可信来源获取并核对哈希，不要绕过系统安全提示。
- 交互安装的“选择附加任务”页会询问是否创建桌面快捷方式，默认**不勾选**；勾选后创建以正常主窗口启动的快捷方式（不带任何参数），不勾选则不创建。静默安装默认也不创建，需要时显式传入 <code>/TASKS="desktopicon"</code> 或 <code>/MERGETASKS="desktopicon"</code>。
- 卸载入口为“设置 → 应用”中的 WinWebDAV 或安装目录的 <code>unins000.exe</code>。卸载默认**保留**安装目录 <code>data</code> 与旧版 <code>%APPDATA%\WinWebDAV</code> 用户数据，也**不会卸载共享的 WinFsp**；只有显式传入 <code>/CLEANUSERDATA=1</code> 才会清理这两处白名单内的应用数据（不改动 <code>storage.json</code> 指向的自定义目录）。安装器只为安装目录下的 <code>data</code> 子目录授予当前机器用户修改权限，不改变程序文件权限。
- 完整的安装、静默参数、升级、卸载与回滚说明见 [安装说明](installer/assets/INSTALL.md) 与 [安装器脚本](installer/WinWebDAV.iss)。

## 快速上手

1. 启动 **WinWebDAV**（默认静默启动：不弹出主窗口，单击托盘图标打开界面），停留在“首页 · 连接 WebDAV”。
2. 直接填写 **配置名称**（可选）、**WebDAV 地址**、**用户名**与**密码**；或从“已保存配置”下拉框选择已有配置。
3. 选择盘符（默认自动选择空闲盘符）、挂载方式（默认应用内 WinFsp），需要时勾选“记住密码”。
4. 点击 **连接**。成功后可在“挂载”页看到盘符、方式、归属与真实容量，也可点击“切换到此盘（资源管理器）”。
5. 需要长期使用可点击 **保存配置**。只有实际挂载成功后才会保存新输入的密码。
6. 查看已连接驱动器、断开本应用管理的挂载，或按 Enter / 双击打开所选盘符，请进入 **挂载** 页。

> **关于明文 HTTP：** 使用 <code>http://</code> 时，连接前会弹出风险确认；选择“否”不会修改任何映射。能用 HTTPS 时请优先使用 HTTPS。

### 托盘、关闭与开机自启

| 操作 | 结果 |
| --- | --- |
| **左键单击托盘图标** | 显示并前置主窗口，不弹出菜单。双击同样可打开主窗口。 |
| **应用已在运行时再次双击快捷方式** | 不再创建第二个常驻实例：只显示、恢复并前置原进程的主窗口（隐藏到托盘或最小化到任务栏均可恢复）。 |
| **右键单击托盘图标** | 打开原生上下文菜单：显示主窗口、只读挂载状态、开机自启、语言子菜单、关闭时每次询问、退出。 |
| 右键菜单 → **开机自启** | 勾选即写入当前用户 Run 项（以 <code>--minimized-to-tray</code> 启动）；再次点击取消勾选即删除。与设置页复选框等价。 |
| 右键菜单 → **语言** | 光标悬停展开二级菜单，列出全部可用语言并勾选当前语言；点击后立即切换界面语言。 |
| 右键菜单 → **关闭时每次询问** | 把关闭偏好恢复为每次询问并尽力保存；已记住的其他关闭行为随之失效。 |
| 右键菜单 → **退出** | 先安全卸载本实例托管的虚拟盘/映射，再移除托盘并退出。 |
| 点击主窗口关闭按钮 | 取决于设置页“功能偏好”：每次询问（默认）、最小化到托盘、或安全卸载后直接关闭。 |

- 若启动时发现注册表中的 <code>WinWebDAV</code> 自启项指向其他路径或参数，应用只提示并以未勾选显示，**不会自动覆盖**；需要时请手动勾选。
- 退出时若有挂载无法卸载，应用会保留窗口、托盘、挂载与自动重挂记录，逐项列出失败原因供重试。

### 界面语言与参与翻译

在 **设置 → 功能偏好 → 界面语言** 选择“简体中文”或“English”，界面会立即切换并同步托盘提示与后续状态消息；已有挂载不受影响。

- 语言偏好保存在 <code>%APPDATA%\WinWebDAV\ui.json</code> 的 <code>language</code> 字段（BCP 47 标签，例如 <code>zh-CN</code>、<code>en-US</code>）。旧文件缺少该字段时保持简体中文。
- 若设置文件暂时无法写入，新语言仍在本次运行中生效，状态区会明确提示保存失败；下次启动可能恢复原语言。
- 本版本覆盖原生 GUI 的窗口标题、四页控件、关于/许可、确认框按钮、托盘菜单与状态提示。独立 CLI、安装器以及第三方 <code>THIRD-PARTY-NOTICES.txt</code> 原文不随应用内语言切换。

**为项目贡献一种新语言**

翻译采用数据驱动设计，不需要改界面代码：

1. 复制 [en-US.json](crates/winwebdav-app/resources/locales/en-US.json) 为 <code>crates/winwebdav-app/resources/locales/&lt;BCP 47 标签&gt;.json</code>，例如 <code>ja-JP.json</code>。
2. 修改顶层 <code>locale</code>（必须与文件名一致）、<code>native_name</code>（菜单中显示的自称）、可选的 <code>direction</code>（当前仅支持 <code>ltr</code>）与 <code>messages</code>。
3. 保留每条文案里的 <code>{name}</code> 占位符，只翻译周围文字；不要修改键名。
4. 运行 <code>cargo test -p winwebdav-app</code>。测试会校验键集合、占位符一致性，以及内置语言的完整性。

[构建脚本](crates/winwebdav-app/build.rs) 会自动发现并内嵌新 JSON；重新构建后，它会同时出现在设置页语言下拉框和托盘右键语言子菜单中。缺少的键在运行时回退到简体中文，但提交新语言前请让完整性测试全部通过。

## CLI 速查

~~~text
winwebdav-cli --help | -h
winwebdav-cli --version | -V
winwebdav-cli status
winwebdav-cli list
winwebdav-cli mount <URL> --username <NAME> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli mount --profile <PROFILE_ID> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli unmount <DRIVE>
~~~

~~~powershell
# 只读查看 WinFsp 可用性与当前进程可见的驱动器
.\dist\winwebdav-cli.exe status

# 默认 WinFsp：前台常驻；密码从环境变量读取，不要写进命令行
.\dist\winwebdav-cli.exe mount https://dav.example.com/dav --username alice --drive W: --password-env WEBDAV_PASSWORD

# 显式 WebClient 兼容模式：一次性挂载后退出
.\dist\winwebdav-cli.exe mount --profile p_0123456789abcdef --mode webclient

# 列出 WNet 网络驱动器；卸载本应用托管的映射
.\dist\winwebdav-cli.exe list
.\dist\winwebdav-cli.exe unmount W:
~~~

| 要点 | 说明 |
| --- | --- |
| 默认模式 | <code>mount</code> 默认 <code>--mode winfsp</code>，进程**前台常驻**，按 Ctrl+C 安全卸载并输出 <code>UNMOUNTED</code>；不是一次性命令。 |
| WebClient 模式 | <code>--mode webclient</code> 保持 v1 的一次性行为，映射由 Windows 会话保持直到卸载、注销或重启。 |
| 密码来源 | 仅 <code>--password-stdin</code>、<code>--password-env &lt;VAR&gt;</code> 或已保存的 DPAPI 凭据；不接受明文 <code>--password</code> 参数。 |
| 明文 HTTP | 仅 <code>http://</code> 需要 <code>--allow-http</code>，并会打印一次警告。 |
| 跨进程边界 | WinFsp 虚拟盘属于托管它的进程；另一个 CLI 进程的 <code>list</code>/<code>unmount</code> 看不到或不能停止它。 |
| 输出 | UTF-8 + LF；成功结果写 stdout，警告/错误写 stderr。错误码与详细格式见文档。 |

> CLI 与 GUI 共享核心配置和安全规则，但 CLI 不读取 <code>ui.json</code> 的界面语言，其终端诊断目前仍为中文；语言设置只影响图形界面。完整命令语义、退出码与输出字段见 [ADR-0003](docs/adr-0003-winfsp-v2.md) 与 [验证文档](docs/verification-v2.md)。

## 从源码构建与测试

~~~powershell
# 在仓库根目录执行；若 cargo 不在 PATH，先将 %USERPROFILE%\.cargo\bin 加入当前会话
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --workspace --release --locked --offline
~~~

- [scripts/build.ps1](scripts/build.ps1) 构建 release GUI/CLI 并复制到 <code>dist\</code>；[scripts/build-installer.ps1](scripts/build-installer.ps1) 在校验载荷锁后调用 Inno Setup 7 的 <code>ISCC.exe</code> 生成安装包。注意这些脚本会覆盖对应构建输出，不要用新构建物覆盖需要保留的冻结发行物。
- 推送到 <code>main</code> 的 Auto Release 工作流会运行工作区测试、构建 GUI/CLI，并临时安装固定版本（<code>7.2.0-preview-1</code>）且校验 SHA-256 的官方 x64 Inno Setup，以 <code>-PrereleaseSnapshot</code> 模式把本次提交的 exe 打包成未签名的 <code>WinWebDAV-Setup.exe</code>。工作流按 <code>v&lt;version&gt;-beta&lt;N&gt;</code>（如 <code>v0.2.0-beta1</code>、<code>v0.2.0-beta2</code>）递增命名标签，并在推送新预发布前清空仓库内所有旧 GitHub Release（仅保留 Git 标签用于生成更新日志），因此 Releases 页面只保留最新构建。该安装器与便携包一起上传到本次预发布和 Actions artifact，不写回本地冻结的 <code>dist/</code>；本地正式安装器仍按上一条流程构建。
- 仅验证应用单元测试可运行 <code>cargo test -p winwebdav-app</code>。其中包含多语言键/占位符完整性、<code>ui.json</code> 语言校验、中文与 English 状态/容量文本、原生托盘菜单结构与语言勾选等回归测试。
- 本地 GUI 探针位于 [tests/e2e](tests/e2e/README.md)；契约、需求与 ADR 位于 [docs](docs/requirements-v2.md)。

## 数据、安全与卸载

| 位置 | 内容与边界 |
| --- | --- |
| <code>&lt;数据目录&gt;\config.json</code> | 已保存配置：名称、规范化 URL、盘符偏好、用户名；不含密码或挂载模式。 |
| <code>&lt;数据目录&gt;\secrets\&lt;profile_id&gt;.dpapi</code> | 仅勾选“记住密码”时保存的当前用户 DPAPI 密文；取消记住、身份变化或删除配置时清除。 |
| <code>&lt;数据目录&gt;\mounts.json</code> | 仅 WebClient 托管映射记录；WinFsp 模式不写。 |
| <code>&lt;数据目录&gt;\ui.json</code> | GUI 偏好：关闭行为、默认挂载方式、<code>language</code>、<code>auto_connect</code>、<code>silent_start</code>、自动重挂标记。不含密码、密文、令牌、用户名或 URL。 |
| <code>%APPDATA%\WinWebDAV\storage.json</code> | 数据目录定位文件，记录当前实际数据目录（绝对路径）。默认数据目录为 <code>&lt;安装目录&gt;\data</code>，可在设置页更改或恢复默认。首次启动自动从旧版 APPDATA 复制迁移，旧文件保留不删除；切换时目标已有应用数据则直接使用，不覆盖目标文件。 |
| <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinWebDAV</code> | 仅在用户显式启用时存在，指向当前 exe 并带 <code>--minimized-to-tray</code>。 |
| <code>%APPDATA%\Microsoft\Windows\Network Shortcuts\</code> | 仅 WebClient 模式创建的“网络位置”快捷方式，不含凭据。 |

- **最小权限**：应用运行时不写 HKLM、不安装服务或驱动、不主动提权；只有用户或安装器明确操作时才写相应的当前用户设置。
- **凭据**：密码只来自掩码输入、CLI stdin/环境变量或 DPAPI 已保存密文；不写入普通配置、<code>ui.json</code>、Run、日志或错误正文。
- **传输**：HTTPS 默认校验证书和主机名；明文 HTTP 必须显式确认；跨主机重定向会剥离认证头。
- **只读保护**：本地卷与外部网络映射只展示；应用只卸载自己托管且匹配的挂载。
- **<code>ui.json</code> 容错**：任一已识别字段类型或取值非法会整份回退默认值并提示，不自动覆盖原文件；用户之后显式修改设置时才会原子写入新的合法文件。

## 自动重挂与故障排查

**自动连接**由设置页“启动后自动连接上次成功的配置（包括手动打开）”开关控制，默认关闭。开启后，无论通过开机自启（<code>--minimized-to-tray</code>）还是手动打开 GUI，只要 <code>ui.json</code> 中已有记录，都会在后台按记录顺序逐项重连。只有成功挂载并确认保存密码的配置才会留下记录；每次记录各自的实际模式，失败不会改用另一种模式重试，也不会阻挡其他盘的自动连接。缺少保存密码、配置已删除、明文 HTTP 或非 HTTPS 地址不会自动重连；失效记录会被清理并如实提示。若记录清理无法落盘，状态区与托盘气泡会明确说明。开启该开关时，显式安全退出（直接关闭或托盘退出）会保留这些成功记录作为下次启动的重连清单，因此正常退出再开机自启或手动打开仍会自动连接；显式断开单个盘、取消记住密码或删除配置仍会移除对应记录。关闭该开关时，显式安全退出沿用旧规则清空记录。开启开关时若本实例已有成功挂载且已保存密码的盘，会一并写入其实际模式记录。

| 现象 | 建议 |
| --- | --- |
| 提示 WinFsp 不可用 | 确认已安装官方 WinFsp 2.2；或在“设置 → 默认挂载方式”显式改为 WebClient 兼容模式后重试。应用不会静默回退。 |
| 默认数据目录不可写 | 例如便携目录或受保护安装目录未授予写权限时，应用会提示并回退旧版 APPDATA；可在“设置 → 软件数据目录”选择当前用户可写的目录，或使用安装器重新安装以创建可写 <code>data</code> 目录。 |
| 更改数据目录按钮不可用 | 先断开本应用托管的盘符并等待刷新/连接完成；更改目录不会强制卸载正在使用的盘。切换前建议确认没有其他 WinWebDAV 实例正在写入同一数据目录。 |
| 盘符已被占用 / 没有空闲盘符 | 在首页改选其他 D:–Z: 盘符，或释放被占用的盘符。 |
| 挂载成功但容量未知 | 服务端未提供完整有效配额，应用状态、托盘与 CLI 仍显示“容量未知”。为让资源管理器正常复制和上传，Windows 卷信息会报告固定的兼容占位空间（1 PiB 总量/可用），因此资源管理器的容量条或数字不代表网盘真实容量，实际可用空间以服务端为准。 |
| 粘贴上传大文件失败或长时间无响应 | 超过 1 MiB 的文件先写入系统临时目录（通常为 <code>%TEMP%</code>）的句柄私有暂存文件，再流式 PUT 一次。请确认本地临时盘有足够空间、网络稳定且 WebDAV 服务允许该大小的 PUT；服务端返回错误时写入或显式 Flush 会报告失败，Cleanup 阶段失败仅记录诊断。暂存文件名为 <code>winwebdav-upload-*.part</code>，正常关闭句柄/卸载会删除；进程被强制结束可能残留，请确认应用已退出后手动清理。1 TiB 只是本应用的保护上限，不代表网盘允许该大小。 |
| 无法卸载或安全退出失败 | 关闭正在占用该盘符的文件或程序后重试；应用会保留窗口、托盘与记录，不会伪装成功。 |
| 托盘图标不见了 | 检查 Windows 通知区域是否折叠或禁用了图标；Explorer 重启后应用会自动重建图标。 |
| <code>ui.json</code> 提示无效 | 本次会话使用默认设置；在设置页重新选择偏好或使用托盘“关闭时每次询问”即可原子保存合法文件。 |

## 许可与致谢

- **WinWebDAV 自身源码**采用 MIT 许可证，全文见 [LICENSE](LICENSE)。发行二进制并非仅 MIT。
- 发行二进制静态链接 **winfsp / winfsp-sys** 的 LGPL-3.0-only 组件，其中 <code>winfsp-sys</code> 为仓库内本地修改版；随发行物提供相应许可、声明与源码获取方式。
- **WinFsp**（Windows File System Proxy，版权所有 Bill Zissimopoulos）是独立第三方组件，按 GPLv3 并附 FLOSS 特别例外发布，官方仓库为 <a href="https://github.com/winfsp/winfsp">github.com/winfsp/winfsp</a>。应用运行时不捆绑其 DLL，只延迟加载官方安装的 WinFsp 2.2。
- 安装器使用 Inno Setup 7 构建，谨致谢意。完整第三方许可与声明见 [THIRD-PARTY-NOTICES.txt](installer/assets/THIRD-PARTY-NOTICES.txt) 与安装目录。

## 发布状态与验证范围

- 当前 workspace 版本为 **0.2.0**。多语言、托盘与 README 更新属于源码变更；随后已选用新应用图标并重新构建 <code>dist/</code> 中的主程序、CLI 与安装器，同步更新了 <code>installer/payload-lock.json</code>、ISS 定义与构建脚本中的尺寸和哈希，详见[应用图标说明](docs/icon.md)。<code>release/WinWebDAV-v0.2.0/</code> 是历史冻结快照，未被改动。
- 单实例复用属于后续源码变更（<code>crates/winwebdav-app/src/single_instance.rs</code>）；当前 <code>dist/</code> 中的主程序与安装器仍是上一提交的构建，尚未包含该改动，需要重新构建并安装后才会生效。
- 当前本地 <code>dist/WinWebDAV-Setup.exe</code> 已重新构建并包含可选桌面快捷方式，大小与 SHA-256 见[应用图标说明](docs/icon.md)。沙箱变体实测：静默默认不创建；显式传入 <code>/TASKS=desktopicon</code> 后创建指向 <code>WinWebDAV.exe</code> 且无参数的快捷方式；卸载自动移除。真实管理员交互安装中的勾选与桌面显示尚未实机验证。
- 本次以单元/结构回归测试、本地重建与资源检查为证据：新图标重建时应用测试 106 项、CLI 测试 24 项通过，并校验了主程序、CLI 与安装器内嵌的图标资源。该次构建使用 Inno Setup 7.2.0 预览版且未签名，未把正式安装器实际安装到系统，也未做发布版 GUI 实机桌面截图与真实 UAC 验证；早先 v2 的完整验收结果**不自动适用于本次改动**，真实 WebDAV 服务联调等仍需在后续发布流程中验证。
- 单实例复用的验证：<code>cargo test -p winwebdav-app --locked</code> 共 125 项通过（含命名互斥体、激活消息投递与超时等待回归）；隔离 GUI 探针 <code>crates/winwebdav-app/tools/gui_single_instance_probe.py</code> 对更新后的调试构建实测通过：隐藏常驻主实例收到普通重复启动后，原 PID 与原窗口变为可见并前置；最小化后重复启动可恢复原窗口；重复的 <code>--minimized-to-tray</code> 不唤出隐藏窗口且启动器以退出码 0 结束。测试使用独立临时数据目录，未改动系统中已安装的旧版本。
- 设计目标为 Windows 10/11 x64，实测环境为 Windows 11 x64；Windows 10、ARM64、x86 与其他 Windows 11 构建未验证。
- 已知边界：CLI 与安装器保持既有中文文案，不随 GUI 语言切换；第三方声明原文按发布原件保留；当前仅内嵌 <code>zh-CN</code> 与 <code>en-US</code>，其他语言欢迎按上文贡献并需自行验证显示效果。

## 延伸阅读

- [需求摘要（v2）](docs/requirements-v2.md) · [架构决策 ADR-0003](docs/adr-0003-winfsp-v2.md) · [验证文档](docs/verification-v2.md) · [测试计划](docs/test-plan.md)
- [安装与手工验收](installer/assets/INSTALL.md) · [应用图标说明](docs/icon.md) · [第三方声明](installer/assets/THIRD-PARTY-NOTICES.txt)
- [项目仓库](https://github.com/qfmc7040/Win-webdav) · [作者 GitHub](https://github.com/qfmc7040)
