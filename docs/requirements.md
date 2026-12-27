# WinWebDAV v1 需求与验收标准

| 项目 | 内容 |
| --- | --- |
| 文档编号 | REQ-WINWEBDAV-V1 |
| 版本 / 状态 | 1.0 / 已冻结（实现、测试与验收的共同基线） |
| 冻结日期 | 2026-12-26 |
| 关联架构决策 | [ADR-0001：挂载架构与公共 API 契约](adr-0001-mount-architecture.md) |
| 适用交付 | WinWebDAV v1：Windows 原生桌面应用、核心库、CLI、测试与用户文档 |
| 变更规则 | 本文的“必须”项、验收编号与 ADR 冻结的公共 API 不得由实现者静默更改；确需变更时先通知队长并同步修订文档与受影响测试 |

## 1. 目标与成功定义

WinWebDAV 是一个用 Rust 编写的 Windows 桌面工具：用户输入一个 WebDAV 地址和账号后，它通过 Windows 自带的 WebClient 重定向器把该地址映射为“此电脑”中的网络驱动器，用户可以直接在文件资源管理器及普通 Win32 程序里浏览、读写文件；用完可以安全断开。

v1 的成功必须同时满足四点：

1. **真的能挂载**：标准用户（非管理员）无需安装驱动或服务，能把可用的 HTTPS WebDAV 映射为空闲盘符，并由 Windows 与资源管理器识别为网络驱动器，可完成基本文件操作。
2. **安全且可收回**：HTTPS 默认、HTTP 必须显式确认并警告；密码默认不落盘，可选记住密码只能用当前用户的 DPAPI 加密；应用只断开自己建立的映射，绝不断开或覆盖其他程序的映射（尤其是机器上已有的 Z:）。
3. **可交付、可复现**：release 构建产出单文件主程序 <code>dist/WinWebDAV.exe</code> 与独立 CLI <code>dist/winwebdav-cli.exe</code>；源码、构建说明、测试资产与验证证据齐全，测试可清理、可重复。
4. **结论诚实**：只有实际运行并有证据的项目才写“通过”；受环境或系统策略限制的项目明确写“未验证”或“阻塞”，不以单元测试冒充真实挂载验证。

## 2. 目标用户与核心场景

### 2.1 目标用户

- 使用 Windows 10/11 x64 的个人或办公用户，没有管理员权限，不能安装内核驱动、系统服务或修改 HKLM 注册表。
- 已有可访问的 WebDAV 服务（如 NAS、企业网盘、自建服务或第三方网盘），希望像本地盘符一样在资源管理器里使用，而不是每次打开专用客户端。
- 需要把挂载/卸载纳入脚本或 CI 的开发者、运维与测试人员；对应使用仓库附带的 CLI。
- 已通过其他客户端映射了网络驱动器，担心新工具覆盖或断开现有映射的用户。

### 2.2 核心场景

| 编号 | 场景 | 期望结果 |
| --- | --- | --- |
| S1 | 首次挂载 HTTPS WebDAV | 在 GUI 填地址、账号、密码，选择盘符或“自动”，点击连接后映射出现并可在资源管理器打开 |
| S2 | 保存常用连接 | 保存非敏感配置；下次选中即可回填；可选记住密码，重启应用后仍可在不解密显示明文的前提下使用 |
| S3 | 查看并保护已有映射 | 列表只读显示所有已连接的网络驱动器（含已有的 Z:），明确区分“WinWebDAV 托管”和“外部”；外部映射不可由本应用断开 |
| S4 | 在资源管理器中读写 | 映射盘可列目录、读文件、新建/覆盖文件、建目录、删除；行为受 WebClient 与服务器支持范围约束 |
| S5 | 用完断开 | 只断开 WinWebDAV 自己建立的映射，断开后 Windows 不再显示该网络驱动器 |
| S6 | CLI 自动化 | 脚本用 stdin 或环境变量传密码完成挂载/列出/卸载；输出稳定、退出码明确、不把密码写进 argv |
| S7 | 错误与异常输入 | 非法 URL、空用户名、错误密码、盘符占用、服务不可达、WebClient 不可用等，都给出可读中文错误、不崩溃、不泄露密码、不留下脏状态 |
| S8 | 兼容性复核 | 除本地 HTTPS 夹具外，在队长授权的真实 123pan WebDAV 服务上做一次脱敏的最终兼容性验证 |

## 3. 范围

### 3.1 必须交付（Must）

| 编号 | 必须项 | 概述 |
| --- | --- | --- |
| M01 | 原生 Win32 中文 GUI | 纯 Rust + Win32 FFI（windows-sys 等），无参数启动显示主窗口，不长期占用控制台，无重型运行时或第三方 DLL |
| M02 | WebDAV 挂载与卸载 | 通过 Windows WebClient（WNet，mpr.dll）把 HTTPS WebDAV 映射为盘符、列出现有网络驱动器、卸载本应用建立的映射 |
| M03 | 盘符选择与保护 | 支持指定 D:–Z: 或自动选择空闲盘符；拒绝非法/占用盘符；不覆盖或断开外部映射 |
| M04 | 连接配置 | 在 <code>%APPDATA%\WinWebDAV</code> 保存非敏感配置；支持新建、更新、列出、读取、删除 |
| M05 | 凭据保护 | 密码输入掩码；默认不保存密码；显式勾选“记住密码”才用当前用户 DPAPI 加密保存；内置凭据不经命令行 argv 传递 |
| M06 | 传输安全策略 | HTTPS 默认；<code>http://</code> 必须显式选择允许并在 GUI/CLI 明确警告；不绕过系统证书校验 |
| M07 | 错误模型与中文提示 | 冻结的结构化错误码 + 可直接展示的简体中文消息；不崩溃、不泄露密码、不把失败写成成功 |
| M08 | 有限而稳定的 CLI | 至少 <code>list</code>、<code>mount</code>、<code>unmount</code>、<code>--help</code>、<code>--version</code>；输出格式与退出码见 ADR |
| M09 | 单文件主程序 | <code>dist/WinWebDAV.exe</code> 为独立 GUI 可执行文件，只依赖 Windows 自带组件；<code>dist/winwebdav-cli.exe</code> 为独立 CLI |
| M10 | 测试与文档 | 核心单元/集成测试、本地 HTTPS 夹具测试、验证报告、README 与故障排查；测试资产可清理 |

### 3.2 期望但可选（Should，不阻塞 v1 通过）

- CLI 的 <code>doctor</code>/<code>status</code> 诊断命令（若实现必须写入 README，且不得改变已冻结输出格式）。
- GUI 中删除已保存配置的按钮（核心 API 必须具备删除能力；GUI 可先只提供新建、保存、选择）。
- 重命名/MOVE、复制/COPY、断点续传等更丰富文件操作在服务器与 WebClient 支持时的额外兼容性记录；不作为所有服务器都必须具备的能力。
- 更多本地化、主题、托盘、开机启动等体验增强（v1 不要求）。

### 3.3 明确不做（Out of scope）

- 不自研内核文件系统驱动，不捆绑或安装 WinFsp、Dokan、WebDAV 客户端服务、后台守护进程；不要求管理员权限。
- 不修改 HKLM 注册表、WebClient 服务配置、<code>BasicAuthLevel</code>、<code>FileSizeLimitInBytes</code> 或其他系统策略；不启动、停止、重启 WebClient 或系统服务。
- 不实现自有 WebDAV 协议栈、缓存、离线同步、文件版本、锁管理、冲突合并；实际方法支持范围由 WebClient 与服务器决定。
- 不支持挂载到文件夹、UNC 路径替代盘符、多用户会话共享、Windows 以外的平台。
- 不提供匿名/无用户名挂载；不把密码放入命令行参数、URL、配置、日志、错误消息、窗口标题或验证报告。
- 不管理、不“强制断开”外部映射（非 WinWebDAV 建立或远程路径与记录不符的映射）；不自动重连已有映射。
- 不承诺重启后自动恢复映射或后台驻留；映射仅在当前登录会话有效，应用退出后仍保持，直到卸载、注销或重启。
- 不绕过 HTTPS 证书信任（自签证书须由用户/测试在受信任存储中另行信任）；不承诺超过 WebClient 系统限制（默认约 50 MB 单文件上限）的大文件传输。
- 不承诺对非 ASCII/IRI URL、匿名访问或所有 WebDAV 服务器扩展的兼容；v1 URL 仅接受 ASCII 规范化形式（见 ADR）。

## 4. 术语

| 术语 | 含义 |
| --- | --- |
| WebClient / WebDAV 重定向器 | Windows 自带的 WebDAV 客户端组件，使网络 URL 能作为驱动器号出现在资源管理器中 |
| WNet | Windows 网络连接管理 API（mpr.dll），本应用通过它建立、查询、取消映射 |
| 托管映射 | 由本应用本次或之前成功建立，并在本应用状态文件中有匹配记录的映射 |
| 外部映射 | 不是本应用建立的、或当前远程路径与记录不符的映射；只读展示，不可由本应用断开（例如已有的 Z:） |
| 本地夹具 | 仓库内可重复启动的本地 HTTPS WebDAV 测试服务器及其临时证书/账号/数据 |
| 真实服务兼容性验证 | 对队长授权的真实 123pan WebDAV 做的一次最终兼容性复核；凭据仅运行时提供，证据脱敏 |
| DPAPI | Windows 数据保护 API（当前用户范围），用于加密“记住的密码” |

## 5. 假设、约束与已知限制

### 5.1 已知环境事实（任务输入提供，文档冻结时未重新探测）

- 目标验证机：Windows 11 x64，build 26300；当前用户非管理员。
- WebClient 服务为 Running/Automatic，NetworkProvider 顺序包含 webclient。
- 机器上已有 Z: 的 123pan WebDAV 映射，属于用户既有状态，任何测试和产品操作都不得断开、覆盖或重配它。
- 机器初始未安装 Rust/MSVC/MinGW；github.com、rsproxy.cn 可达，crates.io/static.rust-lang.org 直连超时；有 Git 自带 openssl.exe 与 Python 3.15.3。工具链安装属实现阶段（t3）工作，不是用户运行交付物的前置条件。
- 队长已授权把真实服务 <code>https://webdav.123pan.cn/webdav</code> 仅用于测试与最终兼容性验证；账号、密码及任何可直接识别账号的凭据不得写入仓库任何文档、配置样例、日志或证据。

### 5.2 产品假设与限制

1. 目标系统为 Windows 10/11 x64，具备可用的 WebClient 与 mpr.dll；v1 实际验收环境为本机 Windows 11 build 26300，其他版本未验证前不得在文档中宣称已支持通过。
2. 用户对 <code>%APPDATA%</code> 下自己的配置目录有读写权限；DPAPI 密文只能由同一 Windows 用户在同一用户上下文中解密，换用户或复制到其他机器无法解密，需重新输入密码。
3. 盘符候选为 D:–Z:（A/B 为历史软驱保留，C 通常为系统盘；若系统盘位于 D:–Z:，它被视为已占用而不可挂载）。至少需要一个空闲候选盘符。
4. HTTPS 服务器证书必须被 Windows 认为受信任且主机名匹配；自签证书需测试或用户自行在“当前用户”受信任存储中信任。应用不实现“忽略证书错误”。
5. WebClient 的系统策略会影响结果：例如 <code>BasicAuthLevel = 1</code> 时经 HTTP 的 Basic 认证会被系统阻止；<code>FileSizeLimitInBytes</code> 默认约 50 MB。修改这些策略需要管理员且不在 v1 范围内；应用只能如实报错并在文档中说明。
6. Windows WebClient 对 WebDAV 服务器的认证方式、方法（PROPFIND/GET/PUT/MKCOL/MOVE/COPY/DELETE 等）、属性与响应格式有自身要求；并非所有 WebDAV 服务器都兼容，兼容性以本地夹具和真实服务实测为准。
7. 离线/未联网时无法挂载远程 WebDAV；断开映射不会删除服务器端文件；删除映射盘上的文件会真实影响服务器（在测试中只操作专用测试目录/夹具）。
8. 真实服务兼容性验证受外部服务可用性、账号权限与网络影响，结果可能为“部分通过/未验证/阻塞”；必须记录实际观察，不得用本地夹具结果替代真实服务结论。

## 6. 功能需求

以下每条为必须，除非注明可选。验收编号见第 8 节。

- **FR-01 启动与主窗口**：无参数启动 <code>WinWebDAV.exe</code> 显示原生中文 GUI，标题包含“WinWebDAV”和版本号；不弹出长期控制台窗口。即使 WebClient 不可用或配置损坏，窗口仍能启动并显示可读错误，不崩溃。带 <code>--help</code>/<code>--version</code> 时也可在控制台打印信息并正常退出（可选便利行为，不得影响无参数 GUI）。
- **FR-02 网络驱动器列表**：列出当前已连接的全部 Windows 网络驱动器，按盘符升序；每项包含盘符、远程名称、是否由本应用管理（managed）。已有的 Z: 等外部映射必须出现且标记为外部（managed=false）。GUI 提供刷新；CLI <code>list</code> 使用同一服务接口。列表查询只读，不修改系统映射或状态文件，不因失效记录改变归属判断。
- **FR-03 连接输入与配置选择**：GUI 提供 URL、盘符（自动或指定）、配置名称、用户名、密码（掩码）、是否记住密码；可保存配置、从已保存配置列表选择并回填非敏感字段。选择含已保存密码的配置时，密码框保持为空且不显示明文，可留空表示使用已保存密码。
- **FR-04 非敏感配置管理**：保存配置时校验名称去首尾 ASCII 空白后非空且不超过 128 个 Unicode 标量、用户名去首尾 ASCII 空白后非空、URL 按 ADR §8.4 规范化；持久化字段仅 id、名称、规范化 URL、盘符偏好、去首尾 ASCII 空白后的用户名。支持新建、更新、列出、读取、删除；删除配置同时删除其已保存密码。名称不要求唯一，id 为不透明标识。
- **FR-05 记住密码（可选、显式）**：默认不保存密码。只有用户明确勾选“记住密码”才可调用 DPAPI 加密保存；密文只存当前用户范围 DPAPI 结果，不存明文。取消勾选并保存/成功连接后必须删除旧密文。更新配置的规范化 URL 或用户名（身份变化）时自动删除旧密文，要求重新输入。只有连接成功后才在勾选情形下自动保存新输入的密码；连接失败不落盘。显式点击“保存配置”可单独保存（含可选密码）。
- **FR-06 URL 校验与规范化**：接受 ASCII 的 http/https URL；省略协议时默认补 <code>https://</code>；规范化规则以 ADR §8.4 为准。非法输入返回结构化错误，不发起挂载、不写映射记录。仅允许 http/https，其他协议一律拒绝。
- **FR-07 HTTP 策略**：HTTPS 是默认与推荐方式。纯 <code>http://</code> 请求必须带显式允许标志；未允许时核心拒绝并返回 <code>INSECURE_HTTP_NOT_ALLOWED</code>，不调用挂载后端。GUI 在发送前弹出明确的中文风险确认，用户取消则不挂载；CLI 必须传 <code>--allow-http</code> 并在 stderr 打印 <code>WARNING\tINSECURE_HTTP\t...</code>。允许后仍受 Windows 策略约束，失败按实际错误返回，不得静默降级或改注册表。
- **FR-08 凭据输入**：用户名去首尾 ASCII 空白后必须非空且不含 NUL/控制字符，否则 <code>INVALID_CREDENTIALS</code>；密码可以为空（不裁剪、按原样使用，供接受空密码的服务器），但不得含 NUL。用户名/密码中的特殊字符必须安全传递，不得因拼装泄露或错位。密码在内存中由 <code>SecretString</code> 承载，调试输出脱敏。
- **FR-09 盘符选择**：显式盘符必须匹配 D:–Z:（单个 ASCII 字母，可带一个冒号，大小写均可并规范为大写），否则 <code>INVALID_DRIVE_LETTER</code>。显式盘符已被任何本地或网络驱动器占用时返回 <code>DRIVE_IN_USE</code>，不得覆盖。自动模式从 Z 向 D 降序选择第一个未被占用的候选（系统盘若在候选内也视为占用），无可用时返回 <code>NO_FREE_DRIVE_LETTER</code>。并发竞争导致后端报告占用时同样映射为 <code>DRIVE_IN_USE</code>。
- **FR-10 挂载**：核心执行与 ADR 一致的校验后，通过挂载后端以 Windows WebClient 把规范化 URL、用户名、密码映射到所选盘符；成功后写入托管映射记录并返回实际盘符、规范化 URL、警告列表。映射在当前登录会话对 Windows 与资源管理器可见并立即可用。失败返回错误，不得留下成功记录或半挂载状态（若后端已意外建立则尽力回滚）。
- **FR-11 卸载与归属保护**：只能卸载“托管且挂载后端确认当前远程名称与记录等价”的映射（后端需处理 WebClient 可能返回的 URL 或等价 UNC 表示，无法确认时一律视为不匹配）；外部映射（含已有 Z:）、远程名不匹配、无记录的盘符返回 <code>NOT_MANAGED</code> 且不得调用取消连接。未连接的网络盘符返回 <code>NOT_CONNECTED</code>。成功卸载后映射消失、托管记录移除；后端取消失败返回 <code>UNMOUNT_FAILED</code> 并保留记录以便重试。不提供强制卸载外部映射的接口。
- **FR-12 在资源管理器中打开**：GUI 可对选中的已映射盘符调用系统外壳打开资源管理器定位到该盘；不存在时给出可读提示，不得自行创建映射或执行外部 <code>net.exe</code>。
- **FR-13 操作中状态与响应性**：可能阻塞的网络/挂载/卸载/刷新操作在后台线程执行，不阻塞 UI 消息循环；提交后禁用相关按钮防止重复提交，直到成功或失败返回并恢复控件，显示结果或中文错误。相同服务的并发调用必须串行化，状态文件不得竞态损坏。
- **FR-14 错误呈现与恢复**：核心所有失败以 <code>CoreError{code,message,win32_code}</code> 返回，<code>message</code> 为可直接展示的简体中文单行说明（可含处理建议），不含密码或凭据；GUI 在状态/消息区域显示错误并可继续重试；CLI 按 ADR 格式输出到 stderr 并以约定退出码结束。任何输入都不得导致 panic 越过 FFI、崩溃或静默吞错。
- **FR-15 CLI**：独立控制台程序，实现 ADR §9 冻结的命令、参数、密码来源、输出格式与退出码。密码只允许来自 stdin、环境变量或核心已保存密码，绝不允许明文 argv；帮助文本完整；不弹出 GUI。
- **FR-16 数据完整性与容错**：状态文件（配置、密文、托管记录）写入应原子替换，失败不得留下截断文件或损坏旧文件；读取到损坏、缺字段或版本不支持的 JSON 返回 <code>CONFIG_CORRUPT</code> 且不静默覆盖；文件系统错误返回 <code>CONFIG_IO</code>。DPAPI 失败返回 <code>CREDENTIAL_PROTECTION_FAILED</code>，不崩溃。
- **FR-17 单文件与依赖边界**：主程序只使用 <code>winwebdav-core</code> 公共 API 完成挂载/列表/卸载/配置/凭据操作，自身只通过 Win32 API 实现界面、线程消息与打开资源管理器；不链接或调用 WNet/DPAPI（由 core 封装），不调用 <code>net.exe</code>/PowerShell 完成挂载；release 的 <code>WinWebDAV.exe</code> 不依赖额外第三方 DLL 或资源目录，可单独复制启动。CLI 同样只经 core 公共 API。
- **FR-18 真实服务兼容**：产品必须能挂载并操作用户授权测试的真实 123pan WebDAV（按第 8 节 L2 验证）；该验证仅为最终兼容性复核，不改变凭据保护与外部映射保护要求。

## 7. 非功能需求

| 编号 | 类别 | 要求 |
| --- | --- | --- |
| NFR-01 | 兼容性 | 以 Windows 11 x64 build 26300 为实测验收环境；代码面向 Windows 10/11 x64 设计，未在其他版本实测前文档只能写“设计目标”，不得写“已验证支持”。 |
| NFR-02 | 安全与隐私 | 默认不落盘密码；记住密码仅当前用户 DPAPI；配置、密文、托管记录、日志/错误/CLI 输出、窗口控件均不泄露密码；HTTP 必须显式允许并警告；不绕过 TLS；不上传遥测，不访问除用户指定 WebDAV 外的网络服务。 |
| NFR-03 | 最小权限 | 全程以普通用户可运行；不写 HKLM/系统注册表、不安装驱动或服务、不启停 WebClient、不修改系统策略；对现有外部映射只读保护。 |
| NFR-04 | 可靠性与数据完整性 | 无效输入/系统错误/配置损坏均不得 panic、崩溃或产生错误成功状态；状态写入原子化；测试或失败不能破坏已有映射与用户文件。 |
| NFR-05 | 易用性与可访问性 | 界面与提示为简体中文；密码掩码；基本键盘操作（Tab 可达全部可操作控件、可回车/空格触发按钮）；声明 DPI 感知，常见缩放下主要控件不重叠、不被截断；禁用项有可见状态；错误后可重试。 |
| NFR-06 | 可维护性与质量门禁 | workspace 三个 crate 边界清晰；公共 API 有文档注释；<code>cargo test --workspace</code>、<code>cargo clippy --workspace --all-targets -- -D warnings</code>、<code>cargo fmt --check</code>、<code>cargo build --release</code> 实际运行通过；单元/集成测试不依赖外网、不改真实映射。 |
| NFR-07 | 可测试性 | 挂载后端 trait 可被 mock；服务编排、校验、错误映射、配置、DPAPI、密码脱敏可离线测试；CLI 输出机器可解析；本地 E2E 使用专用空闲盘符与临时证书并可验证清理。 |
| NFR-08 | 交付可复现性 | 固定 toolchain/依赖配置与构建脚本，保留 Cargo.lock；dist 产物与源码版本可对应（版本号来自包元数据）；README 记录实际构建方式与镜像/离线注意事项。 |

## 8. 验收标准

### 8.1 验证层次与证据规则

- **L0 离线自动化**：<code>cargo test --workspace</code> 内的单元/集成测试，使用 mock 后端与临时数据目录，覆盖校验、错误映射、服务编排、配置、DPAPI、脱敏；不得依赖外网或修改真实映射。
- **L1 本地 HTTPS 夹具（主重复验证层）**：由测试资产（tests/e2e）启动的支持认证的本地 HTTPS WebDAV 服务，使用自签并在当前用户受信任存储临时信任的证书；挂载到专用空闲盘符（建议 W:/X:/Y:，绝不使用 Z:）。负责可重复的成功读写、GUI 冒烟与全部负例；结束后清理测试映射、进程与临时证书。自检与本层失败属于必须修复的问题。
- **L2 真实服务最终兼容性验证（脱敏层）**：仅使用队长授权的真实 123pan WebDAV 与运行时提供的凭据，在专用空闲盘符挂载，只在专用临时目录内做小规模兼容性操作；凭据不得写入任何文件、命令回显、截图、报告或提交信息。报告可写服务 URL 与测试用临时文件名/校验和/耗时等，但不得写账号、密码、Cookie、令牌或账号下其他个人文件名。外部服务不可用或权限限制导致无法完成时如实记录为“部分通过/未验证/阻塞”，本地层仍独立判定。
- 报告规则：<code>docs/verification.md</code> 逐条列出 AC 的状态（PASS / FAIL / 未验证或阻塞）、实际运行的命令（凭据用占位符）、可复核输出摘要与证据路径；FAIL 项须有复现与影响。未验证不得算 PASS；任何失败不得通过修改测试预期来伪装通过，只能修复实现或按变更流程修订需求。

### 8.2 L0/L1 验收条目

| 编号 | 可测试的验收条件 | 主要验证方式 |
| --- | --- | --- |
| AC-01 | 按仓库文档执行 <code>cargo test --workspace</code> 全部通过；<code>cargo clippy --workspace --all-targets -- -D warnings</code> 退出码 0；<code>cargo fmt --check</code> 退出码 0；<code>cargo build --release</code> 成功并存在 <code>target/release/WinWebDAV.exe</code>、<code>target/release/winwebdav-cli.exe</code>；构建脚本成功复制为 <code>dist/WinWebDAV.exe</code>、<code>dist/winwebdav-cli.exe</code>。 | 构建与质量命令日志、产物列表/校验和 |
| AC-02 | 把 <code>WinWebDAV.exe</code> 单独复制到空临时目录，无参数启动：出现标题含“WinWebDAV”和版本号的原生 GUI 窗口，无控制台窗口，应用只依赖系统组件即可启动；关闭窗口进程正常退出；<code>winwebdav-cli.exe --version</code> 退出码 0 且版本与 GUI 一致。 | 独立目录启动、窗口标题/截图、进程与导入表检查 |
| AC-03 | GUI 具备 URL、盘符、配置名、用户名、密码、记住密码、保存、连接、刷新、断开、打开资源管理器等可操作控件；密码框为掩码输入，输入内容不以明文显示；仅用键盘 Tab/Shift+Tab 可到达主要控件并触发按钮；在测试机当前 DPI 缩放下主要控件和中文文本不重叠、不截断；窗口声明 DPI 感知。 | GUI 实测/截图/UIAutomation/窗口样式检查 |
| AC-04 | <code>winwebdav-cli --help</code> 退出码 0，完整列出 list/mount/unmount 及全部选项、密码来源与退出码；<code>--version</code> 输出含版本；未知命令、未知选项、缺失必填值、互斥密码来源退出码 2，stderr 为 <code>ERROR\tUSAGE\t单行中文说明</code>，stdout 为空；传入未知 <code>--password &lt;哨兵值&gt;</code> 时错误信息不回显该哨兵值。 | CLI 黑盒调用、捕获 stdout/stderr/退出码 |
| AC-05 | L1 夹具运行时，用 CLI 以 stdin 提供正确用户名/密码挂载 HTTPS URL 到专用空闲盘符：退出码 0；stdout 恰为一行 <code>MOUNTED\t&lt;大写盘符&gt;:\t&lt;规范化URL&gt;</code>；Windows（WNetGetConnection / Get-PSDrive）显示该盘符为指向该 URL 的网络连接；<code>winwebdav-cli list</code> 出现 <code>&lt;盘符&gt;\tmanaged\t&lt;规范化URL&gt;</code>；Z: 映射未被改变；应用退出后映射仍在，直到显式卸载。 | L1 E2E + OS 查询 |
| AC-06 | 密码来源：同一夹具用环境变量方式挂载成功；stdin 输入末尾单个 CRLF/LF/CR 被去掉且密码其余字符原样保留，环境变量值不裁剪；缺少指定环境变量、stdin 非 UTF-8 属于用法错误退出码 2。省略密码参数时视为空密码（对要求密码的夹具得到认证失败而非用法错误）。以上输入语义有核心/CLI 测试。 | L1 E2E 两种来源 + L0 边界单测 |
| AC-07 | 在已挂载的 L1 网络盘上通过标准 Windows 文件接口/资源管理器验证至少：列目录看到预置文件；读取预置文件字节与源 SHA-256 完全一致；新建并写入一个测试文件后服务器端同路径内容字节与 SHA-256 一致；覆盖写后内容更新一致；创建子目录在盘符与服务端均可见；删除文件/子目录后两侧均消失。MOVE 重命名、COPY、大文件逐项按夹具和系统实际支持记录：支持则通过，不支持则注明“系统/夹具不支持，未验证”，不得伪造。 | L1 文件操作矩阵、两侧校验和 |
| AC-08 | GUI 正常连接：启动 GUI，填入 L1 HTTPS URL、专用空闲盘符、正确用户名密码，点击连接；完成后界面显示成功且列表将该盘符标为托管；OS 查询存在映射；密码框内容自始至终不以明文显示；列表同时只读显示已有 Z: 为外部。 | GUI 实测/UIAutomation/截图 + OS 查询 |
| AC-09 | GUI 刷新与只读保护：外部改变映射（新增/移除测试映射）后点击刷新，列表与实际一致；选择外部 Z: 时断开操作不可用或被拒绝，Z: 保持不变；关闭窗口不崩溃。 | GUI 实测/UIAutomation + 前后 WNet 查询 |
| AC-10 | GUI 操作：选中由 GUI 建立的托管映射执行断开后，映射从 OS 与列表消失；选中已连接托管/已存在盘符点击“在资源管理器中打开”，出现指向该盘符根的资源管理器窗口；对不存在的盘符给出可读提示且不崩溃。 | GUI 实测/UIAutomation/窗口枚举 |
| AC-11 | GUI 防重复与响应性：提交连接/断开/刷新后，相关提交控件进入禁用/忽略重复状态直到操作结束，连续快速点击不产生第二个后端调用或第二个映射；完成后控件恢复；对不可达地址挂载期间窗口消息循环保持响应（可重绘/最小化/关闭，不出现长时间“未响应”卡死），最终显示中文错误并可重试。 | GUI 实测 + 服务调用计数/代码审查 |
| AC-12 | 配置与凭据语义（在临时数据目录，用 mock 后端）：保存配置后返回规范化 URL、去首尾 ASCII 空白后的用户名、盘符偏好与正确 has_saved_password；新服务实例仍可读到。更新名称/盘符保留已保存密文；更新规范化 URL 或用户名自动清除密文；删除配置移除密文；未知 id 返回 <code>PROFILE_NOT_FOUND</code>；空名称/超长名称返回 <code>INVALID_PROFILE</code>；列表按名称/ id 稳定排序；无保存密码时使用 <code>Saved</code> 返回 <code>SAVED_PASSWORD_UNAVAILABLE</code> 且不调用后端。 | L0 服务/配置测试 |
| AC-13 | URL 规范化与校验：以下样例得到指定结果——<code>" example.com/dav/ "</code> → <code>https://example.com/dav</code>；<code>HTTPS://Example.COM:443/dav/</code> → <code>https://example.com/dav</code>；<code>https://example.com</code> → <code>https://example.com/</code>；<code>http://127.0.0.1:8080/dav</code> 保持；<code>ftp://example.com/dav</code> → <code>UNSUPPORTED_SCHEME</code>；空串、<code>https://</code>、<code>https://user:pw@example.com/dav</code>、<code>https://example.com/dav?x=1</code>、<code>https://example.com/dav#f</code>、<code>https://example.com:0/dav</code>、<code>https://example.com:65536/dav</code>、<code>https://例子.测试/dav</code>、<code>https://example.com/a/../b</code>、含反斜杠/空格/控制字符的路径 → <code>INVALID_URL</code>。CLI 对非法 URL 退出码 1、输出 <code>ERROR\tINVALID_URL\|UNSUPPORTED_SCHEME\t...</code>，OS 无新增映射、托管记录无新增。 | L0 表驱动单测 + CLI 黑盒 |
| AC-14 | HTTP 门禁：未传 <code>--allow-http</code> 挂载 <code>http://</code> URL 退出码 1、<code>INSECURE_HTTP_NOT_ALLOWED</code>、不调用后端/不产生映射；传 <code>--allow-http</code> 时 stderr 必含 <code>WARNING\tINSECURE_HTTP\t...</code>，随后若系统策略与服务器允许则挂载成功退出 0，若被系统策略（如 BasicAuthLevel=1）阻止则退出 1、结构化错误为 <code>AUTHENTICATION_FAILED</code>/<code>NETWORK_ERROR</code>/<code>MOUNT_FAILED</code> 之一且中文说明指向策略/连接问题，不修改注册表、不改用其他方式绕过。核心 mock 验证 <code>allow_http=true</code> 且成功时 warnings 含 <code>InsecureHttp</code>；<code>allow_http=false</code> 绝不调用后端。GUI：输入 http 地址出现中文风险确认，取消后不发起挂载，确认后才尝试并保留警告。 | L0 mock + CLI 黑盒（允许成功或策略阻止两种实测结果如实记录）+ GUI 实测 |
| AC-15 | 凭据负例：空/全空白/含控制字符的用户名返回 <code>INVALID_CREDENTIALS</code> 且不调用后端；错误密码对 L1 夹具返回非零退出码与 <code>AUTHENTICATION_FAILED</code>（若系统返回其他原始码则按 ADR 映射表归类并保留 win32_code），中文消息可读；用户名正确但空密码对要求非空密码的夹具得到认证失败而非崩溃；上述 stdout、stderr、窗口状态均不含测试密码哨兵；失败后 GUI 仍可重试并成功。 | L0 mock + L1 E2E + GUI 重试 |
| AC-16 | 盘符负例与自动选择：<code>1:</code>、<code>W1</code>、<code>C:</code>、<code>AB</code>、空串 → <code>INVALID_DRIVE_LETTER</code>；显式占用盘符（实测 Z:，以及本地已占用候选）→ <code>DRIVE_IN_USE</code> 且原映射/卷不变；mock 中 D–Z 全部占用时自动选择 → <code>NO_FREE_DRIVE_LETTER</code>；mock 验证自动选择严格按 Z→D 取第一个空闲；真实自动挂载返回的盘符在操作前确实空闲、属于 D–Z 且不是 Z:。 | L0 mock + CLI/OS 实测 |
| AC-17 | 不可达与 WebClient 不可用：指向本地未监听端口的 HTTPS URL 挂载失败，退出码 1，错误码为 <code>NETWORK_ERROR</code> 或按 ADR 归为 <code>MOUNT_FAILED</code> 并携带非空 win32_code，中文消息可读，不崩溃，无托管记录/映射；夹具恢复后重试成功。mock 验证 WNet 原始码 1204/1062（以及 WebClient 检测不可用）映射为 <code>WEBCLIENT_UNAVAILABLE</code>，消息说明服务/重定向器问题；不在真实系统停启服务。 | L1 负例 + L0 映射单测 |
| AC-18 | 归属与卸载保护：对已有 Z: 执行 <code>unmount Z:</code> → 退出码 1、<code>NOT_MANAGED</code>，Z: 原远程名逐字符不变，mock 证明后端 disconnect 未被调用；对从未挂载的空闲盘符 → <code>NOT_CONNECTED</code>；托管测试盘卸载 → 退出码 0、stdout 恰为 <code>UNMOUNTED\t&lt;盘符&gt;</code>、OS 映射消失、托管记录移除，再次卸载返回 <code>NOT_CONNECTED</code>；mock 中记录远程名与当前不符或 <code>remote_matches</code> 返回 false 时返回 <code>NOT_MANAGED</code> 且不调用后端；mock 验证 <code>remote_matches</code> 返回 true（含不同的等价远程表示）才允许卸载；后端取消失败返回 <code>UNMOUNT_FAILED</code> 并保留记录。L1 真实挂载后由新进程执行 list/unmount 必须仍识别为 managed。 | L1 E2E（Z: 前后比对）+ L0 mock |
| AC-19 | 配置容错（临时目录）：损坏 JSON、缺必填字段、schema_version 不支持 → <code>CONFIG_CORRUPT</code>，原文件字节不变；不可写/不可读目录或只读文件 → <code>CONFIG_IO</code>；均无 panic、无截断残留。 | L0 配置单测 |
| AC-20 | 错误模型稳定：<code>ErrorCode::as_str</code> 对每个变体返回 ADR 冻结的大写串；<code>CoreError::Display</code> 为中文单行消息；<code>Win32</code> 映射表逐项单测；<code>SecretString</code>/<code>PasswordSource</code>/<code>MountRequest</code>/<code>ProfileInput</code> 的 Debug 均不出现测试密码哨兵；任何结构化错误消息均不含哨兵。 | L0 单测 |
| AC-21 | 静态密码保护（临时数据目录，真实 DPAPI）：不勾选记住保存配置后 config.json 无 password 字段、无哨兵明文、无密文文件，has_saved_password=false；保存密码后存在二进制密文文件，其字节不含哨兵的 UTF-8 或 UTF-16LE 编码，config.json 仍无哨兵；新服务实例/模拟重启用 <code>Saved</code> 挂载时 mock 后端收到与原始完全一致的密码；密文被篡改/解密失败返回 <code>CREDENTIAL_PROTECTION_FAILED</code> 且提示重输，不崩溃；取消记住/删除配置后密文文件被移除；URL 或用户名变化后旧密文被清除。 | L0 DPAPI 往返与文件字节断言 |
| AC-22 | 运行期脱敏：CLI 以 stdin、环境变量或 <code>--profile</code> 使用含哨兵密码时，命令 argv 不含哨兵，stdout/stderr/list 输出不含哨兵；传入未知 <code>--password &lt;哨兵&gt;</code> 时输出不回显；GUI 密码框不含可读明文，窗口标题、状态/错误文本、配置/托管记录均不含哨兵；源代码/文档/证据扫描（排除测试内合成哨兵常量）无真实凭据。 | L1 CLI 哨兵测试、GUI 检查、文件扫描 |
| AC-23 | 权限与系统无侵入：以当前非管理员用户完整运行；源码审查确认未写入 HKLM/系统注册表、未安装/启停服务或驱动、未修改 WebClient 策略；除打开资源管理器外未启动 <code>net.exe</code>/PowerShell/外部挂载工具；进程无管理员提权清单。 | 代码审查 + 进程/注册表访问证据 |
| AC-24 | 测试清理与 Z: 不变量：L1 E2E 结束后，本次使用的所有临时盘符映射均已卸载、托管记录无残留、夹具进程全部退出、当前用户受信任存储中的临时测试证书已删除（若原本不存在）；Z: 的远程名在测试前后完全一致且一直可查询；无测试生成物混入源码（构建产物/文档约定位置除外）。 | 清理脚本输出 + 前后快照 |
| AC-25 | CLI 已保存配置路径：在隔离的临时数据目录/用户配置下，已保存密码的配置用 <code>mount --profile &lt;ID&gt;</code>（不传密码来源）能由核心解密并挂载，argv/stdout/stderr 不含哨兵；没有保存密码且未提供 stdin/env 覆写时返回 <code>SAVED_PASSWORD_UNAVAILABLE</code>；覆写来源优先于已保存密码。 | L0 服务测试 + CLI 隔离环境实测 |

### 8.3 L2 真实服务最终兼容性验收

| 编号 | 可测试的验收条件 | 证据与脱敏要求 |
| --- | --- | --- |
| AC-26 | 在 L1 测试与构建完成后，对 <code>https://webdav.123pan.cn/webdav</code> 做一次最终兼容性验证：使用专用空闲盘符（不是 Z:）和运行时提供的授权凭据经 stdin/env 或已保存配置挂载；HTTPS 挂载退出码 0，Windows/资源管理器识别为网络驱动器，<code>list</code> 标为 managed；只在挂载根下创建本次专用临时目录，在其中完成上传小测试文件并读回校验 SHA-256 一致、列表可见、删除后消失，最后删除临时目录并卸载测试盘符；Z: 映射及测试目录外数据不受影响。若服务端对某操作（如 MOVE/COPY 或删除）不支持，逐项记录实际结果；若因网络/凭据/服务策略无法完成，记录阻塞位置与已完成的最高步骤，状态为部分通过或未验证，不伪造成功。 | 仅保存脱敏证据：服务 URL、所用空闲盘符、测试临时目录/文件名、字节数与 SHA-256、退出码、中文错误码/消息（不含凭据）、清理前后 Z: 查询结果。严禁保存账号、密码、令牌、Cookie、Authorization 头或账号下其他文件名/目录列表。 |

### 8.4 结论门槛

- v1 本地交付“通过”的必要条件：AC-01 至 AC-25 中适用项全部 PASS，且无阻断级/主要未关闭缺陷；任何未验证项必须在 <code>docs/verification.md</code> 与 README 的已知限制中如实列明，不得将未验证写成已支持。
- AC-26 是最终真实服务兼容性结论的唯一依据；其结果单独报告，不拿 L0/L1 结果替代，也不因 L2 外部阻塞而把本地已实测失败项改成通过。
- 最终发布结论由独立评审依据证据给出；实现者与验证者不得把自己的实现标为评审通过。
